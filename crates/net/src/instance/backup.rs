//! A backup asked of the running window over its socket (`mailcraft-cli backup`): only the
//! MailCraft that has the data files open can copy each as it was at one moment while it goes
//! on writing it, as **Back up now** does.
//!
//! The asker sends one line, `{"key": …, "backup": BackupAsk}`; the window's socket answers a
//! line at a time, each one JSON value ([`Answer`]): `"notTaken"` when the window didn't take
//! the ask within [`TAKE_WAIT`] (it was withdrawn, so nothing is begun: the asker may copy the
//! files itself), `{"refused": why}`, or `"begun"`, then `"making"` every [`ALIVE_EVERY`] while
//! it's made and `{"ended": report}` last. Never two backups at once into one folder: the
//! asker copies on its own only when nothing was begun (no window, `"notTaken"`, no answer at
//! all), never once `"begun"` came.
//!
//! The answers are as hostile as any file: each line is read within a time and at most
//! [`MAX_ANSWER`] long, at most [`MAX_LINES`] of them, and a report's lists and texts are
//! capped ([`parse_answer`]).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use mailcraft_model::job::{BackupAsk, BackupFailure, BackupNote, BackupReport};
use serde::{Deserialize, Serialize};

use super::{Patient, TIMEOUT, UnixStream, read_key, socket_path};

/// How long the window's socket waits for the window to take a backup asked for; then the ask
/// is withdrawn and the asker told so (`"notTaken"`).
pub const TAKE_WAIT: Duration = Duration::from_secs(10);
/// How often the window's socket says the backup is still being made.
pub const ALIVE_EVERY: Duration = Duration::from_secs(5);
/// How long the asker waits for the first answer: the window's socket answers within
/// [`TAKE_WAIT`] (or at once, the ask taken), so this is only a socket that doesn't answer.
const FIRST_WAIT: Duration = Duration::from_secs(25);
/// How long the asker waits for each answer once the backup was begun: many times
/// [`ALIVE_EVERY`].
const IDLE_WAIT: Duration = Duration::from_secs(60);
/// The longest answer line read.
pub const MAX_ANSWER: u64 = 256 << 10;
/// The most answer lines read after `"begun"` (a day and more of `"making"`).
pub const MAX_LINES: usize = 100_000;
/// The longest folder an ask names, and the longest text an answer keeps.
const MAX_TEXT: usize = 4096;
/// The most notes, and older backups removed or left, a report keeps.
const MAX_LISTED: usize = 64;

/// What the window's socket answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    /// The window didn't take the ask in time, and never will: nothing was begun.
    NotTaken,
    /// The window won't make it now (a backup being made already, a data file compacted…).
    Refused(String),
    /// The window began it: answers follow until [`Answer::Ended`].
    Begun,
    /// Still being made.
    Making,
    /// How it ended: made, failed or stopped.
    Ended(Box<BackupReport>),
}

/// `answer` as the line the window's socket writes.
pub fn answer_line(answer: &Answer) -> String {
    let mut line = serde_json::to_string(answer).unwrap_or_else(|_| "\"notTaken\"".to_string());
    line.push('\n');
    line
}

/// The request the asker sends: the key and the ask, as one line.
pub fn request_line(key: &str, ask: &BackupAsk) -> String {
    let mut line = serde_json::json!({ "key": key, "backup": ask }).to_string();
    line.push('\n');
    line
}

/// The ask in a request (`request`, its `"backup"`), or `None` when it isn't one MailCraft
/// makes: a folder that isn't a full path, or longer than any path, or a locked one in a locked
/// one.
pub fn ask_in(request: &serde_json::Value) -> Option<BackupAsk> {
    let ask: BackupAsk = serde_json::from_value(request.get("backup")?.clone()).ok()?;
    let usable = ask.unlocked().map(|(plain, _)| plain.folder()).is_some_and(|f| f.len() <= MAX_TEXT && Path::new(f).is_absolute());
    usable.then_some(ask)
}

