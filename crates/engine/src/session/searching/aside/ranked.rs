//! The assistant's search with its plain words ranked (BM25F): a message needn't have every
//! word, and those with more of them, rarer ones, and ones in the subject, a sender's or
//! recipient's name or a file's name come first. The rest of the query (`from:`, `received:`, a
//! quoted phrase…) filters as the search box's does. A query with no plain words lists the
//! newest first, as the search box does.
//!
//! A word is looked for where the search box looks: the summary's parts, and the index's text and
//! files' names. How rare it is is counted over every message searched, as BM25 counts it over a
//! whole collection, so a filter that keeps few doesn't change what's rare. The best few are then
//! weighed again by the text the index keeps: how often the word is in it, against how long it
//! is.

use std::collections::{HashMap, HashSet};

use mailcraft_model::search::{Clause, Field as QueryField, Term, fold_word, tokens};

use super::*;

/// How much a word counts in each part of a message, against once in its text.
const SUBJECT_WEIGHT: f64 = 3.0;
const PEOPLE_WEIGHT: f64 = 2.0;
const NAMES_WEIGHT: f64 = 2.0;
/// BM25's usual constants: how soon more of a word stops counting, and how much a long text's
/// length counts against what it holds.
const K1: f64 = 1.2;
const B: f64 = 0.75;
/// How many of the best by their parts are weighed again by their kept text.
const RESCORED: usize = 200;
/// Most bytes of a text read to count its words.
const TEXT_READ: usize = 256 << 10;

/// Where a message has a word.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    subject: bool,
    people: bool,
    names: bool,
    text: bool,
}

/// The searches that tell where a message has a word.
struct WordChecks {
    folded: String,
    any: Query,
    subject: Query,
    people: Query,
    names: Query,
    text: Query,
}

impl WordChecks {
    fn new(w: &str) -> WordChecks {
        let words = |f: QueryField| Term::Words(f, vec![w.to_string()]);
        let one = |term: Term| Query { clauses: vec![Clause { term, negated: false }], problems: Vec::new() };
        WordChecks {
            folded: fold_word(w).into_owned(),
            any: one(words(QueryField::Any)),
            subject: one(words(QueryField::Subject)),
            people: one(Term::AnyOf(vec![words(QueryField::From), words(QueryField::To)])),
            names: one(words(QueryField::Attachment)),
            text: one(words(QueryField::Body)),
        }
    }
}

/// A message with some of the words.
struct Ranked {
    m: SharedSummary,
    /// Where it has each word (`None`: not at all).
    seen: Vec<Option<Seen>>,
    doc: Option<u32>,
    score: f64,
}

