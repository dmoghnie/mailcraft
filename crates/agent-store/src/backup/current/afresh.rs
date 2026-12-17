//! A store whose own files PostgreSQL says are damaged (fork issue 79): with no backup beside it
//! to carry on from, a new, empty store is made beside it, and only once that's whole is the old
//! folder set aside (renamed, never deleted) and the new one put in its place, so agents can work
//! again and the window can say where the old one is. Nothing is set aside without PostgreSQL's
//! own word that its files are damaged ([`crate::Failed`], [`server_log`]), or a folder missing
//! the files every store has ([`incomplete`]): not a refusal MailCraft names, not a failure of
//! the computer's (permissions, memory, a lock, the disk), not one of MailCraft's own schema, nor
//! a store another server still has open. When the new store doesn't open in its place, the
//! folder is put back as it was.
//!
//! Every step is in a record beside the store ([`journal`]) before its first rename, and each
//! step is renames only ([`swap`]), so a start cut short anywhere is finished, or undone, by the
//! next one from the record; and the record keeps the folder set aside owed its notice until the
//! window says it showed it ([`acknowledge`]).
use super::{Opened, SET_ASIDE_MOST, path, restorable};
use crate::Failed;
use journal::{Journal, Step, Swap};
use pglite::{Error, PGlite};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use swap::Outcome;

mod journal;
pub(crate) mod server_log;
mod swap;

/// PostgreSQL's lock file in a data folder: the running server's process ID on its first line.
const SERVER_LOCK: &str = "postmaster.pid";
/// The most of the lock file read.
const SERVER_LOCK_MAX: u64 = 1024;
/// How often a server still running in the store's folder is looked at, waiting for it to end.
const SERVER_LOOK_EVERY: Duration = Duration::from_millis(100);

/// Whether a PostgreSQL server may still have the store in `cluster` open: its lock file names a
/// process that is running. PostgreSQL itself refuses such a folder, which must never be moved
/// from under it.
fn server_running(cluster: &Path) -> bool {
    let mut said = String::new();
    let read = std::fs::File::open(cluster.join(SERVER_LOCK)).and_then(|file| file.take(SERVER_LOCK_MAX).read_to_string(&mut said));
    match read {
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        // Unreadable: it may be running.
        Err(_) => true,
        Ok(_) => {
            let pid = lock_pid(&said).and_then(rustix::process::Pid::from_raw);
            match pid {
                // Another user's process with that number is running too.
                Some(pid) => !matches!(rustix::process::test_kill_process(pid), Err(rustix::io::Errno::SRCH)),
                None => false,
            }
        }
    }
}

/// Wait, `within` at most, for a PostgreSQL server that still has the store in `cluster` open to
/// end: whether none has it open now. Another MailCraft's store may still be closing (taking its
/// last backup): work in the background, letting the data folder go to the window, waits for its
/// store only so long and leaves it to end by itself.
pub(crate) fn wait_for_server_to_end(cluster: &Path, within: Duration) -> bool {
    let until = Instant::now().checked_add(within);
    while server_running(cluster) {
        if until.is_none_or(|until| Instant::now() >= until) {
            return false;
        }
        std::thread::sleep(SERVER_LOOK_EVERY);
    }
    true
}

/// The process a lock file names, from its first line. A standalone backend (initdb's) writes
/// its number negated: the process is the same, and asking about the negative number would ask
/// about a process group, and panic in a debug build (rustix's `Pid::from_raw`). None for 0 or
/// anything else.
fn lock_pid(said: &str) -> Option<i32> {
    said.lines().next().and_then(|line| line.trim().parse::<i32>().ok()).and_then(|n| n.checked_abs()).filter(|n| *n > 0)
}

