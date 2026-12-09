//! Search by meaning's vectors kept in the agents' store (`local.meaning…`), for the network
//! layer's pass and searches ([`MeaningVectors`]). Each call is handed to the store's worker
//! (`store.rs`), which sends it to the helper, and waits for its answer: on the pool's own
//! threads (a pass's, a search's), never the window's.
//!
//! What the store answers is read as hostile: arrays no longer than asked for, numbers in range,
//! hits only of the messages asked about.

use super::store::Work;
use mailcraft_engine::store::Store;
use mailcraft_net::worker::{MeaningVectors, Nearby, NearestAsk, VectorsError, VectorsState};
use serde_json::{Value, json};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a call waits for room in the worker's queue, which agents' and the window's
/// requests share, before saying the store is busy.
const SEND_FOR: Duration = Duration::from_secs(2);
/// How often a call looks again for room in the queue meanwhile.
const SEND_EVERY: Duration = Duration::from_millis(25);
/// How long a call waits for its answer: a store starting for the first time, or an exact search
/// of a large mailbox, takes a while, but one that never answers doesn't hold a pass or a search.
const ANSWER_FOR: Duration = Duration::from_secs(30);

// The store's bounds on one request (`desktop_queries/meanings.rs`, `mail/meanings.rs`,
// `mail/nearest.rs`), kept here because Windows' app doesn't build those modules: a test on
// Linux and macOS checks they are the store's own.
/// The most vectors one `local.meaningAdd` takes.
pub(super) const ADD_MOST: usize = 64;
/// The most base64 one `local.meaningAdd` takes, all its vectors together.
pub(super) const ADD_TEXT_MOST: usize = 384 * 1024;
/// The most parts a vector has.
pub(super) const DIMS_MOST: usize = 8192;
/// The most identities one `local.meaningKnown` lists.
pub(super) const KNOWN_MOST: usize = 20_000;
/// The most identities one `local.meaningDrop` takes.
pub(super) const DROP_MOST: usize = 5_000;
/// The most hits one `local.meaningNearest` finds.
pub(super) const NEAREST_MOST: usize = 1_000;
/// The most identities one `local.meaningNearest` searches among.
pub(super) const AMONG_MOST: usize = 20_000;
/// The longest model name the store keeps, in bytes.
pub(super) const MODEL_MOST: usize = 4096;

/// Search by meaning's vectors in the agents' store: what the app gives the pool
/// (`Pool::set_meanings`) where the store runs.
pub(crate) struct AgentMeanings {
    /// The store's worker's queue, while it runs; `None` once `Events` is dropped (`store.rs`).
    /// Guard: the pool holds this as long as MailCraft runs, past `Events`. Were the sender held
    /// here itself, the worker's `recv` would never end, and `Events::drop`, which waits for the
    /// worker, would hang at quit.
    queue: Arc<Mutex<Option<SyncSender<Work>>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stopped() -> VectorsError {
    VectorsError::Unavailable("the agents' store has stopped".into())
}

/// The store answered in a form that can't be read: what it said isn't used.
fn malformed() -> VectorsError {
    VectorsError::Store("the agents' store's answer about search by meaning's vectors couldn't be read".into())
}

/// A vector's parts as the store takes them: base64 of their bytes.
pub(super) fn encoded(parts: &[i8]) -> String {
    let bytes: Vec<u8> = parts.iter().map(|p| u8::from_ne_bytes(p.to_ne_bytes())).collect();
    super::base64(&bytes)
}

/// Message identities as the store answered them: at most `most`, each a `u64`.
fn identities(value: &Value, most: usize) -> Result<Vec<u64>, VectorsError> {
    let list = value.as_array().filter(|ids| ids.len() <= most).ok_or_else(malformed)?;
    list.iter().map(|id| id.as_u64().ok_or_else(malformed)).collect()
}

/// A search's answer: how many vectors the asked model made the set has, and its hits, at most
/// `most`, each `[identity, likeness]` of a message searched among.
fn found(value: &Value, most: usize, among: Option<&std::collections::HashSet<u64>>) -> Result<Nearby, VectorsError> {
    let count = value["count"].as_u64().ok_or_else(malformed)?;
    let list = value["hits"].as_array().filter(|hits| hits.len() <= most).ok_or_else(malformed)?;
    let mut hits = Vec::with_capacity(list.len());
    for hit in list {
        let pair = hit.as_array().filter(|pair| pair.len() == 2).ok_or_else(malformed)?;
        let id = pair.first().and_then(Value::as_u64).ok_or_else(malformed)?;
        let likeness = pair.get(1).and_then(Value::as_i64).and_then(|l| i32::try_from(l).ok()).ok_or_else(malformed)?;
        if among.is_some_and(|among| !among.contains(&id)) {
            return Err(malformed());
        }
        hits.push((id, likeness));
    }
    Ok(Nearby { count, hits })
}

impl AgentMeanings {
    pub(super) fn new(queue: Arc<Mutex<Option<SyncSender<Work>>>>) -> AgentMeanings {
        AgentMeanings { queue }
    }

