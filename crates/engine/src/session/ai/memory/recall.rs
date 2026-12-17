//! Recall by words: the facts a model may be given, ranked by BM25 over their folded words (what
//! they say, and what they're about), narrowed by kind and by what they're about. Pure: the
//! caller says which facts its model may read.

use std::collections::{HashMap, HashSet};

use mailcraft_model::search::tokens;

use super::book::{Book, Fact, Kind, Scope};

/// The most facts one recall gives, and how many when not said.
pub const RECALL_MOST: usize = 20;
pub const RECALL_FIRST: usize = 10;
/// The most words of a query ranked: the rest are left out.
const QUERY_WORDS_MOST: usize = 32;
/// BM25's usual constants: how soon a word said again stops counting, and how much a long fact
/// is marked down.
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// What to recall: words (none: the latest changed, pinned first), a kind, and what they're about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recall {
    pub query: String,
    pub kind: Option<Kind>,
    pub scope: Option<Scope>,
    pub limit: usize,
}

/// What a fact is about, as the model reads it.
pub(super) fn about(scope: &Scope) -> String {
    match scope {
        Scope::Global => "everything".into(),
        Scope::Account { id } => format!("account {id}"),
        Scope::Contact { address } => address.clone(),
        Scope::Deal { uid } => format!("deal {uid}"),
        Scope::Project { label } => format!("project {label}"),
    }
}

/// A fact's folded words: what it says and the words of what it's about.
fn words_of(fact: &Fact) -> Vec<String> {
    tokens(&fact.text).chain(tokens(&fact.scope.label())).map(|w| w.into_owned()).collect()
}

/// The facts of `book` that `may` lets the model be given, as `recall` asks, the best first: by
/// their words' BM25 score where it gives words (those with none of them left out), else pinned
/// first and the latest changed first. At most `recall.limit` (1 to [`RECALL_MOST`]).
pub fn recalled<'a>(book: &'a Book, recall: &Recall, may: impl Fn(&Fact) -> bool) -> Vec<&'a Fact> {
    let limit = recall.limit.clamp(1, RECALL_MOST);
    let candidates: Vec<&Fact> = book
        .facts
        .values()
        .filter(|f| recall.kind.is_none_or(|k| f.kind == k) && recall.scope.as_ref().is_none_or(|s| f.scope == *s))
        .filter(|f| may(f))
        .collect();
    let mut seen = HashSet::new();
    let query: Vec<String> = tokens(&recall.query).map(|w| w.into_owned()).filter(|w| seen.insert(w.clone())).take(QUERY_WORDS_MOST).collect();
    if query.is_empty() {
        let mut latest = candidates;
        latest.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated.cmp(&a.updated)).then_with(|| a.id.cmp(&b.id)));
        latest.truncate(limit);
        return latest;
    }
    let docs: Vec<(&Fact, Vec<String>)> = candidates.into_iter().map(|f| (f, words_of(f))).collect();
    let n = docs.len() as f64;
    let average = docs.iter().map(|(_, w)| w.len() as f64).sum::<f64>() / n.max(1.0);
    let holding: HashMap<&str, f64> =
        query.iter().map(|q| (q.as_str(), docs.iter().filter(|(_, words)| words.iter().any(|w| w == q)).count() as f64)).collect();
    let mut scored: Vec<(f64, &Fact)> = docs
        .iter()
        .filter_map(|(fact, words)| {
            let length = words.len() as f64;
            let score: f64 = query
                .iter()
                .map(|q| {
                    let times = words.iter().filter(|w| *w == q).count() as f64;
                    let holds = holding.get(q.as_str()).copied().unwrap_or(0.0);
                    let idf = ((n - holds + 0.5) / (holds + 0.5) + 1.0).ln();
                    idf * times * (K1 + 1.0) / (times + K1 * (1.0 - B + B * length / average.max(1.0)))
                })
                .sum();
            (score > 0.0).then_some((score, *fact))
        })
        .collect();
    scored.sort_by(|(x, a), (y, b)| y.total_cmp(x).then(b.updated.cmp(&a.updated)).then_with(|| a.id.cmp(&b.id)));
    scored.into_iter().take(limit).map(|(_, f)| f).collect()
}