/// Whether a backup beside `cluster` can be carried on from: then the window offers it, and
/// nothing is set aside.
fn backup_usable(cluster: &Path) -> bool {
    let Some(backup) = path(cluster) else { return false };
    let mut bytes = Vec::new();
    let read = std::fs::File::open(backup).and_then(|file| file.take(super::MAX_BYTES as u64 + 1).read_to_end(&mut bytes));
    read.is_ok() && restorable(&bytes)
}

/// Whether the folder `cluster`, which says it's a store (its `PG_VERSION`), is missing what
/// every store has: its control file, or the folder that holds it, as a store whose first
/// making was cut short (PostgreSQL's `initdb` writes `PG_VERSION` first, and the store is then
/// never made again). Only their absence counts: one that can't be looked at (permissions) never
/// does.
pub(crate) fn incomplete(cluster: &Path) -> bool {
    let absent = |path: &Path| matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound);
    cluster.join("PG_VERSION").is_file() && (absent(&cluster.join("global")) || absent(&cluster.join("global").join("pg_control")))
}

/// Whether the store in `cluster`, which failed to open as `failed` says, is to be set aside and
/// a new one opened in its place.
pub(super) fn to_set_aside(cluster: &Path, failed: &Failed) -> bool {
    failed.damaged
        && crate::refusal(&failed.error).is_none()
        && cluster.join("PG_VERSION").is_file()
        && !server_running(cluster)
        && !backup_usable(cluster)
}

/// Where starting afresh may stop as a crash would (tests: what the next start finds then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// The new store is made beside the old one; the record says it's being made.
    Made,
    /// The record says the swap is on; nothing is renamed yet.
    Recorded,
    /// The new store is in the old one's place, which is set aside; it isn't opened yet.
    InPlace,
}

fn stopped() -> Error {
    Error::Protocol("starting afresh stopped part way".into())
}

fn unfinished() -> Error {
    Error::Protocol("an agent store started afresh before isn't finished".into())
}

/// Make a new, empty store beside the damaged one in `cluster`; set that one aside, with its
/// backup that doesn't restore (which the new store's would replace); put the new one in its
/// place and open it.
pub(super) async fn start_afresh(cluster: &Path, executable: &Path) -> Result<(PGlite, Opened), Error> {
    start_afresh_until(cluster, executable, None).await
}

async fn start_afresh_until(cluster: &Path, executable: &Path, stop: Option<Stop>) -> Result<(PGlite, Opened), Error> {
    let before = journal::read(cluster)?;
    if before.swap.is_some() {
        return Err(unfinished());
    }
    let old = journal::identity(cluster)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let n = free_number(cluster)?;
    let made = journal::made(cluster, n)?;
    let making = Swap { step: Step::Making, n, old, new: None };
    journal::write(cluster, &Journal { swap: Some(making), ..before.clone() })?;
    let new = match make_empty(&made, executable).await {
        Ok(new) => new,
        Err(error) => {
            // Made in part: it's the record's own, so it goes, and then the record.
            let removed = journal::identity(&made).and_then(|new| swap::remove_made(&made, new));
            if removed.and_then(|()| journal::write(cluster, &before)).is_err() {
                eprintln!("agent store: a new store made beside it couldn't be removed");
            }
            return Err(error);
        }
    };
    if stop == Some(Stop::Made) {
        return Err(stopped());
    }
    let swapping = Swap { step: Step::Swapping, new: Some(new), ..making };
    if let Err(error) = journal::write(cluster, &Journal { swap: Some(swapping), ..before.clone() }) {
        // Still being made, as the record says: the next start removes it.
        return Err(error.into());
    }
    if stop == Some(Stop::Recorded) {
        return Err(stopped());
    }
    finish_swap(cluster, executable, before, swapping, stop).await.unwrap_or_else(|| Err(stopped()))
}

