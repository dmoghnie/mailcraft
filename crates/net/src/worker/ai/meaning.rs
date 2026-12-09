//! Search by meaning's pass over an account, on a thread of its own: its messages listed, folder
//! by folder (Junk and Deleted Items left out), each without a vector embedded by the model a
//! few at a time, newest first, and kept ([`mailcraft_store::search::Meanings`]); those of mail
//! gone let go. A message's text is what the word index kept of it (its preview, where none is
//! kept), after its subject, sender and files' names. Stopped between turns, or as a turn waits.

use std::collections::HashSet;

use mailcraft_model::search::meaning::prefixes;
use mailcraft_model::{AiDone, AiEndpoint, Event, FolderRole, MessageKey};
use mailcraft_store::Store;
use mailcraft_store::search::{Meanings, Reader, meaning_identity};

use super::super::routing::spawn;
use super::super::{Pool, lock};

/// Messages embedded a turn: few enough that a turn stopped loses little.
const TURN: usize = 32;
/// What of a message's text is embedded, in characters: its start says what it's about, and
/// models read a few hundred words at most.
const TEXT_CHARS: usize = 2_000;
/// What of its subject, sender and files' names, in characters.
const HEAD_CHARS: usize = 500;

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

impl Pool {
    pub(super) fn meaning(&self, id: u64, account: String, endpoint: AiEndpoint, key: Option<String>, model: String) {
        let stop = crate::ai::Stop::default();
        lock(&self.stops).insert(id, stop.clone());
        let (sink, creds, stops, store) = (self.sink.clone(), self.creds.clone(), self.stops.clone(), self.store.clone());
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
                k => pass(&store, &account, &endpoint, k.flatten().as_deref(), &model, &stop, &mut said),
            };
            lock(&stops).remove(&id);
            let done = AiDone::Meaning { id, account, embedded, total, sent: 0, finished: true, error: result.err() };
            sink.emit(Event::Ai { done });
        });
        if let Err(e) = spawned {
            lock(&self.stops).remove(&id);
            let done = AiDone::Meaning { id, account: at_end, embedded: 0, total: 0, sent: 0, finished: true, error: Some(e.to_string()) };
            self.sink.emit(Event::Ai { done });
        }
    }
}

/// One pass: what has no vector embedded and kept, until it's all done or it's stopped.
fn pass(
    store: &Store,
    account: &str,
    endpoint: &AiEndpoint,
    key: Option<&str>,
    model: &str,
    stop: &crate::ai::Stop,
    said: &mut Said<'_>,
) -> Result<(), String> {
    let mut meanings = Meanings::open(store, account).map_err(|e| e.to_string())?;
    // Another model's vectors can't be compared with this one's: all are made again.
    let anew = meanings.model() != model;
    let Listed { live, mut todo, whole } = listed(store, account, &meanings, anew, stop)?;
    if stop.stopped() {
        return Ok(());
    }
    // Only a whole listing tells what mail is gone: a folder whose list couldn't be read looks
    // empty, and its vectors, of mail still there, would be let go and made again next pass.
    if !anew && whole {
        meanings.keep_only(store, account, &live).map_err(|e| e.to_string())?;
    }
    todo.sort_by_key(|t| std::cmp::Reverse(t.date));
    let total = count(live.len());
    let mut embedded = total.saturating_sub(count(todo.len()));
    said(embedded, total, 0);
    let mut reader = Reader::open(store, account).ok().flatten();
    let (_, before) = prefixes(&endpoint.model);
    for turn in todo.chunks(TURN) {
        if stop.stopped() {
            break;
        }
        let texts: Vec<String> = turn.iter().map(|t| text_of(store, &mut reader, t, before)).collect();
        let sent = texts.iter().map(String::len).fold(0usize, usize::saturating_add);
        let vectors = crate::ai::embed_stoppable(endpoint, key, &texts, stop).map_err(|e| e.to_string())?;
        let ids = turn.iter().map(|t| t.id);
        meanings.add(store, account, model, ids.zip(vectors).collect()).map_err(|e| e.to_string())?;
        embedded = embedded.saturating_add(count(turn.len()));
        said(embedded, total, count(sent));
    }
    Ok(())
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
/// to embed: all of them `anew`, or those without a vector.
fn listed(store: &Store, account: &str, meanings: &Meanings, anew: bool, stop: &crate::ai::Stop) -> Result<Listed, String> {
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
            if live.insert(id) && (anew || !meanings.has(id)) {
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
