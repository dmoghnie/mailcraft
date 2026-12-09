//! Search by meaning's pass over an account, on a thread of its own: its messages listed, folder
//! by folder (Junk and Deleted Items left out), each without a vector embedded by the model a
//! few at a time, newest first, and kept where the pool keeps them ([`MeaningVectors`]); those
//! of mail gone let go. A message's text is what the word index kept of it (its preview, where
//! none is kept), after its subject, sender and files' names. Stopped between turns, or as a
//! turn waits. Where the vectors are kept elsewhere than in files, a message's vector the files
//! still hold is taken from them rather than made again (`import.rs`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mailcraft_model::search::meaning::prefixes;
use mailcraft_model::{AiDone, AiEndpoint, Event, FolderRole, MessageKey};
use mailcraft_store::Store;
use mailcraft_store::search::{Reader, meaning_identity};

use super::super::routing::spawn;
use super::super::{Pool, lock};

mod import;
pub(in crate::worker) use import::FilesTaken;
use import::Taking;
mod nearest;
pub(in crate::worker) use nearest::Search;
mod vectors;
pub use vectors::{FileMeanings, MeaningVectors, Nearby, NearestAsk, VectorsError, VectorsState};
#[cfg(test)]
mod tests;

/// Messages embedded a turn: few enough that a turn stopped loses little.
const TURN: usize = 32;
/// What of a message's text is embedded, in characters: its start says what it's about, and
/// models read a few hundred words at most.
const TEXT_CHARS: usize = 2_000;
/// What of its subject, sender and files' names, in characters.
const HEAD_CHARS: usize = 500;
/// The identities of messages with a vector asked for at once: a page's answer stays small
/// wherever they're kept.
const KNOWN_PAGE: usize = 20_000;
/// The most identities a pass holds: far more than any mailbox's messages (the files hold no
/// more), so a backend that lists without end is stopped.
const KNOWN_MOST: usize = 1 << 25;

/// A message to embed.
struct Todo {
    id: u64,
    key: MessageKey,
    date: i64,
    head: String,
    preview: String,
}

/// How far a pass got: messages with a vector, of how many, and the bytes sent since last said.
type Said<'a> = dyn FnMut(u64, u64, u64) + 'a;

/// The passes going now, by id: the account each is over, what stops it, and whether the
/// account was removed meanwhile.
#[derive(Default)]
pub(in crate::worker) struct Passes(Mutex<HashMap<u64, Passing>>);

struct Passing {
    account: String,
    stop: crate::ai::Stop,
    removed: bool,
}

impl Passes {
    fn begin(&self, id: u64, account: &str, stop: &crate::ai::Stop) {
        lock(&self.0).insert(id, Passing { account: account.to_string(), stop: stop.clone(), removed: false });
    }

    /// `account` removed: its passes stopped, and marked to let its vectors go as the last
    /// ends. Whether one was going.
    fn removed(&self, account: &str) -> bool {
        let mut passes = lock(&self.0);
        let mut going = false;
        for p in passes.values_mut().filter(|p| p.account == account) {
            p.stop.stop();
            p.removed = true;
            going = true;
        }
        going
    }

    /// Pass `id` ended: whether its account's vectors go now (it was removed, and no other pass
    /// over it goes on, which lets them go as it ends).
    fn ended(&self, id: u64) -> bool {
        let mut passes = lock(&self.0);
        let Some(ended) = passes.remove(&id) else { return false };
        ended.removed && !passes.values().any(|p| p.account == ended.account)
    }
}

impl Pool {
    /// Where search by meaning's vectors are kept from now on, instead of the files beside the
    /// word index ([`FileMeanings`]): for passes started after.
    pub fn set_meanings(&mut self, meanings: Arc<dyn MeaningVectors>) {
        self.meanings = meanings;
        // The files are taken from anew into these.
        self.meaning_files = Arc::default();
    }

    /// `account` removed: its vectors go, on a thread of their own (where they're kept may take
    /// a while to answer, and this is the window's).
    /// Guard: a pass going over it is stopped, and lets them go itself as it ends. Otherwise
    /// what the pass is adding (a turn's vectors, a batch taken from the files) would follow
    /// the forgetting to where they're kept, and bring them back for the rest of the run.
    pub(in crate::worker) fn forget_meanings(&self, account: &str) {
        if self.meaning_passes.removed(account) {
            return;
        }
        let (meanings, gone) = (self.meanings.clone(), account.to_string());
        if let Err(e) = spawn("mail-meaning", move || meanings.account_removed(&gone)) {
            log::warn!("search by meaning: a removed account's vectors couldn't be let go: {e}");
        }
    }