/// What the record beside `cluster` says is under way, finished or undone: `None` when there's
/// nothing to finish, or it's undone and the store is to open as it is.
pub(super) async fn finish_unfinished(cluster: &Path, executable: &Path) -> Option<Result<(PGlite, Opened), Error>> {
    let journal = match journal::read(cluster) {
        Ok(journal) => journal,
        Err(_) => {
            // Nothing is moved on its word, nor started afresh while it's there.
            eprintln!("agent store: the record of starting it afresh can't be read");
            return None;
        }
    };
    // Copied with its folders: the copies it owes are written down before any other folder (a
    // carry-on's) can take a name one of them no longer has. At home, those gone are forgotten.
    let journal = forget_gone(cluster, journal);
    let swap = journal.swap?;
    let before = Journal { swap: None, ..journal };
    match swap.step {
        Step::Making => {
            // Only the new store's being made: it goes, the store as it was stays.
            let made = journal::made(cluster, swap.n).ok()?;
            let ours = journal::identity(cluster).is_ok_and(|old| old == Some(swap.old));
            let removed = if ours && made.exists() { std::fs::remove_dir_all(&made) } else { Ok(()) };
            if removed.and_then(|()| journal::write(cluster, &before)).is_err() {
                eprintln!("agent store: a new store made beside it couldn't be removed");
            }
            None
        }
        Step::Swapping => finish_swap(cluster, executable, before, swap, None).await,
        Step::PuttingBack => match swap::back(cluster, &swap) {
            Ok(outcome) => {
                settle(cluster, before, &swap, outcome);
                None
            }
            Err(error) => Some(Err(error.into())),
        },
    }
}

/// The record `journal`, read beside `cluster`, with the folders it owes that are gone from
/// their names forgotten, written down when that or its being a copy changed it. Kept, one
/// would stay owed with no folder, and a later copy of the data folder take whatever folder
/// then has its name (a carry-on's) for its copy. In a copy, what it owes is already the copies
/// there as it was read.
fn forget_gone(cluster: &Path, journal: Journal) -> Journal {
    let copied = journal.copied(cluster);
    let kept = journal.owed.iter().copied().filter(|owed| !journal::gone(cluster, owed)).collect::<Vec<_>>();
    let forgot = kept.len() != journal.owed.len();
    let journal = Journal { owed: kept, ..journal };
    if (copied || forgot) && journal::write(cluster, &journal).is_err() {
        eprintln!("agent store: the record of starting it afresh couldn't be written");
    }
    journal
}

/// The record after `outcome` of the swap `swap`, from what it was `before` that swap: nothing
/// under way, and the folder set aside owed its notice while it's there.
fn settle(cluster: &Path, before: Journal, swap: &Swap, outcome: Outcome) {
    let after = match outcome {
        Outcome::Done => before,
        // Copies of its folders: the one set aside under its number still holds the old store.
        Outcome::NotOurs => match swap::leave(cluster, swap) {
            Ok(Some(folder)) => before.done(swap.n, folder),
            Ok(None) => before,
            Err(_) => {
                // The record stays as it is, for the next start to go on from.
                eprintln!("agent store: a folder set aside for a new store couldn't be noted");
                return;
            }
        },
        Outcome::Displaced => {
            let made = journal::made(cluster, swap.n);
            if made.and_then(|made| swap::remove_made(&made, swap.new)).is_err() {
                eprintln!("agent store: a new store made beside it couldn't be removed");
            }
            before.done(swap.n, swap.old)
        }
    };
    if journal::write(cluster, &after).is_err() {
        eprintln!("agent store: the record of starting it afresh couldn't be written");
    }
}

