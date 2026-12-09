//! Where search by meaning's vectors are kept, as the pass sees it: a [`MeaningVectors`], one set
//! of vectors an account, made by one model. The pool's is [`FileMeanings`], the files beside the
//! word index ([`Meanings`]); the app may give it another (`Pool::set_meanings`). What a
//! backend answers is checked by the pass as any answer from elsewhere is.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mailcraft_store::Store;
use mailcraft_store::search::Meanings;

use super::super::super::lock;

/// How long vectors read for a search are searched again before they're read again, where no
/// pass holds them: the pass's changes let them go at once, another program's (the CLI's) not.
const SEARCHED_FOR: Duration = Duration::from_secs(60);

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

/// A search of an account's vectors for the messages likest a question's.
#[derive(Clone, Copy, Debug)]
pub struct NearestAsk<'a> {
    /// The model that made the question's vector (its server and name).
    pub model: &'a str,
    pub query: &'a [i8],
    /// How many are wanted at most: none, the count alone.
    pub most: usize,
    /// The least alike one is kept ([`mailcraft_model::search::meaning::likeness`]).
    pub least: i32,
    /// The messages searched, by identity: none, all the account's.
    pub among: Option<&'a HashSet<u64>>,
}

/// What a search of an account's vectors found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nearby {
    /// How many vectors the asked model made it has: none where its are another model's.
    pub count: u64,
    /// The likest messages, by identity with how alike, likest first.
    pub hits: Vec<(u64, i32)>,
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
    /// The messages likest `ask`'s query in the account's vectors, and how many it has, as
    /// [`NearestAsk`] says: none found where they're another model's or of another length.
    fn nearest(&self, account: &str, ask: &NearestAsk<'_>) -> Result<Nearby, VectorsError>;
    /// A pass over the account ended, however it ended: what was held for it let go.
    fn settle(&self, account: &str) -> Result<(), VectorsError>;
    /// The account removed: its vectors go, where the account's own removal doesn't take them.
    fn account_removed(&self, account: &str);
    /// Whether these are the files beside the word index themselves: vectors kept elsewhere
    /// take what the files hold first, rather than send the mail to the model again
    /// (`import.rs`).
    fn kept_in_files(&self) -> bool {
        false
    }
}

/// Vectors kept in files beside the word index (`<account>/meaning/v1/`, [`Meanings`]): the
/// pool's own, and the only kind the CLI, the phones and the browser have.
pub struct FileMeanings {
    store: Store,
    /// Each account's, read once by a pass and held till it settles: read again for every turn,
    /// a large mailbox's would be read from disk each time.
    held: Mutex<HashMap<String, Arc<Mutex<Meanings>>>>,
    /// Each account's, read for searches where no pass held them, and when: let go as a pass
    /// changes them, read again past [`SEARCHED_FOR`].
    searched: Mutex<HashMap<String, (Instant, Arc<Meanings>)>>,
    /// Bumped as a pass changes any: vectors read for searching before then aren't kept.
    changes: AtomicU64,
}

impl FileMeanings {
    pub fn new(store: Store) -> FileMeanings {
        FileMeanings { store, held: Mutex::default(), searched: Mutex::default(), changes: AtomicU64::new(0) }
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

    /// `account`'s vectors as read for searching: read again when they're older than
    /// [`SEARCHED_FOR`], or a pass changed them since.
    fn searched(&self, account: &str) -> Result<Arc<Meanings>, VectorsError> {
        if let Some((read, m)) = lock(&self.searched).get(account)
            && read.elapsed() < SEARCHED_FOR
        {
            return Ok(m.clone());
        }
        let before = self.changes.load(Ordering::Acquire);
        let opened = Arc::new(Meanings::open(&self.store, account).map_err(store_error)?);
        let mut searched = lock(&self.searched);
        // Those not searched a while let go: an account searched once isn't held for good.
        searched.retain(|_, (read, _)| read.elapsed() < SEARCHED_FOR);
        // A pass changed them as they were read: used this once, read again next time.
        if self.changes.load(Ordering::Acquire) == before {
            searched.insert(account.to_string(), (Instant::now(), opened.clone()));
        }
        Ok(opened)
    }

    /// `account`'s vectors changed: those read for searching are read again.
    fn changed(&self, account: &str) {
        let mut searched = lock(&self.searched);
        self.changes.fetch_add(1, Ordering::AcqRel);
        searched.remove(account);
    }
}

/// What `m` holds of `ask`.
fn nearby(m: &Meanings, ask: &NearestAsk<'_>) -> Nearby {
    if m.model() != ask.model {
        return Nearby::default();
    }
    Nearby { count: u64::try_from(m.len()).unwrap_or(u64::MAX), hits: m.nearest_among(ask.query, ask.most, ask.least, ask.among) }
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
        self.changed(account);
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
        let result = m.keep_only(&self.store, account, &live);
        self.changed(account);
        result.map(drop).map_err(store_error)
    }

    /// Those a pass holds where one does (the latest), else those read for searching.
    fn nearest(&self, account: &str, ask: &NearestAsk<'_>) -> Result<Nearby, VectorsError> {
        let held = lock(&self.held).get(account).cloned();
        if let Some(held) = held {
            return Ok(nearby(&lock(&held), ask));
        }
        let searched = self.searched(account)?;
        Ok(nearby(&searched, ask))
    }

    fn settle(&self, account: &str) -> Result<(), VectorsError> {
        lock(&self.held).remove(account);
        Ok(())
    }

    /// Nothing more to do: the vectors are in the account's folder, which its removal deals with
    /// (`Store::remove_account`: a data file kept keeps them, for whoever takes it on).
    fn account_removed(&self, account: &str) {
        lock(&self.held).remove(account);
        self.changed(account);
    }

    fn kept_in_files(&self) -> bool {
        true
    }
}
