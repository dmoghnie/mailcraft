//! Search by meaning in a search: its question embedded by the model that made the mail's vectors
//! (each question's vector kept a while, as a chat asks again), each account's vectors searched
//! for the messages likest it, and those merged with what its words found by reciprocal rank
//! fusion ([`fused`]). Words alone rank what they find newest first: meaning settles which of
//! many are best, and finds what's about the question in other words.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use mailcraft_model::search::meaning::prefixes;
use mailcraft_model::{AiAnswer, AiWork, Job, MessageKey, SharedSummary};
use mailcraft_store::search::{Meanings, meaning_identity};

use super::super::{AiLogEntry, AiTask};
use super::{PURPOSE, model_name};
use crate::Session;

/// Questions' vectors kept, the oldest let go past it.
const QUERIES_KEPT: usize = 64;
/// The likest messages taken from an account's vectors, and the newest of what the words found
/// put beside them.
pub(crate) const NEAREST_MOST: usize = 200;
/// How long vectors read for a search are searched again, while a pass adds to them, before
/// they're read again (seconds).
const HELD_FOR: i64 = 60;
/// Reciprocal rank fusion's constant: a message's score is the sum, over the lists it's on, of
/// 1 / (`FUSION_K` + its place there), as its authors set it (Cormack, Clarke and Büttcher, 2009).
const FUSION_K: f64 = 60.0;
/// The least alike a message is kept: a cosine of 0.2 (127² is a cosine of 1). Less is no
/// more alike than unrelated text.
pub(crate) const LEAST: i32 = 127 * 127 / 5;
/// What of a question is embedded, in characters.
const QUERY_CHARS: usize = 2_000;

/// A search's question as search by meaning has it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueryVector {
    /// Not searched by meaning: no model is chosen for it, or the mail may not go to it.
    Off,
    /// Its vector.
    Ready(Vec<i8>),
    /// Asked for: question `id`'s answer brings it.
    Asked(u64),
    /// The model couldn't make it: why.
    Failed(String),
}

/// A question asked of the model.
struct Asking {
    model: String,
    query: String,
    profile: String,
    line: u64,
    sent: usize,
}

/// An account's vectors as read for searching.
struct Held {
    meanings: Arc<Meanings>,
    read: i64,
    /// A pass added to them since.
    changed: bool,
}

/// What search by meaning keeps for searches.
#[derive(Default)]
pub(crate) struct MeaningSearch {
    /// Questions' vectors (or why the model made none), by model and question, oldest first.
    queries: VecDeque<((String, String), Result<Vec<i8>, String>)>,
    asking: HashMap<u64, Asking>,
    held: HashMap<String, Held>,
}

impl MeaningSearch {
    /// A pass added to `account`'s vectors: read again for the next search, at most every
    /// [`HELD_FOR`].
    pub(in crate::session::ai) fn changed(&mut self, account: &str) {
        if let Some(h) = self.held.get_mut(account) {
            h.changed = true;
        }
    }

    fn kept(&self, model: &str, query: &str) -> Option<&Result<Vec<i8>, String>> {
        self.queries.iter().find(|((m, q), _)| m == model && q == query).map(|(_, r)| r)
    }

    fn keep(&mut self, model: String, query: String, r: Result<Vec<i8>, String>) {
        self.queries.retain(|((m, q), _)| *m != model || *q != query);
        self.queries.push_back(((model, query), r));
        while self.queries.len() > QUERIES_KEPT {
            self.queries.pop_front();
        }
    }
}