    pub(super) fn meaning(&self, id: u64, account: String, endpoint: AiEndpoint, key: Option<String>, model: String) {
        let stop = crate::ai::Stop::default();
        lock(&self.stops).insert(id, stop.clone());
        self.meaning_passes.begin(id, &account, &stop);
        let (sink, creds, stops, store) = (self.sink.clone(), self.creds.clone(), self.stops.clone(), self.store.clone());
        let (meanings, files, passes) = (self.meanings.clone(), self.meaning_files.clone(), self.meaning_passes.clone());
        let at_end = account.clone();
        let spawned = spawn("mail-meaning", move || {
            let (mut embedded, mut total) = (0, 0);
            let mut said = |e: u64, t: u64, sent: u64| {
                (embedded, total) = (e, t);
                let done = AiDone::Meaning { id, account: account.clone(), embedded: e, total: t, sent, finished: false, error: None };
                sink.emit(Event::Ai { done });
            };
            let kept = key.as_deref().map(|name| creds.get_key(name));
            let result = match kept {
                Some(None) => Err("no key is kept for this model".to_string()),
                k => {
                    let key = k.flatten();
                    let ask = Ask { endpoint: &endpoint, key: key.as_deref(), model: &model };
                    let taking = Taking { store: &store, vectors: meanings.as_ref(), files: &files, account: &account, model: &model };
                    pass(&taking, &ask, &stop, &mut said)
                }
            };
            lock(&stops).remove(&id);
            // Removed meanwhile: its vectors go now, after the pass's last addition.
            if passes.ended(id) {
                meanings.account_removed(&account);
            }
            let done = AiDone::Meaning { id, account, embedded, total, sent: 0, finished: true, error: result.err() };
            sink.emit(Event::Ai { done });
        });
        if let Err(e) = spawned {
            lock(&self.stops).remove(&id);
            self.meaning_passes.ended(id);
            let done = AiDone::Meaning { id, account: at_end, embedded: 0, total: 0, sent: 0, finished: true, error: Some(e.to_string()) };
            self.sink.emit(Event::Ai { done });
        }
    }
}

/// The model a pass asks, and what its vectors are kept as made by.
struct Ask<'a> {
    endpoint: &'a AiEndpoint,
    key: Option<&'a str>,
    /// Its server and name, as the vectors are kept made by it.
    model: &'a str,
}

/// One pass over `taking`'s account, settled however it ends ([`MeaningVectors::settle`]).
fn pass(taking: &Taking<'_>, ask: &Ask<'_>, stop: &crate::ai::Stop, said: &mut Said<'_>) -> Result<(), String> {
    let result = embed_missing(taking, ask, stop, said);
    let settled = taking.vectors.settle(taking.account).map_err(|e| e.to_string());
    result.and(settled)
}

/// What has no vector taken from the files or embedded, and kept, until it's all done or it's
/// stopped.
fn embed_missing(taking: &Taking<'_>, ask: &Ask<'_>, stop: &crate::ai::Stop, said: &mut Said<'_>) -> Result<(), String> {
    let (store, vectors, account) = (taking.store, taking.vectors, taking.account);
    let state = vectors.state(account).map_err(|e| e.to_string())?;
    // Another model's vectors can't be compared with this one's: all are made again.
    let anew = state.model != ask.model;
    let known = if anew { HashSet::new() } else { all_known(vectors, account, stop)? };
    let Listed { live, todo, whole } = listed(store, account, &known, anew, stop)?;
    if stop.stopped() {
        return Ok(());
    }
    // Only a whole listing tells what mail is gone: a folder whose list couldn't be read looks
    // empty, and its vectors, of mail still there, would be let go and made again next pass.
    if !anew && whole {
        let dead: Vec<u64> = known.iter().filter(|id| !live.contains(id)).copied().collect();
        vectors.drop_ids(account, &dead).map_err(|e| e.to_string())?;
    }
    let total = count(live.len());
    let mut embedded = total.saturating_sub(count(todo.len()));
    said(embedded, total, 0);
    let mut todo = taking.take_from_files(&state, todo, whole, stop, &mut |took| {
        embedded = embedded.saturating_add(count(took));
        said(embedded, total, 0);
    })?;
    todo.sort_by_key(|t| std::cmp::Reverse(t.date));
    let mut reader = Reader::open(store, account).ok().flatten();
    let (_, before) = prefixes(&ask.endpoint.model);
    for turn in todo.chunks(TURN) {
        if stop.stopped() {
            break;
        }
        let texts: Vec<String> = turn.iter().map(|t| text_of(store, &mut reader, t, before)).collect();
        let sent = texts.iter().map(String::len).fold(0usize, usize::saturating_add);
        let made = crate::ai::embed_stoppable(ask.endpoint, ask.key, &texts, stop).map_err(|e| e.to_string())?;
        let ids = turn.iter().map(|t| t.id);
        vectors.add(account, ask.model, ids.zip(made).collect()).map_err(|e| e.to_string())?;
        embedded = embedded.saturating_add(count(turn.len()));
        said(embedded, total, count(sent));
    }
    Ok(())
}