/// The swap `swap` on, then the new store opened in its place; put back when it doesn't open.
/// `None`: the folders aren't the record's, and the store is to open as it is.
async fn finish_swap(cluster: &Path, executable: &Path, before: Journal, swap: Swap, stop: Option<Stop>) -> Option<Result<(PGlite, Opened), Error>> {
    match swap::on(cluster, &swap) {
        Ok(Outcome::Done) => {}
        Ok(outcome) => {
            settle(cluster, before, &swap, outcome);
            return None;
        }
        Err(error) => return Some(Err(put_back(cluster, before, swap, error.into()))),
    }
    if stop == Some(Stop::InPlace) {
        return Some(Err(stopped()));
    }
    let aside = match journal::aside(cluster, swap.n) {
        Ok(aside) => aside,
        Err(error) => return Some(Err(error.into())),
    };
    match crate::open_desktop(cluster, executable).await {
        Ok(db) => {
            // Owed its notice from now until the window says it showed it. Not recorded, it's
            // not opened: the next start, finding the swap still on, opens it then.
            if let Err(error) = journal::write(cluster, &before.done(swap.n, swap.old)) {
                let _ = db.close().await;
                return Some(Err(error.into()));
            }
            eprintln!("agent store: its files are damaged; they are set aside and a new store opened");
            Some(Ok((db, Opened::Afresh { aside })))
        }
        Err(error) => Some(Err(put_back(cluster, before, swap, error))),
    }
}

/// Undo the swap `swap`, which failed with `error`: the old store back in its place, with its
/// backup beside it. Cut short, the record says so, and the next start goes on with it.
fn put_back(cluster: &Path, before: Journal, swap: Swap, error: Error) -> Error {
    let back = Swap { step: Step::PuttingBack, ..swap };
    match journal::write(cluster, &Journal { swap: Some(back), ..before.clone() }).and_then(|()| swap::back(cluster, &back)) {
        Ok(outcome) => settle(cluster, before, &back, outcome),
        Err(_) => eprintln!("agent store: its folder set aside couldn't be put back yet"),
    }
    error
}

/// The first number free for both names beside `cluster`: where it's set aside, and where the
/// new store is made.
fn free_number(cluster: &Path) -> io::Result<u32> {
    for n in 1..=SET_ASIDE_MOST {
        if journal::identity(&journal::aside(cluster, n)?)?.is_none() && journal::identity(&journal::made(cluster, n)?)?.is_none() {
            return Ok(n);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A new, empty store in `made`, closed: its identity on the disk.
async fn make_empty(made: &Path, executable: &Path) -> Result<u64, Error> {
    crate::open_desktop(made, executable).await?.close().await?;
    Ok(journal::identity(made)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?)
}

/// Whether the record beside `cluster` says a start afresh is under way: then nothing else is
/// set aside there. One that can't be read moves nothing itself, so it doesn't stop the person
/// carrying on from a backup.
pub(super) fn under_way(cluster: &Path) -> bool {
    journal::read(cluster).is_ok_and(|journal| journal.swap.is_some())
}

/// Before a carry-on sets the store in `cluster` aside under the first free name: the folders
/// owed their notice that are gone from theirs are forgotten, so that name is never taken, in a
/// later copy, for one of them.
pub(super) fn forget_gone_before_carrying_on(cluster: &Path) {
    if let Ok(journal) = journal::read(cluster) {
        forget_gone(cluster, journal);
    }
}

/// The folders set aside beside `cluster`, oldest first, whose notice the window hasn't said it
/// showed, while they're there: the very folders, never another under a name one had.
pub(crate) fn owed(cluster: &Path) -> Vec<PathBuf> {
    let owed = journal::read(cluster).map(|journal| journal.owed).unwrap_or_default();
    owed.iter().filter_map(|owed| journal::holds(cluster, owed)).collect()
}

/// The window showed the notices of the folders `shown` (as their names were sent to it): they're
/// no longer owed, nor are any that are gone.
pub(crate) fn acknowledge(cluster: &Path, shown: &[PathBuf]) -> io::Result<()> {
    let mut journal = journal::read(cluster)?;
    let was_shown = |aside: &Path| shown.iter().any(|folder| folder.to_string_lossy() == aside.to_string_lossy());
    let still = |owed: &journal::Owed| journal::holds(cluster, owed).is_some_and(|aside| !was_shown(&aside));
    journal.owed.retain(still);
    journal::write(cluster, &journal)
}

#[cfg(test)]
mod tests;
