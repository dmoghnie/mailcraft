//! Search by meaning's vectors, an account's: one a message, as the person's embedding model made
//! it from the message's text, kept as [`mailcraft_model::search::meaning::quantized`] keeps it,
//! beside the word index (`<account>/meaning/v1/`). They're in pages of at most [`PAGE_VECTORS`],
//! with a meta naming the model and counting the pages, written after them: a page written
//! without its meta is no matter, the meta naming only those before it. A message is known by
//! its [`identity`] (its Message-ID and size), so one moved keeps its vector. Vectors of another
//! model can't be compared with this one's: [`Meanings::add`] with another model starts anew, as
//! does a damaged file, set aside (never fatal).

use std::collections::{BinaryHeap, HashSet};
use std::hash::Hasher;

use mailcraft_model::hash::Fnv;
use mailcraft_model::search::meaning::{MEANING_DIMS_MOST, likeness};

use super::*;

/// The most vectors a page holds: a 768-part model's page is under 400 KiB.
pub const PAGE_VECTORS: usize = 512;
/// What a meta starts with, and a page.
const META_MAGIC: &[u8; 8] = b"MCMEANM1";
const PAGE_MAGIC: &[u8; 8] = b"MCMEANP1";
/// The longest model name kept (its server's address and its name).
const MODEL_MOST: usize = 4096;
/// The most pages: far more than any mailbox's messages.
const PAGES_MOST: usize = 1 << 16;

/// A message as search by meaning knows it: by its Message-ID and size, which a move keeps, or,
/// without a Message-ID, by where it is.
pub fn identity(key: &MessageKey, message_id: &str, size: u32) -> u64 {
    let mut h = Fnv::default();
    if message_id.trim().is_empty() {
        h.write(b"at\0");
        h.write(key.folder.as_bytes());
        h.write(&key.validity.to_le_bytes());
        h.write(&key.uid.to_le_bytes());
    } else {
        h.write(b"id\0");
        h.write(message_id.trim().as_bytes());
        h.write(&size.to_le_bytes());
    }
    h.finish()
}

/// An account's vectors, all held: what's searched, and what tells which messages have one.
#[derive(Clone, Debug, Default)]
pub struct Meanings {
    /// The model that made them (its server and name): none yet, an empty string.
    model: String,
    /// How many parts each vector has: 0 till one is added.
    dims: usize,
    pages: Vec<Page>,
    known: HashSet<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Page {
    ids: Vec<u64>,
    /// Each vector's parts in turn, `dims` a vector.
    parts: Vec<i8>,
}

/// Where an account's vectors are.
fn meaning_dir(store: &Store, account: &str) -> PathBuf {
    store.account_dir(account).join("meaning").join("v1")
}

fn page_path(dir: &Path, page: usize) -> PathBuf {
    dir.join(format!("p{page}.bin"))
}

impl Meanings {
    /// `account`'s vectors as kept; none kept, none. A damaged file is set aside (all of them
    /// go) and they start anew: they can be made again.
    pub fn open(store: &Store, account: &str) -> Result<Meanings> {
        let dir = meaning_dir(store, account);
        match Meanings::read(store, &dir) {
            Ok(m) => Ok(m),
            Err(e) if is_damaged(&e) => {
                log::warn!("search by meaning's vectors were damaged, and are made again: {e}");
                Meanings::forget(store, account)?;
                Ok(Meanings::default())
            }
            Err(e) => Err(e),
        }
    }

    fn read(store: &Store, dir: &Path) -> Result<Meanings> {
        let meta_path = dir.join("meta.bin");
        let Some(meta) = read_file(store, &meta_path)? else { return Ok(Meanings::default()) };
        let bad = |what: &str| damaged(&meta_path, what);
        let rest = meta.strip_prefix(META_MAGIC.as_slice()).ok_or_else(|| bad("not a meta"))?;
        let (model_len, rest) = take_u32(rest).ok_or_else(|| bad("cut short"))?;
        let model_len = usize::try_from(model_len).unwrap_or(usize::MAX);
        let model = rest.get(..model_len).filter(|_| model_len <= MODEL_MOST).ok_or_else(|| bad("its model's name"))?;
        let model = String::from_utf8(model.to_vec()).map_err(|_| bad("its model's name"))?;
        let rest = rest.get(model_len..).unwrap_or_default();
        let (dims, rest) = take_u32(rest).ok_or_else(|| bad("cut short"))?;
        let (pages, _) = take_u32(rest).ok_or_else(|| bad("cut short"))?;
        let dims = usize::try_from(dims).unwrap_or(usize::MAX);
        let pages = usize::try_from(pages).unwrap_or(usize::MAX);
        if dims > MEANING_DIMS_MOST || pages > PAGES_MOST || (dims == 0 && pages > 0) {
            return Err(bad("its sizes"));
        }
        let mut m = Meanings { model, dims, ..Meanings::default() };
        for n in 0..pages {
            let path = page_path(dir, n);
            let page = decode_page(&need_file(store, &path)?, dims).ok_or_else(|| damaged(&path, "not a page of vectors"))?;
            m.known.extend(page.ids.iter().copied());
            m.pages.push(page);
        }
        Ok(m)
    }

