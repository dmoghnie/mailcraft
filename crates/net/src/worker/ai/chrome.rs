//! MailCraft's side of its Chrome extension (`packaging/chrome-tab/`). MailCraft listens on a
//! socket in its own data folder (`door.rs`); when the person chooses Connect in the extension,
//! the native host Chrome starts connects to it. Only the same user's MailCraft host is taken
//! (`peer.rs`), and the engine is told Chrome asks ([`AiDone::ChromeAsked`]): the person allows
//! it in a chat, or denies it, within [`ASK_FOR`]. Allowed, the connection is that chat's until
//! either side ends it. Nothing about it is kept on disk or handed to scripts.
use super::{AiDone, Arc, Duration, Event, HashMap, Instant, Mutex, Sink, lock, spawn};
use mailcraft_model::job::{BrowserNetworkPolicy, BrowserResult, CHROME_NO_ANSWER, ChromeFormPolicy, ChromeOp};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

mod conn;
mod door;
mod peer;
#[cfg(test)]
mod tests;
mod wire;

use conn::Conn;
pub use door::host_paths as chrome_host_paths;

const CLOSED: &str = "Chrome is disconnected.";
/// How long Chrome's request waits for the person's answer.
const ASK_FOR: Duration = Duration::from_secs(120);
/// The most connections allowed at once (each another Chrome profile, in another chat).
const LINKS_MOST: usize = 8;
/// The most connections open at once, allowed, asking or saying hello.
const CONNECTIONS_MOST: usize = 12;
/// The longest an action waits for Chrome: a file downloaded or uploaded can take a while.
const ACTION_MOST: Duration = Duration::from_secs(150);
/// The most a page's answer (a map, what was read, an action's effects) takes, as JSON: what
/// one of Chrome's messages to the host can carry.
const PAGE_ANSWER_MOST: usize = 1 << 20;

/// The request waiting for the person, and the connections allowed, by binding.
pub(super) struct State {
    asking: Option<(u64, Arc<Conn>, Instant)>,
    links: HashMap<u64, Arc<Conn>>,
    requests: u64,
    open: usize,
    ask_for: Duration,
}

impl Default for State {
    fn default() -> Self {
        State { asking: None, links: HashMap::new(), requests: 0, open: 0, ask_for: ASK_FOR }
    }
}

#[derive(Default)]
pub(in crate::worker) struct ChromeTabs {
    state: Arc<Mutex<State>>,
    /// The socket listened on; dropped, it's closed and its file goes.
    door: Option<door::Door>,
}

impl ChromeTabs {
    /// Listen for MailCraft's Chrome host on the socket in data folder `data`, taking only a
    /// peer of this user running one of `hosts`.
    pub(in crate::worker) fn listen(&mut self, sink: &Sink, data: &Path, hosts: Vec<PathBuf>) -> std::io::Result<()> {
        if self.door.is_some() {
            return Ok(());
        }
        self.door = Some(door::Door::open(data, hosts, Arc::downgrade(&self.state), sink.clone())?);
        Ok(())
    }

    /// The person allowed request `request` in the chat Chrome names `chat`: it's `binding`.
    pub(super) fn accept(&self, sink: &Sink, request: u64, binding: u64, chat: String) {
        let mut state = lock(&self.state);
        let asked = state.asking.as_ref().is_some_and(|(r, _, _)| *r == request);
        let taken = (asked && state.links.len() < LINKS_MOST && !state.links.contains_key(&binding)).then(|| state.asking.take()).flatten();
        let Some((_, conn, _)) = taken else {
            drop(state);
            return sink.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: false } });
        };
        state.links.insert(binding, conn.clone());
        drop(state);
        let connected = conn.send(&json!({"type":"attached","chat":chat})).is_ok();
        if !connected {
            lock(&self.state).links.remove(&binding);
            conn.end("closed");
        }
        sink.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected } });
    }

    /// The person denied request `request`.
    pub(super) fn refuse(&self, request: u64) {
        let mut state = lock(&self.state);
        if state.asking.as_ref().is_some_and(|(r, _, _)| *r == request)
            && let Some((_, conn, _)) = state.asking.take()
        {
            conn.leaving("denied");
            drop(state);
            conn.end("denied");
        }
    }

    pub(super) fn disconnect(&self, binding: u64) {
        let mut state = lock(&self.state);
        let conn = state.links.remove(&binding);
        if let Some(conn) = &conn {
            conn.leaving("disconnected");
        }
        drop(state);
        if let Some(conn) = conn {
            conn.end("disconnected");
        }
    }

    /// Connection `binding` moved to another chat: Chrome's extension names `chat` from now on.
    pub(super) fn label(&self, binding: u64, chat: String) {
        let conn = lock(&self.state).links.get(&binding).cloned();
        if let Some(conn) = conn
            && conn.send(&json!({"type":"attached","chat":chat})).is_err()
        {
            conn.end("closed");
        }
    }

    /// Action `id`, `op`, on connection `binding`: its sites held to `policy`, and a form
    /// submitted only as `forms` says (the extension decides by it in the page).
    pub(super) fn action(
        &self,
        sink: &Sink,
        id: u64,
        binding: u64,
        op: ChromeOp,
        policy: BrowserNetworkPolicy,
        forms: ChromeFormPolicy,
        remaining_ms: u64,
    ) {
        let result = |value| Event::Ai { done: AiDone::Browser { id, result: BrowserResult(value) } };
        let Some(conn) = lock(&self.state).links.get(&binding).cloned() else { return sink.emit(result(Err(CLOSED.into()))) };
        if op.sites().iter().any(|site| policy.denies(site)) {
            return sink.emit(result(Err("That site is blocked in AI settings.".into())));
        }
        let most = if op.moves_a_file() { wire::LINE_MOST } else { PAGE_ANSWER_MOST };
        let Some((action, answer)) = conn.expect(most) else {
            return sink.emit(result(Err("Chrome already has a pending action.".into())));
        };
        let message = json!({"type":"action","id":action,"op":op,"blocked":policy.blocked,"allowed":policy.allowed,"forms":forms});
        let events = sink.clone();
        let state = Arc::downgrade(&self.state);
        let waiting = conn.clone();
        let wait = Duration::from_millis(remaining_ms).clamp(Duration::from_millis(1), ACTION_MOST);
        // Sent on the action's own thread: an upload's bytes take a moment, and the pool goes on.
        let started = spawn("chrome-action", move || {
            if waiting.send(&message).is_err() {
                waiting.end("closed");
            }
            let value = match answer.recv_timeout(wait) {
                Ok(value) => value,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // The host waits longer than this, so this is what's said: told to let the
                    // action go, it takes the next one, as a read asked again is.
                    if waiting.send(&json!({"type":"forget","id":action})).is_err() {
                        waiting.end("closed");
                    }
                    Err(CHROME_NO_ANSWER.into())
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => Err(CLOSED.into()),
            };
            waiting.forget(action);
            // An answer that came after the connection ended or moved is not the chat's.
            let current = state.upgrade().is_some_and(|s| lock(&s).links.get(&binding).is_some_and(|c| Arc::ptr_eq(c, &waiting)));
            let value = if current { value } else { Err(CLOSED.into()) };
            events.emit(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(value) } });
        });
        if started.is_err() {
            conn.forget(action);
            sink.emit(result(Err(CLOSED.into())));
        }
    }
}

