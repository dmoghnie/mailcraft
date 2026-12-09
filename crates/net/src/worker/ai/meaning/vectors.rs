//! Where search by meaning's vectors are kept, as the pass sees it: a [`MeaningVectors`], one set
//! of vectors an account, made by one model. The pool's is [`FileMeanings`], the files beside the
//! word index ([`Meanings`]); the app may give it another (`Pool::set_meanings`). What a
//! backend answers is checked by the pass as any answer from elsewhere is.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mailcraft_store::Store;
use mailcraft_store::search::Meanings;

use super::super::super::lock;

/// Why vectors couldn't be read or kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VectorsError {
    /// Where they're kept can't be reached now (not started, busy, stopped): asked again later.
    Unavailable(String),
    /// No room is left for more.
    Full,
    /// Refused, or failed, for the reason given.
    Store(String),
}

impl std::fmt::Display for VectorsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VectorsError::Unavailable(why) => write!(f, "search by meaning's vectors can't be reached now: {why}"),
            VectorsError::Full => f.write_str("there's no room left for search by meaning's vectors"),
            VectorsError::Store(why) => f.write_str(why),
        }
    }
}

/// An account's vectors, in short.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VectorsState {
    /// The model that made them (its server and name): empty when there are none.
    pub model: String,
    /// How many parts each has: 0 when there are none.
    pub dims: usize,
    /// How many messages have one.
    pub count: u64,
}

/// Where search by meaning's vectors are kept, one set an account. Called from the pool's own
/// threads (a pass's, a search's), never the window's, so an answer may take a while; each
/// says why it couldn't be had rather than waiting without end.
pub trait MeaningVectors: Send + Sync {
    /// The account's set, in short.
    fn state(&self, account: &str) -> Result<VectorsState, VectorsError>;
    /// The identities of the messages with a vector, smallest first: at most `most`, each above
    /// `after` (from the start, none). An empty page is the end.
    fn known(&self, account: &str, after: Option<u64>, most: usize) -> Result<Vec<u64>, VectorsError>;
    /// Vectors `model` made, kept: another model's set, or one of other lengths, is replaced. A
    /// vector of another length than the rest, or of a message that has one, is passed over.
    fn add(&self, account: &str, model: &str, vectors: Vec<(u64, Vec<i8>)>) -> Result<(), VectorsError>;
    /// The vectors of messages gone let go. One may keep some a while, where letting them go
    /// costs more than keeping them (the files' rule: once more than a quarter are of none).
    fn drop_ids(&self, account: &str, ids: &[u64]) -> Result<(), VectorsError>;
    /// A pass over the account ended, however it ended: what was held for it let go.
    fn settle(&self, account: &str) -> Result<(), VectorsError>;
    /// The account removed: its vectors go, where the account's own removal doesn't take them.
    fn account_removed(&self, account: &str);
}

/// Vectors kept in files beside the word index (`<account>/meaning/v1/`, [`Meanings`]): the
/// pool's own, and the only kind the CLI, the phones and the browser have.
pub struct FileMeanings {
    store: Store,
    /// Each account's, read once by a pass and held till it settles: read again for every turn,
    /// a large mailbox's would be read from disk each time.
    held: Mutex<HashMap<String, Arc<Mutex<Meanings>>>>,
}

impl FileMeanings {
    pub fn new(store: Store) -> FileMeanings {
        FileMeanings { store, held: Mutex::default() }
    }

    /// `account`'s vectors, read when they aren't held (a damaged file set aside: [`Meanings::open`]).
    fn held(&self, account: &str) -> Result<Arc<Mutex<Meanings>>, VectorsError> {
        if let Some(m) = lock(&self.held).get(account) {
            return Ok(m.clone());
        }
        let opened = Arc::new(Mutex::new(Meanings::open(&self.store, account).map_err(store_error)?));
        // Another thread may have read them meanwhile: the first held is the one used.
        Ok(lock(&self.held).entry(account.to_string()).or_insert(opened).clone())
    }
}

fn store_error(e: mailcraft_store::StoreError) -> VectorsError {
    VectorsError::Store(e.to_string())
}

impl MeaningVectors for FileMeanings {
    fn state(&self, account: &str) -> Result<VectorsState, VectorsError> {
        let held = self.held(account)?;
        let m = lock(&held);
        let dims = m.vectors().next().map_or(0, |(_, v)| v.len());
        Ok(VectorsState { model: m.model().to_string(), dims, count: u64::try_from(m.len()).unwrap_or(u64::MAX) })
    }

    fn known(&self, account: &str, after: Option<u64>, most: usize) -> Result<Vec<u64>, VectorsError> {
        let held = self.held(account)?;
        let mut page: Vec<u64> = lock(&held).vectors().map(|(id, _)| id).filter(|id| after.is_none_or(|a| *id > a)).collect();
        if page.len() > most {
            page.select_nth_unstable(most);
            page.truncate(most);
        }
        page.sort_unstable();
        Ok(page)
    }

    fn add(&self, account: &str, model: &str, vectors: Vec<(u64, Vec<i8>)>) -> Result<(), VectorsError> {
        let held = self.held(account)?;
        let result = lock(&held).add(&self.store, account, model, vectors);
        result.map_err(store_error)
    }

    fn drop_ids(&self, account: &str, ids: &[u64]) -> Result<(), VectorsError> {
        if ids.is_empty() {
            return Ok(());
        }
        let held = self.held(account)?;
        let mut m = lock(&held);
        let dead: HashSet<u64> = ids.iter().copied().collect();
        let live: HashSet<u64> = m.vectors().map(|(id, _)| id).filter(|id| !dead.contains(id)).collect();
        m.keep_only(&self.store, account, &live).map(drop).map_err(store_error)
    }

    fn settle(&self, account: &str) -> Result<(), VectorsError> {
        lock(&self.held).remove(account);
        Ok(())
    }

    /// Nothing more to do: the vectors are in the account's folder, which its removal deals with
    /// (`Store::remove_account`: a data file kept keeps them, for whoever takes it on).
    fn account_removed(&self, account: &str) {
        lock(&self.held).remove(account);
    }
}
