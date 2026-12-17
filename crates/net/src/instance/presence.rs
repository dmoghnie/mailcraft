//! One writer of a data folder at a time, between MailCraft's window and a process working in
//! the background with no window (design H). Two system file locks in `<root>/.locks` say who
//! is there: `foreground.lock`, held by the window for its whole life (and by `mailcraft-cli`
//! while it has the data files open), and `background.lock`, held by the background process
//! while it works. Whichever takes its own lock first, the other sees it:
//!
//! - the background process takes `background.lock`, then looks at `foreground.lock`: held, it
//!   lets its own go and waits on standby ([`background_start`]);
//! - the window takes `foreground.lock`, then looks at `background.lock`: held, it asks the
//!   background process to yield over the single-instance socket and waits for its lock to go,
//!   asking again while the ask doesn't reach it (one just starting listens a moment after it
//!   took its lock) ([`window_start`]).
//!
//! The waiting process takes `foreground.lock` to learn it's free and lets it go at once
//! ([`standby_until_free`]); it starts work again only once it stays free for a grace period.
//!
//! As the store's leases (`mailcraft_store`'s `files/leases.rs`): the locks are the system's
//! (`File::try_lock`, per open file, so two handles in one process keep each other out), let go
//! however the process ends; their files are never deleted, nor read or written. Where the file
//! system has no locks (some network shares) the window goes on as before, but the background
//! process can't be kept to one writer, so it isn't offered there ([`locks_work`]).
//!
//! The yield and quit asks are one line each way on the single-instance socket, as a launch's
//! hand-over is: `{"key": …, "yield": true}` (or `"quit"`), answered `yielding`, `quitting`, or
//! `ok` by a window, which stays. The answer is read within a time and at most a few bytes.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Patient, TIMEOUT, UnixStream, read_key, socket_path};

/// The folder in the data folder the locks are kept in (the store's leases' too).
pub const LOCKS: &str = ".locks";
/// The window's lock.
pub const FOREGROUND: &str = "foreground.lock";
/// The background process's lock.
pub const BACKGROUND: &str = "background.lock";
/// What the background process answers an AI agent's ask that needs the person: only the window
/// can ask them (`mailcraft-cli mcp` then starts it).
pub const WINDOW_NEEDED: &str = "window needed";
/// How long taking a lock waits: the other side's look at it holds it for a moment.
pub const TAKE_WAIT: Duration = Duration::from_secs(2);
/// How long the window waits for the background process to let its lock go once asked.
pub const YIELD_WAIT: Duration = Duration::from_secs(30);
/// How long the window's lock must stay free before the background process works again.
pub const GRACE: Duration = Duration::from_secs(15);
/// How often a window asks a background process it didn't reach again.
pub const ASK_AGAIN: Duration = Duration::from_millis(250);
/// How often a wait looks again.
const POLL: Duration = Duration::from_millis(25);
/// How many times an ask is made while the socket's key isn't in place yet.
const KEY_TRIES: usize = 5;
const KEY_WAIT: Duration = Duration::from_millis(40);
/// The longest answer read.
const MAX_ANSWER: u64 = 16;

/// A lock held: let go when dropped (or when the process ends, however it ends).
#[derive(Debug)]
pub struct Lease {
    /// The locked file; `None` where the file system has no locks.
    file: Option<File>,
}

impl Lease {
    /// Whether this lease holds anything: not where the file system has no locks.
    pub fn holds(&self) -> bool {
        self.file.is_some()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Closing the file lets the lock go too: an error here is no matter.
        if let Some(f) = &self.file {
            let _ = f.unlock();
        }
    }
}

/// The lock file `name` of the data folder `root`.
pub fn lock_path(root: &Path, name: &str) -> PathBuf {
    root.join(LOCKS).join(name)
}

/// What one try at a lock came to.
#[derive(Debug, PartialEq, Eq)]
enum Tried {
    Taken,
    Held,
    /// The file system has no locks (or refused for another reason).
    NoLocks,
}