    /// Ask the store, and wait for its answer: `Unavailable` when its worker has stopped, has no
    /// room for the request, or doesn't answer in time.
    fn call(&self, method: &'static str, params: Value) -> Result<Value, VectorsError> {
        let (reply, answer) = mpsc::channel();
        let mut work = Work::Meaning { method, params, reply };
        let until = Instant::now() + SEND_FOR;
        loop {
            let sent = match lock(&self.queue).as_ref() {
                Some(queue) => queue.try_send(work),
                None => return Err(stopped()),
            };
            match sent {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => return Err(stopped()),
                Err(TrySendError::Full(again)) if Instant::now() < until => {
                    work = again;
                    std::thread::sleep(SEND_EVERY);
                }
                Err(TrySendError::Full(_)) => return Err(VectorsError::Unavailable("the agents' store is busy".into())),
            }
        }
        match answer.recv_timeout(ANSWER_FOR) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(VectorsError::Unavailable("the agents' store didn't answer in time".into())),
            Err(RecvTimeoutError::Disconnected) => Err(stopped()),
        }
    }

    /// Every account's vectors but `accounts`' let go; how many accounts' went.
    pub(crate) fn forget_except(&self, accounts: &[String]) -> Result<u64, VectorsError> {
        let value = self.call("local.meaningForget", json!({"except": accounts}))?;
        value["forgotten"].as_u64().ok_or_else(malformed)
    }

    /// One search, among at most [`AMONG_MOST`] messages.
    fn nearest_once(&self, account: &str, ask: &NearestAsk<'_>, most: usize, among: Option<&[u64]>) -> Result<Nearby, VectorsError> {
        let params = json!({
            "account": account,
            "model": ask.model,
            "query": encoded(ask.query),
            "most": most,
            "least": ask.least,
            "among": among,
        });
        found(&self.call("local.meaningNearest", params)?, most, ask.among)
    }
}

impl MeaningVectors for AgentMeanings {
    fn state(&self, account: &str) -> Result<VectorsState, VectorsError> {
        let value = self.call("local.meaningState", json!({"account": account}))?;
        let model = value["model"].as_str().filter(|m| m.len() <= MODEL_MOST).ok_or_else(malformed)?;
        let dims = value["dims"].as_u64().and_then(|d| usize::try_from(d).ok()).filter(|d| *d <= DIMS_MOST).ok_or_else(malformed)?;
        let count = value["count"].as_u64().ok_or_else(malformed)?;
        Ok(VectorsState { model: model.to_owned(), dims, count })
    }