impl Session {
    /// Search `folders` for `q` (as typed in the search box), at once, its plain words ranked
    /// (see the module's notes): at most `most`, the best first. Nothing the window shows
    /// changes.
    pub(crate) fn rank_aside(&mut self, q: &str, folders: &[(String, String)], most: usize) -> FoundAside {
        let query = self.query_of(q);
        let (words, rest) = plain_words(&query);
        if words.is_empty() {
            return self.search_aside_of(&query, folders, most);
        }
        let kept = (!rest.is_empty()).then(|| self.search_aside_of(&rest, folders, usize::MAX));
        let keeps: Option<HashSet<MessageKey>> = kept.as_ref().map(|k| k.found.iter().map(|m| m.key.clone()).collect());
        let lookup = Query { clauses: vec![Clause { term: Term::Words(QueryField::Any, words.clone()), negated: false }], problems: Vec::new() };
        let checks: Vec<WordChecks> = words.iter().map(|w| WordChecks::new(w)).collect();
        let (mut ranked, mut considered, mut unchecked) = (Vec::new(), 0usize, kept.as_ref().map_or(0, |k| k.unchecked));
        let mut df = vec![0usize; checks.len()];
        let mut accounts: Vec<&str> = folders.iter().map(|(a, _)| a.as_str()).collect();
        accounts.dedup();
        let (lw, lp) = query_terms(&lookup);
        for account in accounts {
            let terms = self.looked_up_aside(account, &lw, &lp);
            for (_, folder) in folders.iter().filter(|(a, _)| a == account) {
                let messages = self.folder_state(account, folder).messages.clone();
                let reader = self.search_state.readers.get(account).and_then(|s| s.reader.as_ref());
                let index = reader.map(|r| Index::of(r, terms.as_ref(), folder));
                for m in messages.iter() {
                    considered += 1;
                    let st = SummaryText::for_query(m, &lookup);
                    let found: Vec<Verdict> = checks.iter().map(|c| classify(&c.any, m, &st, false, index, None)).collect();
                    for (n, v) in df.iter_mut().zip(&found) {
                        *n += usize::from(*v == Verdict::Yes);
                    }
                    if keeps.as_ref().is_some_and(|k| !k.contains(&m.key)) {
                        continue;
                    }
                    let seen = where_seen(&checks, &found, m, &st, index);
                    let unknown = found.iter().any(|v| matches!(v, Verdict::Verify(_) | Verdict::Missing | Verdict::CutShort));
                    if seen.iter().any(Option::is_some) {
                        let doc = reader.and_then(|r| r.doc(&m.key));
                        ranked.push(Ranked { m: m.clone(), seen, doc, score: 0.0 });
                    } else if unknown {
                        unchecked += 1;
                    }
                }
            }
        }
        let idf: Vec<f64> = df.iter().map(|df| rarity(considered, *df)).collect();
        for r in &mut ranked {
            r.score = score(&r.seen, &idf, &vec![None; checks.len()], 1.0);
        }
        by_score(&mut ranked);
        self.rescore(&mut ranked, &checks, &idf);
        let total = ranked.len();
        let found = ranked.into_iter().take(most).map(|r| r.m).collect();
        FoundAside { found, total, unchecked, ranked: true }
    }

    /// The best [`RESCORED`] weighed again by how often each word is in their kept text, against
    /// how long it is (against the average of theirs), then all put in order again.
    fn rescore(&mut self, ranked: &mut [Ranked], checks: &[WordChecks], idf: &[f64]) {
        let Some(store) = self.store.clone() else { return };
        let mut counted: HashMap<usize, (Vec<Option<u32>>, u32)> = HashMap::new();
        let mut moved: Vec<String> = Vec::new();
        for (i, r) in ranked.iter().enumerate().take(RESCORED) {
            let Some(doc) = r.doc else { continue };
            let Some(reader) = self.search_state.readers.get_mut(&r.m.key.account).and_then(|s| s.reader.as_mut()) else { continue };
            match reader.text(&store, doc) {
                Ok(Some(blob)) => {
                    counted.insert(i, counts(&blob.text, checks));
                }
                Ok(None) => {}
                // Its writer has moved on: said once an account, and read again by the next search.
                Err(e) => {
                    if !moved.iter().any(|a| *a == r.m.key.account) {
                        log::warn!("{}: a message's text couldn't be read to rank it: {e}", r.m.key.account);
                        moved.push(r.m.key.account.clone());
                    }
                }
            }
        }
        for account in &moved {
            self.index_moved_on(account);
        }
        if counted.is_empty() {
            return;
        }
        let average = (counted.values().map(|(_, len)| f64::from(*len)).sum::<f64>() / counted.len() as f64).max(1.0);
        for (i, (tf, len)) in &counted {
            if let Some(r) = ranked.get_mut(*i) {
                r.score = score(&r.seen, idf, tf, f64::from(*len) / average);
            }
        }
        by_score(ranked);
    }
}

