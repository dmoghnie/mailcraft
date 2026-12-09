//! A store whose own files PostgreSQL says are damaged (fork issue 79): with no backup beside it
//! to carry on from, a new, empty store is made beside it, and only once that's whole is the old
//! folder set aside (renamed, never deleted) and the new one put in its place, so agents can work
//! again and the window can say where the old one is. Nothing is set aside without PostgreSQL's
//! own word that its files are damaged ([`crate::Failed`], [`server_log`]): not a refusal
//! MailCraft names, not a failure of the computer's (permissions, memory, a lock, the disk), not
//! one of MailCraft's own schema, nor a store another server still has open. When the new store
//! doesn't open in its place, the folder is put back as it was.
use super::{CURRENT, Opened, SET_ASIDE, SET_ASIDE_MOST, path, restorable, sibling};
use crate::Failed;
use pglite::{Error, PGlite};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub(crate) mod server_log;

/// PostgreSQL's lock file in a data folder: the running server's process ID on its first line.
const SERVER_LOCK: &str = "postmaster.pid";
/// The most of the lock file read.
const SERVER_LOCK_MAX: u64 = 1024;
/// What the new store's folder, made beside the old one before that's set aside, is called
/// after: `agent-store-afresh-N`, N the number the old one is set aside under.
const AFRESH: &str = "-afresh-";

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
            let pid = said.lines().next().and_then(|line| line.trim().parse::<i32>().ok()).and_then(rustix::process::Pid::from_raw);
            match pid {
                // Another user's process with that number is running too.
                Some(pid) => !matches!(rustix::process::test_kill_process(pid), Err(rustix::io::Errno::SRCH)),
                None => false,
            }
        }
    }
}

/// Whether a backup beside `cluster` can be carried on from: then the window offers it, and
/// nothing is set aside.
fn backup_usable(cluster: &Path) -> bool {
    let Some(backup) = path(cluster) else { return false };
    let mut bytes = Vec::new();
    let read = std::fs::File::open(backup).and_then(|file| file.take(super::MAX_BYTES as u64 + 1).read_to_end(&mut bytes));
    read.is_ok() && restorable(&bytes)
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

/// A step of starting afresh, after which it may stop as a crash would (tests: what the next
/// start finds then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The new store is made beside the old one.
    Made,
    /// The old one is set aside too.
    SetAside,
}

fn stopped() -> Error {
    Error::Protocol("starting afresh stopped part way".into())
}

/// Make a new, empty store beside the damaged one in `cluster`; set that one aside, with its
/// backup that doesn't restore (which the new store's would replace); put the new one in its
/// place and open it.
pub(super) async fn start_afresh(cluster: &Path, executable: &Path) -> Result<(PGlite, Opened), Error> {
    start_afresh_until(cluster, executable, None).await
}

/// [`start_afresh`], stopping after `stop`. A crash part way leaves the store's folder as it was,
/// or, once it's set aside, the new store whole beside it, which the next start puts in its
/// place ([`finish_unfinished`]). A new store never stands in its place before it's whole.
async fn start_afresh_until(cluster: &Path, executable: &Path, stop: Option<Step>) -> Result<(PGlite, Opened), Error> {
    remove_unfinished(cluster)?;
    let (aside, made) = free_names(cluster)?;
    make_empty(&made, executable).await?;
    if stop == Some(Step::Made) {
        return Err(stopped());
    }
    // Never over a folder that came since: a rename would replace an empty one.
    let set_aside =
        if std::fs::symlink_metadata(&aside).is_ok() { Err(io::ErrorKind::AlreadyExists.into()) } else { std::fs::rename(cluster, &aside) };
    if let Err(error) = set_aside {
        remove_made(&made);
        return Err(error.into());
    }
    if stop == Some(Step::SetAside) {
        return Err(stopped());
    }
    put_in_place(cluster, executable, &aside, &made).await
}

/// A start that stopped after setting the store in `cluster` aside, before the new one made
/// beside it took its place: that's finished now (`None` when there's nothing to finish).
pub(super) async fn finish_unfinished(cluster: &Path, executable: &Path) -> Option<Result<(PGlite, Opened), Error>> {
    if std::fs::symlink_metadata(cluster).is_ok() {
        return None;
    }
    let (aside, made) = unfinished(cluster)?;
    Some(put_in_place(cluster, executable, &aside, &made).await)
}

