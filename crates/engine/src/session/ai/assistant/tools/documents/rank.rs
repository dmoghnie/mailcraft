//! Finding documents by words, ranked as the assistant's mail search ranks messages (BM25F,
//! `session/searching/aside/ranked.rs`, its rarity and saturation reused): a document needn't
//! have every word; one with more of them, rarer ones, and ones in its name, its source or the
//! item's id comes first. A word matches the start of a word, as the search box's do. A word
//! that is the item's id at its source, whole, puts that document first (PostScan's 197299).
//! Only a search's plain words are looked for: one narrowed to what only mail has (`from:`,
//! `is:unread`, a date) finds no documents.

use mailcraft_model::search::{Field, Query, Term, tokens};

use super::book::Document;
use crate::session::{length_norm, rarity, saturated};

/// How much a word counts in a document's path, and in its source and the item's id, against
/// once in what it says.
const NAME_WEIGHT: f64 = 3.0;
const SOURCE_WEIGHT: f64 = 2.0;
/// What the item's id at its source, whole, adds: above any score words give.
const ID_SCORE: f64 = 1.0e6;
/// The most words of a query looked for.
const WORDS_MOST: usize = 16;
/// The longest piece of a document shown where it was found, in characters, and how far before
/// the word found it starts.
const SNIPPET_CHARS: usize = 200;
const SNIPPET_BEFORE: usize = 60;

/// What a search asks of documents: the words looked for (folded), those a document mustn't
/// have, and the search's own words as typed (an item's id is compared with these).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct DocQuery {
    pub words: Vec<String>,
    pub without: Vec<String>,
    pub typed: Vec<String>,
}

fn folded(text: &str) -> Vec<String> {
    tokens(text).map(|t| t.into_owned()).collect()
}

/// `query`, as the search box takes it, as documents are asked it; none where it's narrowed to
/// what only mail has, or has no plain words.
pub(super) fn doc_query(query: &str) -> Option<DocQuery> {
    let parsed = Query::parse(query);
    let mut q = DocQuery::default();
    for c in &parsed.clauses {
        let text = match &c.term {
            Term::Words(Field::Any | Field::Body | Field::Subject | Field::Attachment, words) => words.join(" "),
            Term::Phrase(Field::Any | Field::Body | Field::Subject | Field::Attachment, phrase) => phrase.clone(),
            // Without it, mail alone is left out by it: documents have none of these.
            _ if c.negated => continue,
            _ => return None,
        };
        let into = if c.negated { &mut q.without } else { &mut q.words };
        for w in folded(&text) {
            if !into.contains(&w) && into.len() < WORDS_MOST {
                into.push(w);
            }
        }
        if !c.negated {
            q.typed.extend(text.split_whitespace().map(|w| w.trim_start_matches('#').to_lowercase()).filter(|w| !w.is_empty()).take(WORDS_MOST));
        }
    }
    (!q.words.is_empty()).then_some(q)
}

/// A document found, how well, and whether by the item's id at its source.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hit<'a> {
    pub doc: &'a Document,
    pub score: f64,
    pub by_id: bool,
}

/// Whether one of the words `typed` is the item's id `doc` has at its source, whole.
fn names_id(doc: &Document, typed: &[String]) -> bool {
    let id = doc.source_id.trim().trim_start_matches('#').to_lowercase();
    !id.is_empty() && typed.iter().any(|w| *w == id)
}

/// `docs`, each with what it says, ranked for `q`: those with some of its words or the item's
/// id, the best first; of those as good, the newest.
pub(super) fn ranked<'a>(q: &DocQuery, docs: &[(&'a Document, &'a str)]) -> Vec<Hit<'a>> {
    let has = |text: &[String], w: &str| text.iter().any(|t| t.starts_with(w));
    // For each document: how often each word is in what it says, whether it's in its name or
    // its source, and how long its text is.
    let mut seen: Vec<Option<(Vec<(u32, bool, bool)>, f64)>> = Vec::with_capacity(docs.len());
    for (doc, text) in docs {
        let said = folded(text);
        let name = folded(&doc.path.replace(['/', '_', '-', '.'], " "));
        let source = folded(&format!("{} {} {}", doc.source.replace(['-', ':', '.'], " "), doc.source_name, doc.source_id));
        if q.without.iter().any(|w| has(&said, w) || has(&name, w)) {
            seen.push(None);
            continue;
        }
        let per_word = q
            .words
            .iter()
            .map(|w| {
                let times = u32::try_from(said.iter().filter(|t| t.starts_with(w.as_str())).count()).unwrap_or(u32::MAX);
                (times, has(&name, w), has(&source, w))
            })
            .collect();
        seen.push(Some((per_word, said.len() as f64)));
    }
    let n = seen.iter().flatten().count();
    let average = if n == 0 { 0.0 } else { seen.iter().flatten().map(|(_, len)| len).sum::<f64>() / n as f64 };
    let holding: Vec<usize> = (0..q.words.len())
        .map(|i| seen.iter().flatten().filter(|(words, _)| words.get(i).is_some_and(|(times, name, source)| *times > 0 || *name || *source)).count())
        .collect();
    let mut hits: Vec<Hit<'a>> = Vec::new();
    for ((doc, _), s) in docs.iter().zip(&seen) {
        let Some((words, length)) = s else { continue };
        let norm = length_norm(*length, average);
        let score: f64 = words
            .iter()
            .zip(&holding)
            .map(|((times, name, source), df)| {
                let weighed = f64::from(*times) / norm.max(f64::MIN_POSITIVE)
                    + if *name { NAME_WEIGHT } else { 0.0 }
                    + if *source { SOURCE_WEIGHT } else { 0.0 };
                if weighed > 0.0 { saturated(rarity(n, *df), weighed) } else { 0.0 }
            })
            .sum();
        let by_id = names_id(doc, &q.typed);
        if score > 0.0 || by_id {
            hits.push(Hit { doc: *doc, score: if by_id { score + ID_SCORE } else { score }, by_id });
        }
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.doc.date.cmp(&a.doc.date)).then_with(|| a.doc.id.cmp(&b.doc.id)));
    hits
}

/// `text` from character `from`, at most `most` characters, on one line.
fn piece(text: &str, from: usize, most: usize) -> String {
    text.chars().skip(from).take(most).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A piece of what a document says, around the first of `words` in it (as typed, whatever
/// their case), or its start: for the line it's found on.
pub(super) fn snippet(text: &str, words: &[String]) -> String {
    let lower = text.to_lowercase();
    let at = words.iter().filter(|w| !w.is_empty()).filter_map(|w| lower.find(w.as_str())).min();
    // Where it is in characters: lower-casing can change a text's bytes, never by much.
    let chars_before = at.map_or(0, |at| lower.get(..at).map_or(0, |before| before.chars().count()));
    let from = chars_before.saturating_sub(SNIPPET_BEFORE);
    let lead = if from > 0 { "…" } else { "" };
    format!("{lead}{}", piece(text, from, SNIPPET_CHARS))
}
