//! Search by meaning in a search: its question embedded by the model that made the mail's vectors
//! (each question's vector kept a while, as a chat asks again), each account's vectors searched
//! by the network layer for the messages likest it ([`super::hits`]), and those merged with what
//! its words found by reciprocal rank fusion ([`fused`]). Words alone rank what they find newest
//! first: meaning settles which of many are best, and finds what's about the question in other
//! words.

use std::collections::{HashMap, HashSet, VecDeque};

use mailcraft_model::search::meaning::{NEAREST_ACCOUNTS_MOST, NEAREST_ASKED_MOST, prefixes};
use mailcraft_model::{AiAnswer, AiWork, Job, MessageKey, SharedSummary};
use mailcraft_store::search::meaning_identity;

use super::super::{AiLogEntry, AiProfile, AiTask};
use super::hits::{Hits, Nearest, NearestQuery};
use super::{PURPOSE, model_name};
use crate::Session;

/// Questions' vectors kept, the oldest let go past it.
const QUERIES_KEPT: usize = 64;
/// The likest messages taken from an account's vectors, and the newest of what the words found
/// put beside them.
pub(crate) const NEAREST_MOST: usize = 200;
/// Reciprocal rank fusion's constant: a message's score is the sum, over the lists it's on, of
/// 1 / (`FUSION_K` + its place there), as its authors set it (Cormack, Clarke and Büttcher, 2009).
pub(crate) const FUSION_K: f64 = 60.0;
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

/// The messages likest a search's question, as far as they're known.
#[derive(Debug)]
pub(crate) enum NearestFound {
    /// Likest first.
    Ready(Vec<SharedSummary>),
    /// Asked for: search `id`'s answer brings them.
    Asked(u64),
    /// The vectors couldn't be searched: why.
    Failed(String),
}

/// A question asked of the model, for what (`purpose`, as the record of what went where says).
struct Asking {
    model: String,
    query: String,
    profile: String,
    purpose: &'static str,
    line: u64,
    sent: usize,
}

/// What search by meaning keeps for searches.
#[derive(Default)]
pub(crate) struct MeaningSearch {
    /// Questions' vectors (or why the model made none), by model and question, oldest first.
    queries: VecDeque<((String, String), Result<Vec<i8>, String>)>,
    asking: HashMap<u64, Asking>,
}

impl MeaningSearch {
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

/// Why a search made by its words alone ([`Session::by_words_alone`]) has nothing by meaning.
const WORDS_ALONE: &str = "its answer came, but couldn't be used";

impl Session {
    /// `run` with search by meaning saying at once that it can't be used, so a search finds by
    /// its words alone and says why: what a search that waited its most for search by meaning
    /// does rather than wait again, which could go on in a loop (its folder's messages changed
    /// as they were searched, an answer let go before it was used).
    pub(crate) fn by_words_alone<T>(&mut self, run: impl FnOnce(&mut Session) -> T) -> T {
        let before = std::mem::replace(&mut self.ai.meaning.words_only, true);
        let out = run(self);
        self.ai.meaning.words_only = before;
        out
    }

    /// `query` as search by meaning has it, to search the mail of `accounts`, for a chat that
    /// holds mail of `holds`: its vector, asked for when it isn't kept. Off where no account
    /// searched may go to the model chosen for it, or where the mail held may not (the
    /// question may quote it).
    pub(crate) fn meaning_query(&mut self, query: &str, accounts: &[String], holds: &[String]) -> QueryVector {
        match self.meaning_profile(accounts) {
            Some(p) => self.meaning_query_of(&p, query, holds, PURPOSE),
            None if self.ai.meaning.words_only => QueryVector::Failed(WORDS_ALONE.into()),
            None => QueryVector::Off,
        }
    }

