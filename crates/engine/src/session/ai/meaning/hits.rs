//! The likest messages, as the network layer finds them in each account's vectors
//! ([`AiWork::MeaningNearest`]): asked once for a question, model, accounts and messages, and
//! kept a while ([`HITS_KEPT`] answers, the oldest let go past it), as a search waits for its
//! answer and is made again once it comes, and a chat asks again. An answer that says some
//! account couldn't be searched is used only by the searches made again as it comes: the next
//! asks again, as what failed (the network layer busy, a file not read) may have passed. How
//! many vectors each account has, as passes report it and answers say, is kept too: the spam
//! check sends no Junk to a model while an account has none.

use std::collections::{HashMap, HashSet, VecDeque};

use mailcraft_model::search::meaning::{AMONG_MOST, NEAREST_ASKED_MOST};
use mailcraft_model::{AiWork, FolderRole, Job, NearestIn};
use mailcraft_store::search::meaning_identity;

use super::searching::LEAST;
use crate::Session;

/// Answers kept, the oldest let go past it.
const HITS_KEPT: usize = 64;
/// Searches waiting for an answer, at most: past it the oldest is let go (one the network layer
/// never answers mustn't be kept for ever), and what waits for it goes on once its answer comes.
const ASKING_MOST: usize = 64;
/// How long an answer is used again after a pass changed an account it searched (seconds): a
/// pass reports every few seconds, and a search waiting for its answer is made again with it.
const HELD_FOR: i64 = 60;
/// How long an answer that says some account couldn't be searched is used again (seconds): only
/// in the second it came, by the searches waiting for it, made again then. Kept no longer, so a
/// failure that has passed isn't said again; kept that long, so they don't ask again in a loop.
const FAILED_HELD_FOR: i64 = 1;
/// Past [`AMONG_MOST`] messages, the account's likest are asked for, this many times as many (at
/// most [`NEAREST_ASKED_MOST`]), and what's outside the search set aside.
const WIDER: u32 = 4;

/// Each account's likest messages, by identity with how alike, likest first.
pub(crate) type Hits = Vec<(String, Vec<(u64, i32)>)>;

/// The likest messages as far as they're known.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Nearest {
    Ready(Hits),
    /// Asked for: search `id`'s answer brings them.
    Asked(u64),
    /// The vectors couldn't be searched: why.
    Failed(String),
}

/// What's asked: the likest of `accounts`' messages (as [`NearestIn`] limits them) to `vector`,
/// in vectors `model` made, at most `most` an account.
#[derive(Clone, Debug)]
pub(crate) struct NearestQuery {
    pub model: String,
    pub vector: Vec<i8>,
    pub most: u32,
    pub accounts: Vec<NearestIn>,
}

/// What names a query among those kept: its model, most, and hashes of its vector and of each
/// account's messages searched.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    model: String,
    vector: u64,
    most: u32,
    accounts: Vec<(String, Option<u64>)>,
}

impl Key {
    fn of(q: &NearestQuery) -> Key {
        let vector: Vec<u8> = q.vector.iter().flat_map(|x| x.to_le_bytes()).collect();
        let accounts = q
            .accounts
            .iter()
            .map(|a| {
                let among = a.among.as_ref().map(|ids| {
                    let bytes: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
                    mailcraft_model::hash::fnv1a(&bytes)
                });
                (a.account.clone(), among)
            })
            .collect();
        Key { model: q.model.clone(), vector: mailcraft_model::hash::fnv1a(&vector), most: q.most, accounts }
    }

    fn has(&self, account: &str) -> bool {
        self.accounts.iter().any(|(a, _)| a == account)
    }
}

/// An answer kept.
struct Kept {
    key: Key,
    found: Result<Hits, String>,
    /// When it came.
    at: i64,
    /// A pass changed an account it searched since.
    stale: bool,
    /// Some account it asked about couldn't be searched.
    failed: bool,
}