fn tried(result: Result<(), TryLockError>) -> Tried {
    match result {
        Ok(()) => Tried::Taken,
        Err(TryLockError::WouldBlock) => Tried::Held,
        Err(TryLockError::Error(_)) => Tried::NoLocks,
    }
}

/// The lock file `name` opened (made, with its folder, when it isn't there).
fn open(root: &Path, name: &str) -> std::io::Result<File> {
    let path = lock_path(root, name);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

/// Take the lock `name`, trying for `wait` at most: `None` when another holds it all that time.
fn take(root: &Path, name: &str, wait: Duration) -> std::io::Result<(Option<Lease>, Tried)> {
    let file = open(root, name)?;
    let until = Instant::now() + wait;
    loop {
        match tried(file.try_lock()) {
            Tried::Taken => return Ok((Some(Lease { file: Some(file) }), Tried::Taken)),
            Tried::NoLocks => return Ok((Some(Lease { file: None }), Tried::NoLocks)),
            Tried::Held if Instant::now() >= until => return Ok((None, Tried::Held)),
            Tried::Held => std::thread::sleep(POLL),
        }
    }
}

/// Whether another holds the lock `name`: asked by taking it through a handle of its own and
/// letting it go at once. Never made: when it isn't there, nobody holds it. Where the file system
/// has no locks, nobody does.
fn held(root: &Path, name: &str) -> bool {
    let Ok(file) = File::open(lock_path(root, name)) else { return false };
    tried(file.try_lock()) == Tried::Held
}

/// The window's lock on `root`, waiting [`TAKE_WAIT`] at most: `None` when another window (or
/// the CLI) holds it. Where the file system has no locks, a lease that holds nothing (the window
/// goes on as it did before these locks), said in the log.
pub fn take_foreground(root: &Path) -> std::io::Result<Option<Lease>> {
    let (lease, how) = take(root, FOREGROUND, TAKE_WAIT)?;
    if how == Tried::NoLocks {
        log::warn!("{}: can't be locked: a process working in the background isn't kept out", lock_path(root, FOREGROUND).display());
    }
    Ok(lease)
}

/// The background process's lock on `root`, waiting [`TAKE_WAIT`] at most: `None` when another
/// background process holds it. An error where the file system has no locks: one writer can't
/// be made sure of there.
pub fn take_background(root: &Path) -> std::io::Result<Option<Lease>> {
    match take(root, BACKGROUND, TAKE_WAIT)? {
        (_, Tried::NoLocks) => Err(no_locks(root)),
        (lease, _) => Ok(lease),
    }
}

fn no_locks(root: &Path) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, format!("{}: the file system can't lock files", root.join(LOCKS).display()))
}

/// Whether a window (or the CLI) holds `root`'s window lock.
pub fn foreground_held(root: &Path) -> bool {
    held(root, FOREGROUND)
}

/// Whether a background process holds `root`'s background lock.
pub fn background_held(root: &Path) -> bool {
    held(root, BACKGROUND)
}

/// Whether `root`'s file system can lock files: work in the background is offered only where
/// it can.
pub fn locks_work(root: &Path) -> bool {
    open(root, BACKGROUND).is_ok_and(|file| match tried(file.try_lock()) {
        Tried::Taken => file.unlock().is_ok(),
        Tried::Held => true,
        Tried::NoLocks => false,
    })
}