/// Where `m` (its summary's text `st`) has each word it was found to have (`found`).
fn where_seen(checks: &[WordChecks], found: &[Verdict], m: &Summary, st: &SummaryText, index: Option<Index<'_>>) -> Vec<Option<Seen>> {
    let yes = |q: &Query| classify(q, m, st, false, index, None) == Verdict::Yes;
    checks
        .iter()
        .zip(found)
        .map(|(c, v)| {
            (*v == Verdict::Yes).then(|| {
                let s = Seen { subject: yes(&c.subject), people: yes(&c.people), names: yes(&c.names), text: yes(&c.text) };
                // Found, though no one part says where (an address as written): as text.
                if s.subject || s.people || s.names || s.text { s } else { Seen { text: true, ..s } }
            })
        })
        .collect()
}

/// `query`'s plain words (in no field, not negated), each once, and `query` without them.
fn plain_words(query: &Query) -> (Vec<String>, Query) {
    let mut words: Vec<String> = Vec::new();
    let mut rest = Query { clauses: Vec::new(), problems: query.problems.clone() };
    for c in &query.clauses {
        match &c.term {
            Term::Words(QueryField::Any, ws) if !c.negated => {
                for w in ws {
                    if !w.is_empty() && !words.contains(w) {
                        words.push(w.clone());
                    }
                }
            }
            _ => rest.clauses.push(c.clone()),
        }
    }
    (words, rest)
}

/// How often each word starts a word of `text` (its first [`TEXT_READ`] bytes; `None` where a
/// word's folded form is empty), and how many words it has.
fn counts(text: &str, checks: &[WordChecks]) -> (Vec<Option<u32>>, u32) {
    let mut end = text.len().min(TEXT_READ);
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let text = text.get(..end).unwrap_or_default();
    let mut tf: Vec<Option<u32>> = checks.iter().map(|c| (!c.folded.is_empty()).then_some(0)).collect();
    let mut len = 0u32;
    for t in tokens(text) {
        len = len.saturating_add(1);
        for (n, c) in tf.iter_mut().zip(checks) {
            if let Some(n) = n
                && t.starts_with(c.folded.as_str())
            {
                *n = n.saturating_add(1);
            }
        }
    }
    (tf, len)
}

/// A message's score: for each word it has, the word's rarity (`idf`) times how much it's there
/// (its parts weighed, and its text: `tf` times when counted, else once, against the text's
/// length, `length` times the average), more of it counting less and less.
fn score(seen: &[Option<Seen>], idf: &[f64], tf: &[Option<u32>], length: f64) -> f64 {
    let norm = length_norm(length, 1.0);
    seen.iter()
        .zip(idf)
        .zip(tf)
        .filter_map(|((s, idf), tf)| s.map(|s| (s, idf, tf)))
        .map(|(s, idf, tf)| {
            let text = if s.text { f64::from(tf.unwrap_or(1).max(1)) / norm } else { 0.0 };
            let parts = SUBJECT_WEIGHT * f64::from(u8::from(s.subject))
                + PEOPLE_WEIGHT * f64::from(u8::from(s.people))
                + NAMES_WEIGHT * f64::from(u8::from(s.names));
            saturated(*idf, parts + text)
        })
        .sum()
}

/// How rare a word is (BM25's idf): in `df` of `n` documents.
pub(crate) fn rarity(n: usize, df: usize) -> f64 {
    (1.0 + (n as f64 - df as f64 + 0.5) / (df as f64 + 0.5)).ln()
}

/// What a word of rarity `idf`, there `weighed` times (its parts weighed), counts for a
/// document: more of it counting less and less.
pub(crate) fn saturated(idf: f64, weighed: f64) -> f64 {
    idf * weighed * (K1 + 1.0) / (weighed + K1)
}

/// How a text of `length` words, against `average`, counts against what it holds (BM25's
/// length normalisation): a word in it counts `tf` / this.
pub(crate) fn length_norm(length: f64, average: f64) -> f64 {
    1.0 - B + B * if average > 0.0 { length / average } else { 1.0 }
}

/// The best first; of those as good, the newest.
fn by_score(ranked: &mut [Ranked]) {
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.m.date.cmp(&a.m.date)));
}