impl Session {
    /// `query` as search by meaning has it, to search the mail of `accounts`, for a chat that
    /// holds mail of `holds`: its vector, asked for when it isn't kept. Off where no account
    /// searched may go to the model chosen for it, or where the mail held may not (the
    /// question may quote it).
    pub(crate) fn meaning_query(&mut self, query: &str, accounts: &[String], holds: &[String]) -> QueryVector {
        let query: String = query.trim().chars().take(QUERY_CHARS).collect();
        let Some(p) = accounts.iter().find_map(|a| self.ai_route(AiTask::Meaning, Some(a)).ok()).cloned() else { return QueryVector::Off };
        if query.is_empty() || !self.prefs.ai.allows_all(&p, holds) {
            return QueryVector::Off;
        }
        let model = model_name(&p);
        match self.ai.meaning.search.kept(&model, &query) {
            Some(Ok(v)) => return QueryVector::Ready(v.clone()),
            Some(Err(e)) => return QueryVector::Failed(e.clone()),
            None => {}
        }
        if let Some((id, _)) = self.ai.meaning.search.asking.iter().find(|(_, a)| a.model == model && a.query == query) {
            return QueryVector::Asked(*id);
        }
        let id = self.ai.next_id();
        let text = format!("{}{query}", prefixes(&p.endpoint.model).0);
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: PURPOSE.into(),
            profile: p.name.clone(),
            server: super::super::ai_server(&p.endpoint.url),
            model: p.endpoint.model.clone(),
            account: (!holds.is_empty()).then(|| holds.join(", ")),
            sent: u64::try_from(text.len()).unwrap_or(u64::MAX),
            received: 0,
            outcome: "waiting".into(),
        });
        let asking = Asking { model, query, profile: p.id.clone(), line, sent: text.len() };
        self.ai.meaning.search.asking.insert(id, asking);
        self.jobs.push(Job::Ai { work: AiWork::Embed { id, endpoint: p.endpoint.clone(), key: p.has_key.then(|| p.id.clone()), texts: vec![text] } });
        QueryVector::Asked(id)
    }

    /// The vector question `id` asked for came, or why it didn't: kept, and the searches waiting
    /// for it go on. Whether it was search by meaning's.
    pub(in crate::session::ai) fn meaning_embedded(&mut self, id: u64, vectors: Vec<Vec<i8>>, error: Option<String>) -> bool {
        let Some(a) = self.ai.meaning.search.asking.remove(&id) else { return false };
        let result = match (vectors.into_iter().next(), error) {
            (_, Some(e)) => Err(e),
            (Some(v), None) => Ok(v),
            (None, None) => Err("the model sent no vector".into()),
        };
        self.ai_settle(a.line, if result.is_ok() { "answered" } else { "failed" }, 0);
        if result.is_ok() {
            self.ai_count(&a.profile, a.sent, &AiAnswer::default());
        }
        self.ai.meaning.search.keep(a.model, a.query, result);
        self.assistant_meaning_came(id);
        true
    }

    /// The messages of `folders` likest `vector`, likest first: of the accounts whose mail may
    /// go to search by meaning's model, at most [`NEAREST_MOST`] an account.
    pub(crate) fn meaning_nearest(&mut self, vector: &[i8], folders: &[(String, String)]) -> Vec<SharedSummary> {
        let mut accounts: Vec<String> = folders.iter().map(|(a, _)| a.clone()).collect();
        accounts.sort();
        accounts.dedup();
        let mut found: Vec<(i32, SharedSummary)> = Vec::new();
        for account in accounts {
            if self.ai_route(AiTask::Meaning, Some(&account)).is_err() {
                continue;
            }
            let Some(meanings) = self.meanings_held(&account) else { continue };
            let near: HashMap<u64, i32> = meanings.nearest(vector, NEAREST_MOST, LEAST).into_iter().collect();
            if near.is_empty() {
                continue;
            }
            let mut seen = HashSet::new();
            for (_, folder) in folders.iter().filter(|(a, _)| *a == account) {
                for m in &self.folder_state(&account, folder).messages {
                    let id = meaning_identity(&m.key, &m.message_id, m.size);
                    if let Some(l) = near.get(&id)
                        && seen.insert(id)
                    {
                        found.push((*l, m.clone()));
                    }
                }
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.date.cmp(&a.1.date)));
        found.into_iter().map(|(_, m)| m).collect()
    }

    /// `account`'s vectors, read again once a pass added to them and [`HELD_FOR`] went by; none
    /// where they can't be read.
    pub(in crate::session::ai) fn meanings_held(&mut self, account: &str) -> Option<Arc<Meanings>> {
        let now = self.clock.now;
        let store = self.store.clone()?;
        if let Some(h) = self.ai.meaning.search.held.get(account)
            && (!h.changed || now < h.read.saturating_add(HELD_FOR))
        {
            return Some(h.meanings.clone());
        }
        match Meanings::open(&store, account) {
            Ok(m) => {
                let meanings = Arc::new(m);
                self.ai.meaning.search.held.insert(account.to_string(), Held { meanings: meanings.clone(), read: now, changed: false });
                Some(meanings)
            }
            Err(e) => {
                log::warn!("search by meaning: an account's vectors couldn't be read: {e}");
                None
            }
        }
    }
}

/// What the words found (`words`, the best first) and what's likest the question (`meaning`, likest
/// first) as one list, the best first: by reciprocal rank fusion, a message's score the sum over
/// the lists it's on of 1 / ([`FUSION_K`] + its place there); the newer first where they tie.
pub(crate) fn fused(words: &[SharedSummary], meaning: &[SharedSummary]) -> Vec<SharedSummary> {
    let mut scores: HashMap<&MessageKey, (f64, &SharedSummary)> = HashMap::new();
    for list in [words, meaning] {
        for (place, m) in list.iter().enumerate() {
            let add = 1.0 / (FUSION_K + place as f64 + 1.0);
            scores.entry(&m.key).or_insert((0.0, m)).0 += add;
        }
    }
    let mut all: Vec<(f64, &SharedSummary)> = scores.into_values().collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.date.cmp(&a.1.date)).then_with(|| a.1.key.cmp(&b.1.key)));
    all.into_iter().map(|(_, m)| m.clone()).collect()
}
