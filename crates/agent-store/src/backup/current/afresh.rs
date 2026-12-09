//! A store whose own files don't open, for no reason MailCraft names (fork issue 79): with no
//! backup beside it to carry on from, its folder is set aside (renamed, never deleted) and a new,
//! empty store opens in its place, so agents can work again and the window can say where the old
//! one is. A refusal MailCraft names (a newer MailCraft's store, another processor's, another
//! PostgreSQL's, a step that failed) is never set aside, nor a store another server still has
//! open, nor one that failed for the computer's sake (the disk full, the runtime missing): when a
//! new store doesn't open there either, the folder is put back as it was.
use super::{CURRENT, Opened, path, restorable, set_aside};
use pglite::{Error, PGlite};
use std::io::{self, Read};
use std::path::Path;

/// PostgreSQL's lock file in a data folder: the running server's process ID on its first line.
const SERVER_LOCK: &str = "postmaster.pid";
/// The most of the lock file read.
const SERVER_LOCK_MAX: u64 = 1024;

/// Whether the failure `error` to open a store's own files may be those files' damage: neither a
/// refusal MailCraft names nor a failure of the computer's (its files, its memory, a server
/// still starting).
fn may_be_damage(error: &Error) -> bool {
    if crate::refusal(error).is_some() {
        return false;
    }
    match error {
        // The server ran and stopped as it read the folder (its control file, say).
        Error::PostmasterStart(said) if said.starts_with("postmaster exited during startup") => true,
        // The server ran, but a connection to it ended as it read its catalogue, or was turned
        // away for another reason than starting up or running short.
        Error::PostmasterStart(said) => said.strip_prefix("postmaster never became ready: ").is_some_and(|why| {
            why == "failed to fill whole buffer"
                || (why.starts_with("server rejected connection") && !why.contains("\0C57") && !why.contains("\0C53"))
        }),
        // A table that doesn't read, as the store opens (`XX001`: a page damaged).
        Error::Database { sqlstate, .. } => !["08", "53", "57"].iter().any(|class| sqlstate.starts_with(class)),
        Error::Boot(said) => said != "runtime extraction race lost and target invalid",
        Error::Protocol(_) => true,
        // The computer's files, or the connections, not the store's.
        _ => false,
    }
}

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

/// Whether the store in `cluster`, which failed to open with `error`, is to be set aside and a new
/// one opened in its place.
pub(super) fn to_set_aside(cluster: &Path, error: &Error) -> bool {
    may_be_damage(error) && cluster.join("PG_VERSION").is_file() && !server_running(cluster) && !backup_usable(cluster)
}

/// Set the store in `cluster` aside, and its backup that doesn't restore with it (which the new
/// store's would replace), then open a new, empty store in its place. When that doesn't open
/// either, the failure wasn't the folder's: everything is put back as it was.
pub(super) async fn start_afresh(cluster: &Path, executable: &Path) -> Result<(PGlite, Opened), Error> {
    let aside = set_aside(cluster)?;
    let backup = path(cluster).filter(|backup| backup.is_file());
    let kept_backup = aside.join(CURRENT);
    if let Some(backup) = &backup
        && let Err(error) = std::fs::rename(backup, &kept_backup)
    {
        put_back(cluster, &aside, None);
        return Err(error.into());
    }
    match crate::open_desktop(cluster, executable).await {
        Ok(db) => {
            eprintln!("agent store: its files didn't open; they are set aside and a new store opened");
            Ok((db, Opened::Afresh { aside }))
        }
        Err(error) => {
            put_back(cluster, &aside, backup.as_deref());
            Err(error)
        }
    }
}

/// Undo [`start_afresh`]: the new folder goes, the one set aside takes its place again, and the
/// backup set aside in it goes back to `backup`, beside it.
fn put_back(cluster: &Path, aside: &Path, backup: Option<&Path>) {
    // Only the folder just made is there: the store's own is `aside`.
    if std::fs::symlink_metadata(cluster).is_ok() && std::fs::remove_dir_all(cluster).is_err() {
        eprintln!("agent store: a new store that didn't open couldn't be removed");
        return;
    }
    if std::fs::rename(aside, cluster).is_err() {
        eprintln!("agent store: its folder set aside couldn't be put back");
        return;
    }
    if let Some(backup) = backup
        && std::fs::rename(cluster.join(CURRENT), backup).is_err()
    {
        eprintln!("agent store: its backup set aside couldn't be put back");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_failure_reading_the_stores_own_files_may_be_damage() {
        let damage = [
            Error::PostmasterStart("postmaster exited during startup: exit status: 1".into()),
            Error::PostmasterStart("postmaster never became ready: failed to fill whole buffer".into()),
            Error::Database { sqlstate: "XX001".into(), message: "invalid page".into(), detail: None, hint: None },
        ];
        assert!(damage.iter().all(may_be_damage));
        let not = [
            Error::Boot("unsupported agent store schema version".into()),
            Error::Boot("agent store requires a PostgreSQL 17 data folder".into()),
            Error::PostmasterStart("postmaster never became ready: No such file or directory (os error 2)".into()),
            Error::PostmasterStart("postmaster never became ready: server rejected connection: E\0SFATAL\0C57P03\0Mstarting up\0".into()),
            Error::PostmasterStart("socket path too long: /tmp/x".into()),
            Error::Database { sqlstate: "53100".into(), message: "disk full".into(), detail: None, hint: None },
            Error::Io(io::ErrorKind::StorageFull.into()),
            Error::PoolExhausted,
        ];
        assert!(!not.iter().any(may_be_damage));
    }

    /// A new store that doesn't open either: the folder set aside, and its backup, are back.
    #[test]
    fn putting_back_leaves_the_folder_and_its_backup_as_they_were() -> io::Result<()> {
        let parent = tempfile::tempdir()?;
        let cluster = parent.path().join("agent-store");
        std::fs::create_dir(&cluster)?;
        std::fs::write(cluster.join("PG_VERSION"), "17\n")?;
        let backup = parent.path().join(CURRENT);
        std::fs::write(&backup, "kept")?;
        let aside = set_aside(&cluster)?;
        std::fs::rename(&backup, aside.join(CURRENT))?;
        // What a new store that failed left.
        std::fs::create_dir_all(cluster.join("base"))?;
        put_back(&cluster, &aside, Some(&backup));
        assert_eq!(std::fs::read_to_string(cluster.join("PG_VERSION"))?, "17\n");
        assert!(!cluster.join("base").exists(), "the new store is gone");
        assert!(!cluster.join(CURRENT).exists());
        assert_eq!(std::fs::read_to_string(&backup)?, "kept");
        assert!(!aside.exists());
        Ok(())
    }

    #[test]
    fn a_folder_a_running_server_has_open_is_never_moved() -> io::Result<()> {
        let cluster = tempfile::tempdir()?;
        assert!(!server_running(cluster.path()), "no lock file");
        std::fs::write(cluster.path().join(SERVER_LOCK), format!("{}\n/somewhere\n", std::process::id()))?;
        assert!(server_running(cluster.path()), "this process is running");
        // A process ID no process has (above the largest any system gives).
        std::fs::write(cluster.path().join(SERVER_LOCK), "2147483646\n")?;
        assert!(!server_running(cluster.path()), "a stale lock file");
        Ok(())
    }
}