    /// `query` embedded by `p`'s model, for a chat that holds mail of `holds`, recorded as for
    /// `purpose`: its vector, asked for when it isn't kept. Off where the mail held may not go to
    /// it (the question may quote it). What remembered facts are recalled by
    /// (`memory/vectors.rs`), as well as a search's mail.
    pub(crate) fn meaning_query_of(&mut self, p: &AiProfile, query: &str, holds: &[String], purpose: &'static str) -> QueryVector {
        if self.ai.meaning.words_only {
            return QueryVector::Failed(WORDS_ALONE.into());
        }
        let query: String = query.trim().chars().take(QUERY_CHARS).collect();
        if query.is_empty() || !self.prefs.ai.allows_all(p, holds) {
            return QueryVector::Off;
        }
        let model = model_name(p);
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
            purpose: purpose.into(),
            profile: p.name.clone(),
            server: super::super::ai_server(&p.endpoint.url),
            model: p.endpoint.model.clone(),
            account: (!holds.is_empty()).then(|| holds.join(", ")),
            sent: u64::try_from(text.len()).unwrap_or(u64::MAX),
            received: 0,
            outcome: "waiting".into(),
        });
        let asking = Asking { model, query, profile: p.id.clone(), purpose, line, sent: text.len() };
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
            self.ai_count(&a.profile, a.purpose, a.sent, &AiAnswer::default());
        }
        self.ai.meaning.search.keep(a.model, a.query, result);
        self.assistant_meaning_came(id);
        true
    }

    /// The profile whose model embeds a search's question over `accounts`: the first's whose
    /// mail may go to search by meaning's model.
    fn meaning_profile(&self, accounts: &[String]) -> Option<AiProfile> {
        accounts.iter().find_map(|a| self.ai_route(AiTask::Meaning, Some(a)).ok()).cloned()
    }

    /// The messages of `folders` likest `vector`, likest first, as the network layer finds them
    /// in vectors the question's model made: of the accounts whose mail may go to that model
    /// (no other is named to the network layer), at most [`NEAREST_MOST`] an account. Asked
    /// for where they aren't kept.
    pub(crate) fn meaning_nearest(&mut self, vector: &[i8], folders: &[(String, String)]) -> NearestFound {
        if self.ai.meaning.words_only {
            return NearestFound::Failed(WORDS_ALONE.into());
        }
        let mut accounts: Vec<String> = Vec::new();
        for (a, _) in folders {
            if !accounts.contains(a) {
                accounts.push(a.clone());
            }
        }
        let Some(model) = self.meaning_profile(&accounts).map(|p| model_name(&p)) else { return NearestFound::Ready(Vec::new()) };
        let wanted = u32::try_from(NEAREST_MOST).unwrap_or(NEAREST_ASKED_MOST);
        let (mut asked, mut most) = (Vec::new(), wanted);
        for account in &accounts {
            // Vectors another model made aren't searched with this one's question.
            if !self.ai_route(AiTask::Meaning, Some(account)).is_ok_and(|p| model_name(p) == model) {
                continue;
            }
            let of: Vec<String> = folders.iter().filter(|(a, _)| a == account).map(|(_, f)| f.clone()).collect();
            let (within, m) = self.nearest_in(account, &of, wanted);
            most = most.max(m);
            asked.push(within);
        }
        asked.truncate(NEAREST_ACCOUNTS_MOST);
        match self.nearest_hits(NearestQuery { model, vector: vector.to_vec(), most, accounts: asked }) {
            Nearest::Asked(id) => NearestFound::Asked(id),
            Nearest::Failed(why) => NearestFound::Failed(why),
            Nearest::Ready(hits) => NearestFound::Ready(self.found_in(hits, folders)),
        }
    }

    /// `hits`' messages in `folders`, likest first (the newer first where they tie), at most
    /// [`NEAREST_MOST`] an account.
    fn found_in(&mut self, hits: Hits, folders: &[(String, String)]) -> Vec<SharedSummary> {
        let mut found: Vec<(i32, SharedSummary)> = Vec::new();
        for (account, near) in hits {
            let near: HashMap<u64, i32> = near.into_iter().collect();
            if near.is_empty() {
                continue;
            }
            let (mut seen, mut mine) = (HashSet::new(), Vec::new());
            for (_, folder) in folders.iter().filter(|(a, _)| *a == account) {
                for m in &self.folder_state(&account, folder).messages {
                    let id = meaning_identity(&m.key, &m.message_id, m.size);
                    if let Some(l) = near.get(&id)
                        && seen.insert(id)
                    {
                        mine.push((*l, m.clone()));
                    }
                }
            }
            mine.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.date.cmp(&a.1.date)));
            mine.truncate(NEAREST_MOST);
            found.extend(mine);
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.date.cmp(&a.1.date)));
        found.into_iter().map(|(_, m)| m).collect()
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