impl Kept {
    /// Whether it's used again `now`: one that failed only in the second it came, one a pass
    /// changed [`HELD_FOR`] more, any other till it's let go.
    fn usable(&self, now: i64) -> bool {
        if self.failed { now < self.at.saturating_add(FAILED_HELD_FOR) } else { !self.stale || now < self.at.saturating_add(HELD_FOR) }
    }
}

/// A search on its way.
struct Asked {
    key: Key,
    /// What its answer may hold: the accounts asked about.
    accounts: HashSet<String>,
}

/// The likest messages asked for and kept, and how many vectors each account has.
#[derive(Default)]
pub(crate) struct MeaningHits {
    kept: VecDeque<Kept>,
    asking: HashMap<u64, Asked>,
    /// How many vectors each account has, and the model that made them.
    counts: HashMap<String, (String, u64)>,
}

impl MeaningHits {
    /// A pass changed `account`'s vectors: what was found in them is asked again, once
    /// [`HELD_FOR`] went by.
    pub(in crate::session::ai) fn changed(&mut self, account: &str) {
        for k in self.kept.iter_mut().filter(|k| k.key.has(account)) {
            k.stale = true;
        }
    }

    /// How many vectors `model` made `account` has, as last said; none before it was.
    pub(in crate::session::ai) fn count(&self, account: &str, model: &str) -> Option<u64> {
        self.counts.get(account).filter(|(m, _)| m == model).map(|(_, n)| *n)
    }

    /// A pass of `model` over `account` said how many messages have a vector.
    pub(in crate::session::ai) fn counted(&mut self, account: &str, model: &str, count: u64) {
        self.counts.insert(account.to_string(), (model.to_string(), count));
    }

    fn found(&self, key: &Key, now: i64) -> Option<&Result<Hits, String>> {
        self.kept.iter().rev().find(|k| k.key == *key && k.usable(now)).map(|k| &k.found)
    }

    /// `found` kept for `key`: `failed` where some account couldn't be searched.
    fn keep(&mut self, key: Key, found: Result<Hits, String>, failed: bool, now: i64) {
        self.kept.retain(|k| k.key != key);
        self.kept.push_back(Kept { key, found, at: now, stale: false, failed });
        while self.kept.len() > HITS_KEPT {
            self.kept.pop_front();
        }
    }
}

/// `account`'s messages searched, for a search over `folders` of it.
enum Among {
    /// All it has vectors for.
    All,
    /// These.
    Some(Vec<u64>),
    /// More than may be named: its likest asked for, and what's outside the search set aside.
    TooMany,
}

impl Session {
    /// The likest messages `q` asks for: kept, on their way, or asked for now.
    pub(in crate::session::ai) fn nearest_hits(&mut self, q: NearestQuery) -> Nearest {
        let key = Key::of(&q);
        let now = self.clock.now;
        let hits = &mut self.ai.meaning.hits;
        match hits.found(&key, now) {
            Some(Ok(h)) => return Nearest::Ready(h.clone()),
            Some(Err(e)) => return Nearest::Failed(e.clone()),
            None => {}
        }
        if let Some((id, _)) = hits.asking.iter().find(|(_, a)| a.key == key) {
            return Nearest::Asked(*id);
        }
        if q.accounts.is_empty() {
            hits.keep(key, Ok(Vec::new()), false, now);
            return Nearest::Ready(Vec::new());
        }
        while hits.asking.len() >= ASKING_MOST {
            let Some(oldest) = hits.asking.keys().min().copied() else { break };
            hits.asking.remove(&oldest);
        }
        let id = self.ai.next_id();
        let accounts = q.accounts.iter().map(|a| a.account.clone()).collect();
        self.ai.meaning.hits.asking.insert(id, Asked { key, accounts });
        let work = AiWork::MeaningNearest { id, model: q.model, vector: q.vector, most: q.most, least: LEAST, accounts: q.accounts };
        self.jobs.push(Job::Ai { work });
        Nearest::Asked(id)
    }