/// The first number free for both names beside `cluster`: where it's set aside, and where the
/// new store is made.
fn free_names(cluster: &Path) -> io::Result<(PathBuf, PathBuf)> {
    for n in 1..=SET_ASIDE_MOST {
        let aside = sibling(cluster, &format!("{SET_ASIDE}{n}"))?;
        let made = sibling(cluster, &format!("{AFRESH}{n}"))?;
        if std::fs::symlink_metadata(&aside).is_err() && std::fs::symlink_metadata(&made).is_err() {
            return Ok((aside, made));
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// The number in a folder's `name` beside `cluster` that's a new store made for it.
fn made_number(cluster: &Path, name: &str) -> Option<u32> {
    let store = cluster.file_name()?.to_string_lossy();
    name.strip_prefix(store.as_ref())?.strip_prefix(AFRESH)?.parse().ok()
}

/// A new store beside `cluster`, made whole, whose old one was set aside: where that is, and the
/// new one's folder.
fn unfinished(cluster: &Path) -> Option<(PathBuf, PathBuf)> {
    let entries = std::fs::read_dir(cluster.parent()?).ok()?;
    entries.filter_map(Result::ok).find_map(|entry| {
        let n = made_number(cluster, &entry.file_name().to_string_lossy())?;
        let aside = sibling(cluster, &format!("{SET_ASIDE}{n}")).ok()?;
        (aside.join("PG_VERSION").is_file() && entry.path().join("PG_VERSION").is_file()).then(|| (aside, entry.path()))
    })
}

/// New stores beside `cluster` that a start which stopped part way made, while its store is still
/// there: never more than an empty store.
fn remove_unfinished(cluster: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(cluster.parent().ok_or(io::ErrorKind::InvalidInput)?)? {
        let entry = entry?;
        if made_number(cluster, &entry.file_name().to_string_lossy()).is_some() {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// A new, empty store in `made`, closed; nothing there when that fails.
async fn make_empty(made: &Path, executable: &Path) -> Result<(), Error> {
    let opened = async { crate::open_desktop(made, executable).await?.close().await }.await;
    if opened.is_err() {
        remove_made(made);
    }
    opened
}

fn remove_made(made: &Path) {
    if std::fs::symlink_metadata(made).is_ok() && std::fs::remove_dir_all(made).is_err() {
        eprintln!("agent store: a new store made beside it couldn't be removed");
    }
}

/// Put the new store in `made` in the place of the one set aside at `aside`, the backup beside it
/// (which doesn't restore) kept with that, and open it. When it doesn't open, the failure wasn't
/// the old folder's: everything is put back as it was.
async fn put_in_place(cluster: &Path, executable: &Path, aside: &Path, made: &Path) -> Result<(PGlite, Opened), Error> {
    if let Err(error) = keep_backup(cluster, aside).and_then(|()| std::fs::rename(made, cluster)) {
        remove_made(made);
        put_back(cluster, aside);
        return Err(error.into());
    }
    match crate::open_desktop(cluster, executable).await {
        Ok(db) => {
            eprintln!("agent store: its files are damaged; they are set aside and a new store opened");
            Ok((db, Opened::Afresh { aside: aside.to_path_buf() }))
        }
        Err(error) => {
            put_back(cluster, aside);
            Err(error)
        }
    }
}

/// The backup beside `cluster`, which doesn't restore, set aside in `aside` with its store.
fn keep_backup(cluster: &Path, aside: &Path) -> io::Result<()> {
    let kept = aside.join(CURRENT);
    match path(cluster).filter(|backup| backup.is_file()) {
        Some(backup) if std::fs::symlink_metadata(&kept).is_err() => std::fs::rename(backup, kept),
        _ => Ok(()),
    }
}

/// Undo [`put_in_place`]: the new folder goes, the one set aside takes its place again, and the
/// backup set aside in it goes back beside it.
fn put_back(cluster: &Path, aside: &Path) {
    // Only the new store can be there: the old one is `aside`.
    if std::fs::symlink_metadata(cluster).is_ok() && std::fs::remove_dir_all(cluster).is_err() {
        eprintln!("agent store: a new store that didn't open couldn't be removed");
        return;
    }
    if std::fs::rename(aside, cluster).is_err() {
        eprintln!("agent store: its folder set aside couldn't be put back");
        return;
    }
    let kept = cluster.join(CURRENT);
    if let Some(backup) = path(cluster)
        && kept.is_file()
        && std::fs::symlink_metadata(&backup).is_err()
        && std::fs::rename(kept, backup).is_err()
    {
        eprintln!("agent store: its backup set aside couldn't be put back");
    }
}

#[cfg(test)]
mod tests;