/// Wait at most `wait` for `root`'s background lock to go: whether it went.
pub fn wait_background_free(root: &Path, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    loop {
        if !background_held(root) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// The window's lock on `root`, waited for with no time limit while another (the CLI, an
/// agent's read) holds it. An error where the file system has no locks.
pub fn take_foreground_waiting(root: &Path) -> std::io::Result<Lease> {
    let file = open(root, FOREGROUND)?;
    file.lock()?;
    Ok(Lease { file: Some(file) })
}

/// Wait, with no time limit, until `root`'s window lock is free: taken, then let go at once.
pub fn wait_foreground_free(root: &Path) -> std::io::Result<()> {
    let file = open(root, FOREGROUND)?;
    file.lock()?;
    file.unlock()
}

/// On standby: wait until `root`'s window lock is free and stays so for `grace` (a window that
/// closed and is opened again a moment later isn't fought over), then return, for the
/// background process to start working again. `pause` waits out the grace (a test's is short).
pub fn standby_until_free(root: &Path, grace: Duration, mut pause: impl FnMut(Duration)) -> std::io::Result<()> {
    loop {
        wait_foreground_free(root)?;
        pause(grace);
        if !foreground_held(root) {
            return Ok(());
        }
    }
}

/// How a background process starts on a data folder.
#[derive(Debug)]
pub enum BackgroundStart {
    /// It works: the background lock is its own for as long as it holds the lease.
    Active(Lease),
    /// The window (or the CLI) has the data folder: it waits on standby, holding nothing.
    Standby,
    /// Another background process works there already: it ends.
    Busy,
}

/// A background process starting on `root`: its own lock first, then a look at the window's.
/// An error where the file system has no locks.
pub fn background_start(root: &Path) -> std::io::Result<BackgroundStart> {
    let Some(lease) = take_background(root)? else { return Ok(BackgroundStart::Busy) };
    if foreground_held(root) {
        drop(lease);
        return Ok(BackgroundStart::Standby);
    }
    Ok(BackgroundStart::Active(lease))
}

/// What became of a background process as the window started.
#[derive(Debug, PartialEq, Eq)]
pub enum Background {
    /// None was working.
    None,
    /// One was, and has let the data folder go.
    Yielded,
    /// One was asked, and still held it after the wait: the data files say they're open in
    /// another copy, as before these locks.
    StillThere,
}

/// How a window starts on a data folder.
#[derive(Debug)]
pub enum WindowStart {
    /// It has the window lock, and what became of a background process.
    Ours(Lease, Background),
    /// Another window (or the CLI) holds it: the single-instance hand-over applies.
    Elsewhere,
}

/// A window (or the CLI) starting on `root`: the window lock first, then a look at the
/// background's; one working there is asked to yield (`ask`, over the socket) and waited for,
/// `wait` at most. A background process just starting holds its lock a moment before it listens,
/// and looks at the window's lock only once, before that: an ask that doesn't reach it is made
/// again while waiting ([`ASK_AGAIN`]), or it would never learn of the window and keep the data
/// folder.
pub fn window_start(root: &Path, ask: impl FnMut() -> std::io::Result<Answer>, wait: Duration) -> std::io::Result<WindowStart> {
    let Some(lease) = take_foreground(root)? else { return Ok(WindowStart::Elsewhere) };
    if !background_held(root) {
        return Ok(WindowStart::Ours(lease, Background::None));
    }
    let gone = if wait_asking(root, ask, wait) { Background::Yielded } else { Background::StillThere };
    if gone == Background::StillThere {
        log::warn!("background work still has the data folder after {}s", wait.as_secs());
    }
    Ok(WindowStart::Ours(lease, gone))
}

/// How far apart [`take_over`] looks at a window's lock twice.
const MOMENT: Duration = Duration::from_millis(30);

/// A window (or the CLI) starting on `root`, as [`window_start`] does it with the background
/// process asked over its socket ([`ask_to_yield`]) and waited for [`YIELD_WAIT`]; but at once
/// [`WindowStart::Elsewhere`] when another window (or the CLI) holds the window lock: a launch
/// handing a link to the running window doesn't wait [`TAKE_WAIT`] for it. Held only while it's
/// looked at twice, a moment apart: a background process on standby takes it for a moment to
/// learn it's free, and a window that took that for another would go on without the lock.
pub fn take_over(root: &Path) -> std::io::Result<WindowStart> {
    if foreground_held(root) && {
        std::thread::sleep(MOMENT);
        foreground_held(root)
    } {
        return Ok(WindowStart::Elsewhere);
    }
    window_start(root, || ask_to_yield(root), YIELD_WAIT)
}

/// Ask the background process on `root` to yield, again while it isn't reached, and wait at most
/// `wait` for its lock to go: whether it went. Once answered (or not answered in time, which
/// asking again would only wait out again) it isn't asked again.
fn wait_asking(root: &Path, mut ask: impl FnMut() -> std::io::Result<Answer>, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    let mut answered = false;
    let mut unreached: Option<Instant> = None;
    loop {
        if !answered && unreached.is_none_or(|at| at.elapsed() >= ASK_AGAIN) {
            match ask() {
                Ok(answer) => {
                    log::info!("background work asked to yield: {answer:?}");
                    answered = true;
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                    log::info!("background work didn't answer ({e}): waiting for it all the same");
                    answered = true;
                }
                Err(e) => {
                    if unreached.is_none() {
                        log::info!("background work not reached ({e}): asking again while waiting");
                    }
                    unreached = Some(Instant::now());
                }
            }
        }
        if !background_held(root) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// What a socket asks of the running MailCraft, besides a launch's hand-over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Let the data folder go for the window (the background process waits on standby).
    Yield,
    /// End (work in the background turned off).
    Quit,
}

/// What the running MailCraft answers an [`Ask`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A window, which stays as it is.
    Stays,
    /// The background process lets the data folder go.
    Yielding,
    /// The background process ends.
    Quitting,
}

impl Answer {
    /// The line the socket answers with.
    pub fn line(self) -> &'static str {
        match self {
            Answer::Stays => "ok\n",
            Answer::Yielding => "yielding\n",
            Answer::Quitting => "quitting\n",
        }
    }

    /// An answer line read: `None` when it isn't one.
    pub fn parse(line: &str) -> Option<Answer> {
        match line.trim_end() {
            "ok" => Some(Answer::Stays),
            "yielding" => Some(Answer::Yielding),
            "quitting" => Some(Answer::Quitting),
            _ => None,
        }
    }
}

/// The request line for `ask`, with the running MailCraft's `key`.
pub fn request_line(key: &str, ask: Ask) -> String {
    let field = match ask {
        Ask::Yield => "yield",
        Ask::Quit => "quit",
    };
    let mut line = serde_json::json!({ "key": key, field: true }).to_string();
    line.push('\n');
    line
}

/// The ask in a request, when it is one: `"yield": true` or `"quit": true` (a quit wins). The key
/// is the server's to check.
pub fn ask_in(request: &serde_json::Value) -> Option<Ask> {
    let set = |field: &str| request.get(field).and_then(serde_json::Value::as_bool) == Some(true);
    if set("quit") {
        Some(Ask::Quit)
    } else if set("yield") {
        Some(Ask::Yield)
    } else {
        None
    }
}

/// Ask the MailCraft running on `root` to yield.
pub fn ask_to_yield(root: &Path) -> std::io::Result<Answer> {
    ask_at(&socket_path(root).ok_or_else(no_socket)?, Ask::Yield)
}

/// Ask the MailCraft running on `root` to quit (a window stays).
pub fn ask_to_quit(root: &Path) -> std::io::Result<Answer> {
    ask_at(&socket_path(root).ok_or_else(no_socket)?, Ask::Quit)
}

fn no_socket() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "no folder for the socket")
}

/// [`ask_to_yield`] or [`ask_to_quit`] at the socket `socket`: asked again a few times while its
/// key isn't in place (a process listens before its key has its name). One that doesn't answer
/// in time isn't asked again, as a launch's hand-over isn't: each ask waits out [`TIMEOUT`].
pub fn ask_at(socket: &Path, ask: Ask) -> std::io::Result<Answer> {
    let mut last = std::io::Error::other("not asked");
    for _ in 0..KEY_TRIES {
        match ask_once(socket, ask) {
            Ok(answer) => return Ok(answer),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => return Err(e),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound) && !socket.exists() => return Err(e),
            Err(e) => last = e,
        }
        std::thread::sleep(KEY_WAIT);
    }
    Err(last)
}

fn ask_once(socket: &Path, ask: Ask) -> std::io::Result<Answer> {
    let stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let key = read_key(socket)?;
    let mut writer = &stream;
    writer.write_all(request_line(&key, ask).as_bytes())?;
    let mut reply = String::new();
    BufReader::new(Patient::new(&stream).take(MAX_ANSWER)).read_line(&mut reply)?;
    Answer::parse(&reply).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not an answer"))
}

#[cfg(test)]
mod tests;