/// An answer line read, its texts and lists capped: `None` when it isn't one.
pub fn parse_answer(line: &str) -> Option<Answer> {
    Some(match serde_json::from_str::<Answer>(line.trim_end()).ok()? {
        Answer::Refused(why) => Answer::Refused(capped(why)),
        Answer::Ended(report) => Answer::Ended(Box::new(capped_report(*report))),
        other => other,
    })
}

/// `text` cut to [`MAX_TEXT`] bytes, at a character's end.
fn capped(mut text: String) -> String {
    if text.len() > MAX_TEXT {
        let end = (0..=MAX_TEXT).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
        text.truncate(end);
    }
    text
}

fn capped_list(list: Vec<String>) -> Vec<String> {
    list.into_iter().take(MAX_LISTED).map(capped).collect()
}

/// A report as the asker keeps it: no more of each list than [`MAX_LISTED`], no text longer
/// than [`MAX_TEXT`].
fn capped_report(report: BackupReport) -> BackupReport {
    let note = |n: BackupNote| match n {
        BackupNote::DamagedCopiedWhole(f) => BackupNote::DamagedCopiedWhole(capped(f)),
        BackupNote::AccountGone(f) => BackupNote::AccountGone(capped(f)),
        BackupNote::KeptElsewhere(f) => BackupNote::KeptElsewhere(capped(f)),
        other => other,
    };
    let error = |e: BackupFailure| match e {
        BackupFailure::FolderMissing { folder } => BackupFailure::FolderMissing { folder: capped(folder) },
        BackupFailure::NotPermitted { path } => BackupFailure::NotPermitted { path: capped(path) },
        BackupFailure::KeptChanging { path } => BackupFailure::KeptChanging { path: capped(path) },
        BackupFailure::TooMuchWritten { file } => BackupFailure::TooMuchWritten { file: capped(file) },
        BackupFailure::Busy { file } => BackupFailure::Busy { file: capped(file) },
        BackupFailure::Disk { path, error } => BackupFailure::Disk { path: capped(path), error: capped(error) },
        BackupFailure::Other { error } => BackupFailure::Other { error: capped(error) },
        other => other,
    };
    BackupReport {
        path: report.path.map(capped),
        notes: report.notes.into_iter().take(MAX_LISTED).map(note).collect(),
        pruned: capped_list(report.pruned),
        left: capped_list(report.left),
        error: report.error.map(error),
        ..report
    }
}

/// What came of asking the running window for a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// No MailCraft has this data folder open here.
    NotRunning,
    /// One may have, but nothing was begun there (why): the asker may back up on its own.
    NotTaken(String),
    /// The window won't make it now (why): nothing was begun.
    Refused(String),
    /// The window made it, or it failed or was stopped there.
    Ended(BackupReport),
    /// The window began it, then stopped answering (why): it may still be being made.
    Lost(String),
}

/// How long the asker waits: for the first answer, and for each after `"begun"`.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    pub first: Duration,
    pub idle: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Waits { first: FIRST_WAIT, idle: IDLE_WAIT }
    }
}

/// Ask the MailCraft that has the data folder `data` open, on this screen, to make the backup
/// `ask`; `begun` hears when it has begun it.
pub fn ask_window(data: &Path, ask: &BackupAsk, begun: &mut dyn FnMut()) -> Asked {
    match socket_path(data) {
        Some(socket) => ask_at(&socket, ask, Waits::default(), begun),
        None => Asked::NotRunning,
    }
}