    /// The model they were made with: empty when there are none.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// How many messages have a vector.
    pub fn len(&self) -> usize {
        self.pages.iter().map(|p| p.ids.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.iter().all(|p| p.ids.is_empty())
    }

    /// Whether the message `identity` has a vector.
    pub fn has(&self, identity: u64) -> bool {
        self.known.contains(&identity)
    }

    /// Vectors `model` made, kept: its first after another's, those go (they can't be compared
    /// with these). A vector of another length than the rest, or of one already kept, is passed
    /// over. The pages changed are written, then the meta.
    pub fn add(&mut self, store: &Store, account: &str, model: &str, vectors: Vec<(u64, Vec<i8>)>) -> Result<()> {
        if model != self.model || self.dims == 0 {
            if !self.model.is_empty() && model != self.model {
                Meanings::forget(store, account)?;
            }
            let dims = vectors.first().map_or(0, |(_, v)| v.len());
            *self = Meanings { model: model.chars().take(MODEL_MOST).collect(), dims, ..Meanings::default() };
        }
        let first_changed = self.pages.len().saturating_sub(1);
        let mut added = 0usize;
        for (id, v) in vectors {
            if v.len() != self.dims || v.is_empty() || !self.known.insert(id) {
                continue;
            }
            if self.pages.last().is_none_or(|p| p.ids.len() >= PAGE_VECTORS) {
                self.pages.push(Page::default());
            }
            if let Some(page) = self.pages.last_mut() {
                page.ids.push(id);
                page.parts.extend_from_slice(&v);
                added += 1;
            }
        }
        if added == 0 {
            return Ok(());
        }
        self.write(store, account, first_changed)
    }

    /// Keep only the vectors of messages `live` holds, when more than a quarter are of none (mail
    /// deleted): every page written anew. Returns how many went.
    pub fn keep_only(&mut self, store: &Store, account: &str, live: &HashSet<u64>) -> Result<usize> {
        let dead = self.pages.iter().flat_map(|p| &p.ids).filter(|id| !live.contains(id)).count();
        if dead == 0 || dead.saturating_mul(4) <= self.len() {
            return Ok(0);
        }
        let (model, dims) = (std::mem::take(&mut self.model), self.dims);
        let kept: Vec<(u64, Vec<i8>)> = self.vectors().filter(|(id, _)| live.contains(id)).map(|(id, v)| (id, v.to_vec())).collect();
        Meanings::forget(store, account)?;
        *self = Meanings { model: model.clone(), dims, ..Meanings::default() };
        if !kept.is_empty() {
            self.add(store, account, &model, kept)?;
        }
        Ok(dead)
    }

    /// Every vector kept, with its message's identity.
    pub fn vectors(&self) -> impl Iterator<Item = (u64, &[i8])> + '_ {
        let dims = self.dims.max(1);
        self.pages.iter().flat_map(move |p| p.ids.iter().copied().zip(p.parts.chunks_exact(dims)))
    }

    /// The `most` messages whose vectors are likest `query`, likest first, each at least `least`
    /// alike ([`likeness`]); none for a query of another length (another model's).
    pub fn nearest(&self, query: &[i8], most: usize, least: i32) -> Vec<(u64, i32)> {
        self.nearest_among(query, most, least, None)
    }

    /// [`Meanings::nearest`] among the messages `among` holds alone (none: all of them), so a
    /// search limited to some finds the likest of those, not those of the likest it holds.
    pub fn nearest_among(&self, query: &[i8], most: usize, least: i32, among: Option<&HashSet<u64>>) -> Vec<(u64, i32)> {
        if query.len() != self.dims || most == 0 {
            return Vec::new();
        }
        // The `most` best so far, the worst on top.
        let mut best: BinaryHeap<std::cmp::Reverse<(i32, u64)>> = BinaryHeap::with_capacity(most.saturating_add(1));
        for (id, v) in self.vectors().filter(|(id, _)| among.is_none_or(|a| a.contains(id))) {
            let Some(l) = likeness(query, v).filter(|l| *l >= least) else { continue };
            if best.len() < most {
                best.push(std::cmp::Reverse((l, id)));
            } else if best.peek().is_some_and(|w| w.0.0 < l) {
                best.pop();
                best.push(std::cmp::Reverse((l, id)));
            }
        }
        let mut found: Vec<(u64, i32)> = best.into_iter().map(|std::cmp::Reverse((l, id))| (id, l)).collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        found
    }