    fn known(&self, account: &str, after: Option<u64>, most: usize) -> Result<Vec<u64>, VectorsError> {
        let most = most.min(KNOWN_MOST);
        if most == 0 {
            return Ok(Vec::new());
        }
        let value = self.call("local.meaningKnown", json!({"account": account, "after": after, "most": most}))?;
        identities(&value["ids"], most)
    }

    /// Sent in batches the store takes: at most [`ADD_MOST`] vectors and [`ADD_TEXT_MOST`] of
    /// base64 each. A vector longer than any the store keeps fails the whole addition, rather
    /// than be passed over and its message sent to the model again on every pass.
    fn add(&self, account: &str, model: &str, vectors: Vec<(u64, Vec<i8>)>) -> Result<(), VectorsError> {
        if vectors.iter().any(|(_, parts)| parts.len() > DIMS_MOST) {
            return Err(VectorsError::Store(format!("the agents' store keeps vectors of at most {DIMS_MOST} parts")));
        }
        let mut batch: Vec<Value> = Vec::new();
        let mut text = 0usize;
        for (id, parts) in vectors {
            let part = encoded(&parts);
            if !batch.is_empty() && (batch.len() >= ADD_MOST || text.saturating_add(part.len()) > ADD_TEXT_MOST) {
                self.call("local.meaningAdd", json!({"account": account, "model": model, "vectors": std::mem::take(&mut batch)}))?;
                text = 0;
            }
            text = text.saturating_add(part.len());
            batch.push(json!([id, part]));
        }
        if !batch.is_empty() {
            self.call("local.meaningAdd", json!({"account": account, "model": model, "vectors": batch}))?;
        }
        Ok(())
    }

    fn drop_ids(&self, account: &str, ids: &[u64]) -> Result<(), VectorsError> {
        for chunk in ids.chunks(DROP_MOST) {
            self.call("local.meaningDrop", json!({"account": account, "ids": chunk}))?;
        }
        Ok(())
    }

    /// Among more than [`AMONG_MOST`] messages, searched a part at a time: the likest of all are
    /// the likest of the likest of each part. With no question (the spam check's count alone),
    /// the count is the set's state: the store takes no empty vector.
    fn nearest(&self, account: &str, ask: &NearestAsk<'_>) -> Result<Nearby, VectorsError> {
        if ask.query.is_empty() {
            let state = self.state(account)?;
            let count = if state.model == ask.model { state.count } else { 0 };
            return Ok(Nearby { count, hits: Vec::new() });
        }
        let most = ask.most.min(NEAREST_MOST);
        let Some(among) = ask.among.filter(|among| among.len() > AMONG_MOST) else {
            let among: Option<Vec<u64>> = ask.among.map(|among| among.iter().copied().collect());
            let mut found = self.nearest_once(account, ask, most, among.as_deref())?;
            found.hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            return Ok(found);
        };
        let mut ids: Vec<u64> = among.iter().copied().collect();
        ids.sort_unstable();
        let mut all = Nearby::default();
        for chunk in ids.chunks(AMONG_MOST) {
            let part = self.nearest_once(account, ask, most, Some(chunk))?;
            all.count = part.count;
            all.hits.extend(part.hits);
        }
        all.hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        all.hits.truncate(most);
        Ok(all)
    }

    fn settle(&self, account: &str) -> Result<(), VectorsError> {
        self.call("local.meaningSettle", json!({"account": account})).map(drop)
    }

    /// Logged when it fails, without the account (an address), and left until the store next
    /// opens ([`forget_removed_accounts`]).
    fn account_removed(&self, account: &str) {
        if let Err(e) = self.call("local.meaningForget", json!({"account": account})) {
            log::warn!("search by meaning: a removed account's vectors couldn't be let go from the agents' store ({e})");
        }
    }
}