/// [`ask_window`] through the socket at `socket`.
pub fn ask_at(socket: &Path, ask: &BackupAsk, waits: Waits, begun: &mut dyn FnMut()) -> Asked {
    let stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        // Nobody listens: no socket, or one left by a MailCraft that didn't exit cleanly.
        Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound) => return Asked::NotRunning,
        Err(e) => return Asked::NotTaken(format!("its socket couldn't be reached ({e})")),
    };
    let key = match read_key(socket) {
        Ok(key) if !key.is_empty() => key,
        _ => return Asked::NotTaken("its key couldn't be read".into()),
    };
    let sent = stream.set_write_timeout(Some(TIMEOUT)).and_then(|()| (&stream).write_all(request_line(&key, ask).as_bytes()));
    if let Err(e) = sent {
        return Asked::NotTaken(format!("it couldn't be asked ({e})"));
    }
    let mut reader = BufReader::new(Patient { stream: &stream, until: Instant::now() + waits.first });
    match read_answer(&mut reader) {
        Ok(Answer::NotTaken) => Asked::NotTaken("its window didn't take the request in time".into()),
        Ok(Answer::Refused(why)) => Asked::Refused(why),
        Ok(Answer::Begun) => {
            begun();
            follow(&mut reader, waits.idle)
        }
        // Said before it was begun: whether it was is unknown, so nothing is begun here.
        Ok(Answer::Making | Answer::Ended(_)) => Asked::Lost("it answered out of turn".into()),
        // An older MailCraft, which closes on a request it doesn't know, or one closing.
        Err(e) => Asked::NotTaken(format!("it didn't answer ({e})")),
    }
}

/// The answers after `"begun"`, until the backup ended.
fn follow(reader: &mut BufReader<Patient<'_>>, idle: Duration) -> Asked {
    for _ in 0..MAX_LINES {
        reader.get_mut().until = Instant::now() + idle;
        match read_answer(reader) {
            Ok(Answer::Making) => {}
            Ok(Answer::Ended(report)) => return Asked::Ended(*report),
            Ok(_) => return Asked::Lost("it answered out of turn".into()),
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Asked::Lost("it closed before the backup ended".into()),
            Err(e) => return Asked::Lost(format!("it stopped answering ({e})")),
        }
    }
    Asked::Lost("it answered too often".into())
}

/// One answer line: within its time, at most [`MAX_ANSWER`] long, ended by a newline.
fn read_answer(reader: &mut impl BufRead) -> std::io::Result<Answer> {
    let mut line = String::new();
    let read = reader.take(MAX_ANSWER).read_line(&mut line)?;
    if read == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    if !line.ends_with('\n') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "an answer too long, or cut off"));
    }
    parse_answer(&line).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not an answer"))
}

/// What the fuzz target checks of an answer line, and of a request's ask: never a panic, a
/// parsed answer's texts and lists within their caps, it reads back the same written again,
/// and an ask is only one with a full path.
pub fn fuzz_answer(data: &[u8]) -> bool {
    let text = String::from_utf8_lossy(data);
    let answer_ok = match parse_answer(&text) {
        None => true,
        Some(answer) => within_caps(&answer) && parse_answer(&answer_line(&answer)).as_ref() == Some(&answer),
    };
    let ask_ok = match serde_json::from_str::<serde_json::Value>(&text).ok().as_ref().and_then(ask_in) {
        None => true,
        Some(ask) => {
            let folder = ask.folder();
            ask.unlocked().is_some() && Path::new(folder).is_absolute() && folder.len() <= MAX_TEXT
        }
    };
    let mut reader = std::io::Cursor::new(data);
    let read_ok = read_answer(&mut reader).map_or(true, |a| within_caps(&a));
    answer_ok && ask_ok && read_ok
}

fn within_caps(answer: &Answer) -> bool {
    let short = |t: &String| t.len() <= MAX_TEXT;
    match answer {
        Answer::Refused(why) => short(why),
        Answer::Ended(r) => {
            r.path.as_ref().is_none_or(short)
                && r.notes.len() <= MAX_LISTED
                && r.pruned.len() <= MAX_LISTED
                && r.left.len() <= MAX_LISTED
                && r.pruned.iter().chain(&r.left).all(short)
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests;
