//! Search by meaning's searches ([`AiWork::MeaningNearest`]): each account's vectors searched
//! for the messages likest a question's, where the pool keeps them ([`MeaningVectors::nearest`]),
//! on a thread of its own, stopped between accounts. What's asked is checked against the caps
//! first, and what comes back as any answer from elsewhere is.
//!
//! [`AiWork::MeaningNearest`]: mailcraft_model::AiWork::MeaningNearest

use std::collections::HashSet;

use mailcraft_model::search::meaning::{AMONG_MOST, MEANING_DIMS_MOST, NEAREST_ACCOUNTS_MOST, NEAREST_ASKED_MOST};
use mailcraft_model::{AiDone, Event, NearestIn};

use super::super::super::routing::spawn;
use super::super::super::{Pool, lock};
use super::super::Asking;
use super::{MeaningVectors, NearestAsk};

/// At most this many searches at once: past that, one is answered at once with why, so a
/// command run in a loop can't start threads without end.
const SEARCHING_MOST: usize = 4;
/// What a search stopped ends with.
const STOPPED: &str = "the search was stopped";

/// A search, as asked.
pub(in crate::worker) struct Search {
    pub id: u64,
    pub model: String,
    pub vector: Vec<i8>,
    pub most: u32,
    pub least: i32,
    pub accounts: Vec<NearestIn>,
}

impl Pool {
    pub(in crate::worker) fn meaning_nearest(&self, search: Search) {
        let id = search.id;
        let failed = |error: String| Event::Ai { done: AiDone::MeaningNearest { id, hits: Vec::new(), counts: Vec::new(), error: Some(error) } };
        if let Err(why) = asked_fits(&search) {
            return self.sink.emit(failed(why));
        }
        let Some(slot) = Asking::take(&self.searching, SEARCHING_MOST) else {
            return self.sink.emit(failed(format!("MailCraft is already searching by meaning {SEARCHING_MOST} times; search again once one ends")));
        };
        let stop = crate::ai::Stop::default();
        lock(&self.stops).insert(id, stop.clone());
        let (sink, stops, meanings) = (self.sink.clone(), self.stops.clone(), self.meanings.clone());
        let spawned = spawn("mail-meaning-search", move || {
            let _slot = slot;
            let done = searched(meanings.as_ref(), &search, &stop);
            lock(&stops).remove(&id);
            sink.emit(Event::Ai { done });
        });
        if let Err(e) = spawned {
            lock(&self.stops).remove(&id);
            self.sink.emit(failed(e.to_string()));
        }
    }
}

/// Why `search` asks more than a search may: too many accounts, too long a vector, too many
/// messages to search among.
fn asked_fits(search: &Search) -> Result<(), String> {
    if search.accounts.len() > NEAREST_ACCOUNTS_MOST {
        return Err(format!("search by meaning searches at most {NEAREST_ACCOUNTS_MOST} accounts at once"));
    }
    if search.vector.len() > MEANING_DIMS_MOST {
        return Err("the question's vector is longer than any model's".into());
    }
    if search.accounts.iter().any(|a| a.among.as_ref().is_some_and(|ids| ids.len() > AMONG_MOST)) {
        return Err(format!("search by meaning searches among at most {AMONG_MOST} messages of an account"));
    }
    Ok(())
}

/// Each account searched in turn, until it's stopped. One whose vectors can't be read is left
/// out (no hits, no count) and the rest still searched, as each account's vectors are apart
/// (one locked or unreadable file mustn't cost the others' likest); the first such error is
/// why the answer is short.
fn searched(meanings: &dyn MeaningVectors, search: &Search, stop: &crate::ai::Stop) -> AiDone {
    let most = usize::try_from(search.most.min(NEAREST_ASKED_MOST)).unwrap_or(0);
    let (mut hits, mut counts) = (Vec::new(), Vec::new());
    let mut error = None;
    for a in &search.accounts {
        if stop.stopped() {
            break;
        }
        let among: Option<HashSet<u64>> = a.among.as_ref().map(|ids| ids.iter().copied().collect());
        let ask = NearestAsk { model: &search.model, query: &search.vector, most, least: search.least, among: among.as_ref() };
        match meanings.nearest(&a.account, &ask) {
            Ok(found) => {
                counts.push((a.account.clone(), found.count));
                if most > 0 {
                    hits.push((a.account.clone(), checked(found.hits, &ask)));
                }
            }
            Err(e) => {
                error.get_or_insert_with(|| e.to_string());
            }
        }
    }
    if error.is_none() && stop.stopped() {
        error = Some(STOPPED.into());
    }
    AiDone::MeaningNearest { id: search.id, hits, counts, error }
}

/// What a backend found, as `ask` asked it: each message once, among those asked about, at
/// least as alike as asked, likest first (then by identity), and no more than asked for.
fn checked(found: Vec<(u64, i32)>, ask: &NearestAsk<'_>) -> Vec<(u64, i32)> {
    let mut seen = HashSet::new();
    let mut kept: Vec<(u64, i32)> =
        found.into_iter().filter(|(id, l)| *l >= ask.least && ask.among.is_none_or(|a| a.contains(id)) && seen.insert(*id)).collect();
    kept.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    kept.truncate(ask.most);
    kept
}