    /// Search `id`'s answer came, if it was one asked: kept, as far as it's what was asked (an
    /// account not asked about let go, no more than asked for an account), with how many
    /// vectors each account has; then the spam check and the searches waiting for it go on.
    pub(in crate::session::ai) fn meaning_nearest_came(&mut self, id: u64, hits: Hits, counts: Vec<(String, u64)>, error: Option<String>) {
        let Some(asked) = self.ai.meaning.hits.asking.remove(&id) else {
            // Not asked, or let go past ASKING_MOST: whatever waits for it goes on without it
            // (a search asks again, or fails having waited its most).
            log::debug!("the likest messages came for a search no longer waiting");
            self.spam_likeness_nearest(id, &Err("the search was let go".into()));
            self.assistant_meaning_came(id);
            return;
        };
        let most = usize::try_from(asked.key.most.min(NEAREST_ASKED_MOST)).unwrap_or(0);
        let mut seen = HashSet::new();
        let hits: Hits = hits
            .into_iter()
            .filter(|(a, _)| asked.accounts.contains(a) && seen.insert(a.clone()))
            .map(|(a, mut found)| {
                found.truncate(most);
                (a, found)
            })
            .collect();
        for (account, count) in counts.into_iter().filter(|(a, _)| asked.accounts.contains(a)) {
            self.ai.meaning.hits.counted(&account, &asked.key.model, count);
        }
        let failed = error.is_some();
        let found = match error {
            // Some accounts searched: what they gave is used.
            Some(e) if hits.iter().all(|(_, h)| h.is_empty()) => Err(e),
            Some(e) => {
                log::warn!("search by meaning: some accounts' vectors couldn't be searched: {e}");
                Ok(hits)
            }
            None => Ok(hits),
        };
        let now = self.clock.now;
        self.ai.meaning.hits.keep(asked.key, found.clone(), failed, now);
        self.spam_likeness_nearest(id, &found);
        self.assistant_meaning_came(id);
    }

    /// What of `account` a search over `folders` of it searches, and how many of its likest
    /// to ask for where it's limited to too many to name: `most`, or more.
    pub(in crate::session::ai) fn nearest_in(&mut self, account: &str, folders: &[String], most: u32) -> (NearestIn, u32) {
        let account_in = |among| NearestIn { account: account.to_string(), among };
        match self.among(account, folders) {
            Among::All => (account_in(None), most),
            Among::Some(ids) => (account_in(Some(ids)), most),
            Among::TooMany => (account_in(None), most.saturating_mul(WIDER).min(NEAREST_ASKED_MOST)),
        }
    }

    /// What of `account` a search over `folders` of it searches: all it has vectors for when
    /// they're every folder search by meaning's pass embeds (all but Junk and Trash); else
    /// their messages, as long as there aren't too many.
    fn among(&mut self, account: &str, folders: &[String]) -> Among {
        let embedded: Vec<String> = self
            .account(account)
            .map(|a| {
                let embeds = |f: &&mailcraft_model::Folder| f.selectable && !matches!(f.role, FolderRole::Junk | FolderRole::Trash);
                a.folders.iter().filter(embeds).map(|f| f.path.clone()).collect()
            })
            .unwrap_or_default();
        if !embedded.is_empty() && embedded.iter().all(|f| folders.contains(f)) {
            return Among::All;
        }
        let mut ids = HashSet::new();
        for folder in folders {
            for m in &self.folder_state(account, folder).messages {
                ids.insert(meaning_identity(&m.key, &m.message_id, m.size));
                if ids.len() > AMONG_MOST {
                    return Among::TooMany;
                }
            }
        }
        let mut ids: Vec<u64> = ids.into_iter().collect();
        ids.sort_unstable();
        Among::Some(ids)
    }
}
