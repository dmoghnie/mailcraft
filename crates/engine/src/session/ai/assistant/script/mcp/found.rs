//! `find_tools`' ranking: the tools the MCP servers listed, ranked for a query's words by BM25F
//! as the assistant's mail search ranks messages (`session/searching/aside/ranked.rs`, its
//! rarity and saturation reused): a tool needn't have every word; one with more of them, rarer
//! ones, and ones in its name or title comes first. A word matches the start of a word, as the
//! search box's do (`find` finds `finding`).

use mailcraft_model::McpTool;
use mailcraft_model::search::tokens;

use crate::session::{length_norm, rarity, saturated};

/// How much a word counts in a tool's name and title, against once in what it does.
const NAME_WEIGHT: f64 = 3.0;
const TITLE_WEIGHT: f64 = 2.0;
/// The most words of a query looked for.
const WORDS_MOST: usize = 16;

/// A text's words, folded as search folds them.
fn words_of(text: &str) -> Vec<String> {
    tokens(text).map(|t| t.into_owned()).collect()
}

/// Where a tool has each of a query's words, and how often in what it does.
struct Seen {
    name: bool,
    title: bool,
    about: u32,
}

/// The query's words, folded, once each, at most [`WORDS_MOST`].
fn query_words(query: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for w in words_of(query) {
        if !words.contains(&w) && words.len() < WORDS_MOST {
            words.push(w);
        }
    }
    words
}

/// `tools` ranked for `query`: the index of each that has some of its words, the best first (of
/// those as good, the order listed); every one, as listed, for a query with no words.
pub(super) fn ranked(query: &str, tools: &[&McpTool]) -> Vec<usize> {
    let words = query_words(query);
    if words.is_empty() {
        return (0..tools.len()).collect();
    }
    let has = |text: &[String], w: &str| text.iter().any(|t| t.starts_with(w));
    let mut seen: Vec<Vec<Option<Seen>>> = Vec::with_capacity(tools.len());
    let mut lengths: Vec<f64> = Vec::with_capacity(tools.len());
    for t in tools {
        let (name, title, about) = (words_of(&t.name.replace(['_', '-', '.'], " ")), words_of(&t.title), words_of(&t.about));
        lengths.push(about.len() as f64);
        let per_word = words
            .iter()
            .map(|w| {
                let s = Seen {
                    name: has(&name, w),
                    title: has(&title, w),
                    about: u32::try_from(about.iter().filter(|a| a.starts_with(w.as_str())).count()).unwrap_or(u32::MAX),
                };
                (s.name || s.title || s.about > 0).then_some(s)
            })
            .collect();
        seen.push(per_word);
    }
    let n = tools.len();
    let idf: Vec<f64> = (0..words.len()).map(|i| rarity(n, seen.iter().filter(|s| s.get(i).is_some_and(Option::is_some)).count())).collect();
    let average = if n == 0 { 0.0 } else { lengths.iter().sum::<f64>() / n as f64 };
    let mut scored: Vec<(f64, usize)> = seen
        .iter()
        .enumerate()
        .filter(|(_, s)| s.iter().any(Option::is_some))
        .map(|(i, s)| {
            let norm = length_norm(lengths.get(i).copied().unwrap_or(0.0), average);
            let score = s
                .iter()
                .zip(&idf)
                .filter_map(|(s, idf)| s.as_ref().map(|s| (s, idf)))
                .map(|(s, idf)| {
                    let parts = NAME_WEIGHT * f64::from(u8::from(s.name)) + TITLE_WEIGHT * f64::from(u8::from(s.title));
                    saturated(*idf, parts + f64::from(s.about) / norm)
                })
                .sum();
            (score, i)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}