/// The identities of the account's messages with a vector, a page at a time; as far as they
/// were listed when it's stopped.
fn all_known(vectors: &dyn MeaningVectors, account: &str, stop: &crate::ai::Stop) -> Result<HashSet<u64>, String> {
    let (mut known, mut after) = (HashSet::new(), None);
    while !stop.stopped() {
        let page = vectors.known(account, after, KNOWN_PAGE).map_err(|e| e.to_string())?;
        let Some(&last) = page.last() else { break };
        // Each page goes on from the last, smallest first, as asked: otherwise asking for the
        // next could go round without end.
        let in_order = page.is_sorted_by(|a, b| a < b) && after.is_none_or(|a| page.first().is_some_and(|f| *f > a));
        if page.len() > KNOWN_PAGE || !in_order {
            return Err("the vectors kept were listed out of order".into());
        }
        known.extend(page);
        if known.len() > KNOWN_MOST {
            return Err("more vectors were listed than any mailbox has".into());
        }
        after = Some(last);
    }
    Ok(known)
}

/// The account's messages, as [`listed`] found them.
struct Listed {
    /// Every message read, by identity.
    live: HashSet<u64>,
    /// Those to embed.
    todo: Vec<Todo>,
    /// Whether every folder's list was read.
    whole: bool,
}

/// Every message of the account's folders (but Junk and Deleted Items), by identity, and those
/// to embed: all of them `anew`, or those not `known` to have a vector.
fn listed(store: &Store, account: &str, known: &HashSet<u64>, anew: bool, stop: &crate::ai::Stop) -> Result<Listed, String> {
    let folders = store.load_folders(account).map_err(|e| e.to_string())?;
    let (mut live, mut todo, mut whole) = (HashSet::new(), Vec::new(), true);
    for f in folders.iter().filter(|f| f.selectable && !matches!(f.role, FolderRole::Junk | FolderRole::Trash)) {
        if stop.stopped() {
            whole = false;
            break;
        }
        let state = match store.load_folder(account, &f.path) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("search by meaning: a folder's list couldn't be read: {e}");
                whole = false;
                continue;
            }
        };
        for m in &state.messages {
            let id = meaning_identity(&m.key, &m.message_id, m.size);
            if live.insert(id) && (anew || !known.contains(&id)) {
                let files = if m.has_attachments { "\nWith files" } else { "" };
                let head: String = format!("Subject: {}\nFrom: {}{files}", m.subject, m.from).chars().take(HEAD_CHARS).collect();
                todo.push(Todo { id, key: m.key.clone(), date: m.date, head, preview: m.preview.clone() });
            }
        }
    }
    Ok(Listed { live, todo, whole })
}

/// What's embedded of a message: its subject, sender and files' names, then the start of the
/// text the word index kept of it (its preview, where none is kept); `before` it, what the model
/// was taught to read before a message ([`prefixes`]).
fn text_of(store: &Store, reader: &mut Option<Reader>, t: &Todo, before: &str) -> String {
    let mut kept = None;
    if let Some(r) = reader.as_mut()
        && let Some(doc) = r.doc(&t.key)
    {
        kept = match r.text(store, doc) {
            Ok(b) => b,
            // The index moved on (a pass wrote it anew): read again.
            Err(_) => r.refresh(store).ok().and_then(|_| r.doc(&t.key)).and_then(|d| r.text(store, d).ok().flatten()),
        };
    }
    let (text, names) = kept.map_or_else(|| (t.preview.clone(), Vec::new()), |b| (b.text, b.names));
    let names = if names.is_empty() { String::new() } else { format!("\nFiles: {}", names.join(", ")) };
    let names: String = names.chars().take(HEAD_CHARS).collect();
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TEXT_CHARS).collect();
    format!("{before}{}{names}\n\n{text}", t.head)
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}