impl Drop for ChromeTabs {
    fn drop(&mut self) {
        self.door.take();
        let mut state = lock(&self.state);
        let asking = state.asking.take().map(|(_, c, _)| c);
        let conns: Vec<Arc<Conn>> = state.links.drain().map(|(_, c)| c).chain(asking).collect();
        for conn in &conns {
            conn.leaving("closed");
        }
        drop(state);
        for conn in conns {
            conn.end("closed");
        }
    }
}

/// A connection that ended by itself (Chrome closed it, or it broke): what it was is forgotten,
/// and the engine told.
fn ended(state: &Mutex<State>, sink: &Sink, conn: &Arc<Conn>) {
    let mut s = lock(state);
    s.open = s.open.saturating_sub(1);
    let asked = s.asking.as_ref().filter(|(_, c, _)| Arc::ptr_eq(c, conn)).map(|(r, _, _)| *r);
    if asked.is_some() {
        s.asking = None;
    }
    let bindings: Vec<u64> = s.links.iter().filter(|(_, c)| Arc::ptr_eq(c, conn)).map(|(b, _)| *b).collect();
    for b in &bindings {
        s.links.remove(b);
    }
    drop(s);
    if let Some(request) = asked {
        sink.emit(Event::Ai { done: AiDone::ChromeAskEnded { request } });
    }
    for binding in bindings {
        sink.emit(Event::Ai { done: AiDone::ChromeConnection { binding, connected: false } });
    }
}

/// `conn` asks for the person's answer, as Chrome's profile `profile`: any request before it
/// ends, replaced.
fn asking(state: &Mutex<State>, sink: &Sink, conn: &Arc<Conn>, profile: String) -> Option<u64> {
    let mut s = lock(state);
    s.requests = s.requests.checked_add(1)?;
    let request = s.requests;
    let before = s.asking.replace((request, conn.clone(), Instant::now()));
    if let Some((_, replaced, _)) = &before {
        replaced.leaving("replaced");
    }
    drop(s);
    if let Some((old, replaced, _)) = before {
        replaced.end("replaced");
        sink.emit(Event::Ai { done: AiDone::ChromeAskEnded { request: old } });
    }
    sink.emit(Event::Ai { done: AiDone::ChromeAsked { request, profile } });
    Some(request)
}

/// Whether `conn` is still asking or allowed; one asking past its time ends, unanswered.
fn still_wanted(state: &Mutex<State>, sink: &Sink, conn: &Arc<Conn>) -> bool {
    let mut s = lock(state);
    if let Some((request, c, since)) = &s.asking
        && Arc::ptr_eq(c, conn)
    {
        if since.elapsed() < s.ask_for {
            return true;
        }
        let request = *request;
        s.asking = None;
        drop(s);
        conn.end("expired");
        sink.emit(Event::Ai { done: AiDone::ChromeAskEnded { request } });
        return false;
    }
    s.links.values().any(|c| Arc::ptr_eq(c, conn))
}

/// A reply from Chrome as the action's result: what it gave, or why not (a short line).
fn reply_of(value: &Value) -> Result<Value, String> {
    match (value["ok"].as_bool(), value.get("result")) {
        (Some(true), Some(result)) => Ok(result.clone()),
        (Some(false), _) => Err(value["error"].as_str().unwrap_or("Chrome could not complete the action.").chars().take(180).collect()),
        _ => Err(CLOSED.into()),
    }
}
