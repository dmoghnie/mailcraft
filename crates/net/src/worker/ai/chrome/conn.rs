//! One connection from MailCraft's Chrome host: its hello, the person's answer waited for, then
//! Chrome's replies to the actions sent, one at a time. Everything read is hostile: a line past
//! its size, a hello that doesn't come in time, or anything but a reply to the action asked
//! for ends the connection.
use super::wire::{Lines, Read, write_line};
use super::*;
use std::os::unix::net::UnixStream;
use std::sync::Weak;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Said of a page's answer past the most MailCraft takes of one.
const TOO_LARGE: &str = "Chrome's answer was larger than MailCraft takes from a page: narrow it (a page map `within` one part).";
/// How long the host has to say hello.
const HELLO_WITHIN: Duration = Duration::from_secs(5);
/// How often a quiet connection looks at whether it's still wanted.
const TICK: Duration = Duration::from_millis(250);
/// The longest name of a Chrome profile shown, in bytes.
const PROFILE_MOST: usize = 60;

pub(in crate::worker::ai) struct Conn {
    writer: Mutex<UnixStream>,
    /// Why it's leaving, said by whoever took it out of the requests and connections, with
    /// those still locked: its own thread, finding it no longer wanted and reaching its end
    /// first, then tells the host that, rather than closing on it a moment before the reason is
    /// written (a denied request's host was closed on with no word, on a busy computer).
    leaving: Mutex<Option<&'static str>>,
    /// Whether the host was told it ended: it's told once.
    told: AtomicBool,
    /// The action waiting for Chrome's reply, where it goes, and the most its result may take.
    waiting: Mutex<Option<(u64, mpsc::SyncSender<Result<Value, String>>, usize)>>,
    actions: AtomicU64,
}

impl Conn {
    pub(super) fn new(stream: &UnixStream) -> std::io::Result<Conn> {
        Ok(Conn {
            writer: Mutex::new(stream.try_clone()?),
            leaving: Mutex::new(None),
            told: AtomicBool::new(false),
            waiting: Mutex::new(None),
            actions: AtomicU64::new(0),
        })
    }

    pub(super) fn send(&self, value: &Value) -> std::io::Result<()> {
        write_line(&lock(&self.writer), value)
    }

    /// It's being ended for `reason`: said while what it was taken out of is still locked,
    /// before [`Conn::end`], so its own thread can't find it unwanted without knowing why.
    pub(super) fn leaving(&self, reason: &'static str) {
        lock(&self.leaving).get_or_insert(reason);
    }

    /// The connection ended, the host told why (`denied`, `expired`, `replaced`,
    /// `disconnected`, `closed`) when it still listens, and once.
    pub(super) fn end(&self, reason: &str) {
        let writer = lock(&self.writer);
        if !self.told.swap(true, Ordering::AcqRel) {
            let _ = write_line(&writer, &json!({"type":"ended","reason":reason}));
        }
        let _ = writer.shutdown(std::net::Shutdown::Both);
        drop(writer);
        self.closed();
    }

    /// Its own thread is done with it: ended by someone, the host is told why, whoever of the
    /// two gets here first; ended by itself (Chrome closed it, or it broke), it's closed.
    pub(super) fn finish(&self) {
        let why = *lock(&self.leaving);
        match why {
            Some(reason) => self.end(reason),
            None => {
                lock(&self.writer).shutdown(std::net::Shutdown::Both).ok();
                self.closed();
            }
        }
    }

    /// The connection is over: the action waiting, if any, learns so at once.
    fn closed(&self) {
        lock(&self.waiting).take();
    }

    /// A new action's id, and where its reply comes, its result at most `most` bytes as JSON:
    /// none while another waits.
    pub(super) fn expect(&self, most: usize) -> Option<(u64, mpsc::Receiver<Result<Value, String>>)> {
        let mut waiting = lock(&self.waiting);
        if waiting.is_some() {
            return None;
        }
        let id = self.actions.fetch_add(1, Ordering::AcqRel).checked_add(1)?;
        let (tx, rx) = mpsc::sync_channel(1);
        *waiting = Some((id, tx, most));
        Some((id, rx))
    }

    /// Action `id` no longer waits.
    pub(super) fn forget(&self, id: u64) {
        let mut waiting = lock(&self.waiting);
        if waiting.as_ref().is_some_and(|(w, _, _)| *w == id) {
            *waiting = None;
        }
    }

    /// Chrome's reply `value`, given to the action it answers: false when no action ever had
    /// its id. One that came after its action stopped waiting is let go.
    fn replied(&self, value: &Value) -> bool {
        let id = value["id"].as_u64().unwrap_or(0);
        id >= 1 && id <= self.actions.load(Ordering::Acquire) && {
            self.answer(value);
            true
        }
    }

    fn answer(&self, value: &Value) {
        let mut waiting = lock(&self.waiting);
        match waiting.take() {
            Some((id, tx, most)) if value["id"].as_u64() == Some(id) => {
                let reply = reply_of(value).and_then(|result| {
                    // A page's answer is small (the extension cuts it); a file's comes whole.
                    if most < wire::LINE_MOST && result.to_string().len() > most { Err(TOO_LARGE.to_string()) } else { Ok(result) }
                });
                let _ = tx.try_send(reply);
            }
            other => *waiting = other,
        }
    }
}

/// The profile's name as the hello gives it: one line of a few words, else "Chrome".
pub(super) fn profile_of(hello: &Value) -> String {
    hello["profile"]
        .as_str()
        .map(str::trim)
        .filter(|p| !p.is_empty() && p.len() <= PROFILE_MOST && !p.chars().any(char::is_control))
        .unwrap_or("Chrome")
        .to_owned()
}

/// Serve the connection `stream` from a peer already checked, until it ends.
pub(super) fn serve(stream: UnixStream, state: Weak<Mutex<State>>, sink: Sink) {
    let Ok(conn) = Conn::new(&stream).map(Arc::new) else {
        if let Some(state) = state.upgrade() {
            let mut s = lock(&state);
            s.open = s.open.saturating_sub(1);
        }
        return;
    };
    let _ = stream.set_read_timeout(Some(TICK));
    // Long enough for an upload's bytes to go to a host that's reading them.
    let _ = lock(&conn.writer).set_write_timeout(Some(Duration::from_secs(10)));
    let mut lines = Lines::new(stream, wire::LINE_MOST);
    talk(&mut lines, &state, &sink, &conn);
    conn.finish();
    if let Some(state) = state.upgrade() {
        ended(&state, &sink, &conn);
    }
}

fn talk(lines: &mut Lines, state: &Weak<Mutex<State>>, sink: &Sink, conn: &Arc<Conn>) {
    let until = Instant::now() + HELLO_WITHIN;
    let hello = loop {
        match lines.next() {
            Read::Line(value) => break value,
            Read::Idle if Instant::now() < until => {}
            _ => return,
        }
    };
    if hello["type"] != "hello" {
        return;
    }
    let Some(shared) = state.upgrade() else { return };
    if asking(&shared, sink, conn, profile_of(&hello)).is_none() || conn.send(&json!({"type":"asked"})).is_err() {
        return;
    }
    drop(shared);
    loop {
        let Some(shared) = state.upgrade() else { return };
        if !still_wanted(&shared, sink, conn) {
            return;
        }
        drop(shared);
        match lines.next() {
            Read::Idle => {}
            Read::Line(value) if value["type"] == "reply" && conn.replied(&value) => {}
            _ => return,
        }
    }
}