/// As the store opens, the vectors of accounts the cache no longer keeps let go: those of an
/// account removed while the store couldn't let them go (MailCraft quitting at once, the store
/// busy or refused), which [`AgentMeanings::account_removed`] only logs. A new account can take
/// a removed one's id (`Session::new_account_id`), and would list its vectors as its own. On a
/// thread of its own: the store can take a while to start, and this is the window's.
/// Guard: nothing goes when the accounts can't be read, nor when they read as none, since an
/// empty list lets every account's go. A missing or damaged `accounts.json` reads as none (the
/// damaged one set aside), and the accounts it held, brought back, would send all their mail
/// to the model again; the last account removed has its vectors let go as it's removed.
pub(crate) fn forget_removed_accounts(meanings: Arc<AgentMeanings>, store: &Store) -> Option<JoinHandle<()>> {
    let accounts: Vec<String> = match store.load_accounts() {
        Ok(configs) if configs.is_empty() => return None,
        Ok(configs) => configs.into_iter().map(|c| c.id).collect(),
        Err(e) => {
            log::warn!("search by meaning: the accounts couldn't be read, so no removed account's vectors were let go ({e})");
            return None;
        }
    };
    let forget = move || match meanings.forget_except(&accounts) {
        Ok(0) => {}
        Ok(n) => log::info!("search by meaning: the vectors of {n} removed accounts were let go"),
        Err(e) => log::warn!("search by meaning: removed accounts' vectors couldn't be let go from the agents' store ({e})"),
    };
    match std::thread::Builder::new().name("mail-meaning".into()).spawn(forget) {
        Ok(handle) => Some(handle),
        Err(e) => {
            log::warn!("search by meaning: removed accounts' vectors couldn't be let go: {e}");
            None
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_bounds_are_the_stores_own() {
        use mailcraft_agent_store::{desktop_queries::meanings as desktop, mail};
        assert_eq!(ADD_MOST, desktop::ADD_MOST);
        assert_eq!(ADD_TEXT_MOST, desktop::ADD_TEXT_MOST);
        assert_eq!(DIMS_MOST, mail::DIMS_MOST);
        assert_eq!(KNOWN_MOST, mail::KNOWN_MOST);
        assert_eq!(DROP_MOST, mail::DROP_MOST);
        assert_eq!(NEAREST_MOST, mail::NEAREST_MOST);
        assert_eq!(AMONG_MOST, mail::AMONG_MOST);
        assert_eq!(MODEL_MOST, mail::MODEL_MOST);
    }

    #[test]
    fn hostile_answers_are_refused() {
        let among: std::collections::HashSet<u64> = [1, 2].into_iter().collect();
        assert_eq!(found(&json!({"count":3,"hits":[[1,5],[2,4]]}), 2, Some(&among)).map(|f| f.hits), Ok(vec![(1, 5), (2, 4)]));
        // More hits than asked for, a message not searched among, a likeness out of range,
        // a hit that isn't a pair, a count that isn't one.
        assert_eq!(found(&json!({"count":3,"hits":[[1,5],[2,4]]}), 1, None), Err(malformed()));
        assert_eq!(found(&json!({"count":3,"hits":[[7,5]]}), 2, Some(&among)), Err(malformed()));
        assert_eq!(found(&json!({"count":3,"hits":[[1,i64::MAX]]}), 2, None), Err(malformed()));
        assert_eq!(found(&json!({"count":3,"hits":[[1]]}), 2, None), Err(malformed()));
        assert_eq!(found(&json!({"count":-1,"hits":[]}), 2, None), Err(malformed()));
        assert_eq!(found(&json!(null), 2, None), Err(malformed()));
        assert_eq!(identities(&json!([1, 2, 3]), 2), Err(malformed()));
        assert_eq!(identities(&json!([1, "2"]), 2), Err(malformed()));
        assert_eq!(identities(&json!([u64::MAX]), 2), Ok(vec![u64::MAX]));
    }

    #[test]
    fn parts_are_sent_as_their_bytes() {
        assert_eq!(encoded(&[-1, 0, 127, -127]), "/wB/gQ==");
    }
}
