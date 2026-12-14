//! A backup `mailcraft-cli backup` asks the window for over the socket
//! (`mailcraft_net::instance::backup`, which has the exchange): the window makes it as **Back up
//! now** does, each data file copied as it was at one moment while it goes on writing it.
//!
//! The socket's thread hands the ask to the window and talks with the asker on a thread of its
//! own ("cli-backup"), one asker at a time, so launches are still answered while a backup is
//! made. The window takes the ask on its next frame ([`Server::follow_backups`]) and begins it,
//! or says why not; an ask not taken within [`TAKE_WAIT`] is withdrawn, under the lock the
//! window takes it by, so the asker, told so, may copy the files itself with nothing begun here.
//! While the backup is made the thread says so every [`ALIVE_EVERY`]; as it ends the window
//! sends its report.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use mailcraft_engine::Session;
use mailcraft_engine::model::job::{BackupAsk, BackupFailure, BackupReport};
use mailcraft_net::instance::backup::{ALIVE_EVERY, Answer, TAKE_WAIT, answer_line, ask_in};
use mailcraft_net::instance::{TIMEOUT, UnixStream};

use super::{Asks, Server, keys_match};

/// The window's side of asks for backups: the one waiting for it to take, and whether an asker
/// is being talked with.
#[derive(Default)]
pub(super) struct Desk {
    waiting: Mutex<Option<Waiting>>,
    open: AtomicBool,
}

/// A backup asked for, waiting for the window, and how to answer the asker.
struct Waiting {
    ask: BackupAsk,
    tell: Sender<Answer>,
}

/// The backup the window is making for an asker: how to tell it, and which backup it is.
#[derive(Default)]
pub(super) struct Following(Option<(Sender<Answer>, Option<Mark>)>);

/// A backup being made, told apart from any other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) folder: String,
    pub(crate) name: String,
    pub(crate) new_folder: bool,
    pub(crate) scheduled: bool,
}

/// What the window makes backups with: the session, or a test's.
pub(crate) trait Backups {
    /// Begin the backup asked for, or say why not.
    fn begin(&mut self, ask: &BackupAsk) -> Result<(), String>;
    /// The backup being made.
    fn running(&self) -> Option<Mark>;
    /// How the last backup ended.
    fn last(&self) -> Option<BackupReport>;
}

impl Backups for Session {
    fn begin(&mut self, ask: &BackupAsk) -> Result<(), String> {
        self.back_up_asked(ask).map(|_| ()).map_err(|e| e.to_string())
    }

    fn running(&self) -> Option<Mark> {
        self.backups.running.as_ref().map(|r| Mark {
            folder: r.folder.clone(),
            name: r.name.clone(),
            new_folder: r.new_folder,
            scheduled: r.scheduled,
        })
    }

    fn last(&self) -> Option<BackupReport> {
        self.backups.last.as_ref().map(|l| l.report.clone())
    }
}

/// The ask in a request line, when it's a backup's and carries `key`.
pub(super) fn asked(line: &str, key: &str) -> Option<BackupAsk> {
    let value: serde_json::Value = serde_json::from_str(line.trim_end()).ok()?;
    let sent = value.get("key")?.as_str()?;
    if key.is_empty() || !keys_match(sent.as_bytes(), key.as_bytes()) {
        return None;
    }
    ask_in(&value)
}

/// How long the asker's thread waits: for the window to take the ask, and between the words
/// it says while the backup is made.
#[derive(Clone, Copy)]
pub(super) struct Times {
    pub(super) take: Duration,
    pub(super) alive: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Times { take: TAKE_WAIT, alive: ALIVE_EVERY }
    }
}

/// Hand `ask` to the window and talk with the asker at the other end of `stream` on a thread of
/// its own; refused while another asker is talked with.
pub(super) fn hand_over(stream: UnixStream, asks: &Arc<Asks>, ask: BackupAsk, times: Times) -> std::io::Result<()> {
    if asks.backup.open.swap(true, Ordering::AcqRel) {
        return say(&stream, &Answer::Refused("MailCraft is making a backup mailcraft-cli asked for already".into()));
    }
    let shared = Arc::clone(asks);
    let started = std::thread::Builder::new().name("cli-backup".into()).spawn(move || {
        if let Err(e) = converse(&stream, &shared, ask, times) {
            log::info!("backup asked for: the asker went ({e})");
        }
        shared.backup.open.store(false, Ordering::Release);
    });
    if let Err(e) = started {
        asks.backup.open.store(false, Ordering::Release);
        log::warn!("backup asked for: no thread to answer ({e})");
    }
    Ok(())
}

/// The talk with the asker: the window's answer, then that it's still being made, then how it
/// ended. The window closing ends it, and the asker hears the socket close.
fn converse(stream: &UnixStream, asks: &Asks, ask: BackupAsk, times: Times) -> std::io::Result<()> {
    let (tell, heard) = channel();
    *asks.backup.waiting.lock().unwrap_or_else(PoisonError::into_inner) = Some(Waiting { ask, tell });
    asks.wake_window();
    let Some(first) = first_answer(asks, &heard, times.take) else {
        return say(stream, &Answer::NotTaken);
    };
    say(stream, &first)?;
    if first != Answer::Begun {
        return Ok(());
    }
    loop {
        match heard.recv_timeout(times.alive) {
            Ok(ended @ Answer::Ended(_)) => return say(stream, &ended),
            Ok(other) => say(stream, &other)?,
            Err(RecvTimeoutError::Timeout) => say(stream, &Answer::Making)?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

/// The window's answer to the ask, or `None` when it didn't take it within `wait` and it was
/// withdrawn. One taken as the wait ends is answered at once (the window answers as it takes).
fn first_answer(asks: &Asks, heard: &Receiver<Answer>, wait: Duration) -> Option<Answer> {
    match heard.recv_timeout(wait) {
        Ok(answer) => Some(answer),
        Err(_) => {
            if asks.backup.waiting.lock().unwrap_or_else(PoisonError::into_inner).take().is_some() {
                return None;
            }
            // Taken: dropped unanswered only by a window that failed, which began nothing.
            heard.recv().ok().or(Some(Answer::Refused("MailCraft's window didn't answer".into())))
        }
    }
}

/// Write one answer to the asker.
fn say(stream: &UnixStream, answer: &Answer) -> std::io::Result<()> {
    use std::io::Write;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut writer = stream;
    writer.write_all(answer_line(answer).as_bytes())
}

impl Server {
    /// Each frame: the backup being made for an asker followed until it ends, and one asked
    /// for since begun with `backups` (or refused, with why).
    pub(crate) fn follow_backups(&self, backups: &mut impl Backups) {
        let mut following = self.following.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((tell, ours)) = &following.0
            && (ours.is_none() || backups.running() != *ours)
        {
            let report = backups.last().unwrap_or_else(|| BackupReport {
                error: Some(BackupFailure::Other { error: "the backup ended without saying how".into() }),
                ..BackupReport::default()
            });
            let _ = tell.send(Answer::Ended(Box::new(report)));
            following.0 = None;
        }
        let Some(Waiting { ask, tell }) = self.asks.backup.waiting.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        match backups.begin(&ask) {
            Ok(()) => {
                let _ = tell.send(Answer::Begun);
                following.0 = Some((tell, backups.running()));
            }
            Err(why) => {
                let _ = tell.send(Answer::Refused(why));
            }
        }
    }
}

#[cfg(test)]
mod tests;