    /// An account's vectors gone (a model changed, a damaged file, the person's ask).
    pub fn forget(store: &Store, account: &str) -> Result<()> {
        let dir = meaning_dir(store, account);
        match store.files.remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_err(&dir)(e)),
        }
    }

    /// Pages from `first` on written, then the meta, in one change where the files are in a
    /// data file.
    fn write(&self, store: &Store, account: &str, first: usize) -> Result<()> {
        let dir = meaning_dir(store, account);
        let mut files: Vec<(PathBuf, Vec<u8>)> =
            self.pages.iter().enumerate().skip(first).map(|(n, p)| (page_path(&dir, n), encode_page(p))).collect();
        let mut meta = META_MAGIC.to_vec();
        put_u32(&mut meta, self.model.len());
        meta.extend_from_slice(self.model.as_bytes());
        put_u32(&mut meta, self.dims);
        put_u32(&mut meta, self.pages.len());
        files.push((dir.join("meta.bin"), meta));
        write_in_order(store, files)
    }
}

/// The pages, then the meta: in one transaction where the files have them. The browser's write
/// one at a time, the meta last, so one cut short leaves the meta naming the pages it had.
fn write_in_order(store: &Store, files: Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        store.files.write_many(files)
    }
    #[cfg(target_arch = "wasm32")]
    {
        files.iter().try_for_each(|(path, bytes)| store.files.write(path, bytes))
    }
}

fn put_u32(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
}

fn take_u32(b: &[u8]) -> Option<(u32, &[u8])> {
    let (n, rest) = b.split_first_chunk::<4>()?;
    Some((u32::from_le_bytes(*n), rest))
}

fn encode_page(p: &Page) -> Vec<u8> {
    let mut out = PAGE_MAGIC.to_vec();
    put_u32(&mut out, p.ids.len());
    for id in &p.ids {
        out.extend_from_slice(&id.to_le_bytes());
    }
    out.extend(p.parts.iter().map(|x| x.to_le_bytes()[0]));
    out
}

/// A page read: its count, then its identities, then its vectors' parts, `dims` each; none
/// when it says otherwise than its length.
fn decode_page(b: &[u8], dims: usize) -> Option<Page> {
    let rest = b.strip_prefix(PAGE_MAGIC.as_slice())?;
    let (count, rest) = take_u32(rest)?;
    let count = usize::try_from(count).ok().filter(|c| *c <= PAGE_VECTORS)?;
    let ids_len = count.checked_mul(8)?;
    let (ids, parts) = (rest.get(..ids_len)?, rest.get(ids_len..)?);
    if parts.len() != count.checked_mul(dims)? {
        return None;
    }
    let ids = ids.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
    Some(Page { ids, parts: parts.iter().map(|x| i8::from_le_bytes([*x])).collect() })
}

/// An account's vectors as one input (the fuzz target's, `fuzz/fuzz_targets/store/search_meaning.rs`):
/// split where each file's eight letters start (the meta's first, then each page's, in turn),
/// put in a memory store as account `a1`'s.
#[doc(hidden)]
pub fn hostile_meanings(input: &[u8]) -> Store {
    let starts: Vec<usize> =
        (0..input.len()).filter(|&i| input.get(i..i + 8).is_some_and(|m| m == META_MAGIC.as_slice() || m == PAGE_MAGIC.as_slice())).collect();
    let store = Store::memory();
    let dir = meaning_dir(&store, "a1");
    for (n, &start) in starts.iter().enumerate() {
        let Some(piece) = input.get(start..starts.get(n + 1).copied().unwrap_or(input.len())) else { continue };
        let path = match n.checked_sub(1) {
            None => dir.join("meta.bin"),
            Some(page) => page_path(&dir, page),
        };
        let _ = store.files.write(&path, piece);
    }
    store
}

/// Read and change a [`hostile_meanings`] every way the app does: open, look for the likest,
/// let the dead go, add, and open again.
#[doc(hidden)]
pub fn exercise_meanings(store: &Store) {
    let Ok(mut m) = Meanings::open(store, "a1") else { return };
    let query = vec![1_i8; m.dims];
    let found = m.nearest(&query, 10, i32::MIN);
    assert!(found.len() <= 10 && found.windows(2).all(|w| w.first().map(|f| f.1) >= w.get(1).map(|f| f.1)));
    let live: HashSet<u64> = m.vectors().map(|(id, _)| id).take(3).collect();
    let _ = m.keep_only(store, "a1", &live);
    let model = m.model().to_string();
    let _ = m.add(store, "a1", &model, vec![(7, query)]);
    let _ = Meanings::open(store, "a1");
}
