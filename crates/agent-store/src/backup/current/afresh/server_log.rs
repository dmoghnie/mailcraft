//! What PostgreSQL itself said as a server this process started stopped. pglite tells only how
//! the process ended ("exit status: 1", a signal); PostgreSQL's reason is in its own log, which
//! pglite writes beside the server's socket folder, as `pgl-<this process>-<n>.log` in the folder
//! it keeps sockets in, and never reads. Only a line that names damage to the store's files
//! counts; one about the computer (permissions, memory, room, a lock) never does.
use crate::Failed;
use pglite::Error;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// The most of a log's end read: the server's last moments.
const TAIL: u64 = 64 << 10;
/// How much earlier than the server's start its log may say it was written: a file's times can
/// lag the clock.
const CLOCK_SLACK: Duration = Duration::from_secs(2);
/// What PostgreSQL says, stopping, of damage to a store's files: its control file, its
/// write-ahead log's checkpoint, a page, the end of a table.
const DAMAGE: [&str; 5] =
    ["incorrect checksum in control file", "checkpoint record", "invalid page in block", "unexpected data beyond EOF", "references to invalid pages"];
/// What it says of the computer: then it's never taken as damage, whatever else it says.
const COMPUTER: [&str; 7] =
    ["Permission denied", "invalid permissions", "Operation not permitted", "out of memory", "No space left", "Too many open files", "lock file"];

/// `error`, from starting a server at `since` (no other one started here since), with
/// PostgreSQL's word on whether the store's files are damaged.
pub(crate) fn on_start(error: Error, since: SystemTime) -> Failed {
    // An unreadable log says nothing: the store is then left as it is.
    let logged = matches!(error, Error::PostmasterStart(_)) && log_since(since).is_some_and(|log| names_damage(&log));
    let failed = Failed::from(error);
    Failed { damaged: failed.damaged || logged, ..failed }
}

/// Whether the log `log` says, stopping, that the store's files are damaged, and nothing of the
/// computer's.
fn names_damage(log: &str) -> bool {
    let stopping = log.lines().filter(|line| line.contains("FATAL:") || line.contains("PANIC:")).collect::<Vec<_>>();
    let computer = stopping.iter().any(|line| COMPUTER.iter().any(|said| line.contains(said)));
    !computer && stopping.iter().any(|line| DAMAGE.iter().any(|said| line.contains(said)) || short_read(line))
}

/// A file shorter than PostgreSQL wrote it: "could not read blocks … read only 0 of 8192 bytes",
/// "could not read file "global/pg_control": read 0 of 296".
fn short_read(line: &str) -> bool {
    (line.contains("could not read block") && line.contains(": read only ")) || (line.contains("could not read file") && line.contains("\": read "))
}

/// The folder pglite keeps its servers' sockets and logs in, as its `Engine::ram_backed_dir`:
/// `/dev/shm` on Linux when it can be written, else the temporary folder.
fn sockets_folder() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        let shm = std::path::Path::new("/dev/shm");
        if shm.is_dir() && shm.metadata().is_ok_and(|meta| !meta.permissions().readonly()) {
            return shm.to_path_buf();
        }
    }
    std::env::temp_dir()
}

/// The end of the log of the last server this process started, written since `since`.
fn log_since(since: SystemTime) -> Option<String> {
    let prefix = format!("pgl-{}-", std::process::id());
    let not_before = since.checked_sub(CLOCK_SLACK).unwrap_or(since);
    let (_, newest) = std::fs::read_dir(sockets_folder())
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let n = entry.file_name().to_str()?.strip_prefix(&prefix)?.strip_suffix(".log")?.parse::<u64>().ok()?;
            let written = entry.metadata().ok()?.modified().ok()?;
            (written >= not_before).then(|| (n, entry.path()))
        })
        .max_by_key(|(n, _)| *n)?;
    let mut file = std::fs::File::open(newest).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "2026-12-09 11:13:21.308 UTC [17327] ";

    #[test]
    fn only_a_line_naming_damage_to_the_files_counts() {
        let damaged = [
            "FATAL:  incorrect checksum in control file",
            "PANIC:  could not locate a valid checkpoint record at 0/1660000",
            "PANIC:  could not read file \"global/pg_control\": read 0 of 296",
            "FATAL:  could not read blocks 0..0 in file \"base/5/1259\": read only 0 of 8192 bytes",
            "FATAL:  invalid page in block 0 of relation base/5/1259",
        ];
        for line in damaged {
            assert!(names_damage(&format!("{PREFIX}LOG:  starting PostgreSQL 17.5\n{PREFIX}{line}\n")), "{line}");
        }
        let not = [
            // Another build's files, a busy server, the computer's.
            "FATAL:  database files are incompatible with server",
            "FATAL:  the database system is starting up",
            "FATAL:  data directory \"/x/agent-store\" has invalid permissions",
            "PANIC:  could not open file \"global/pg_control\": Permission denied",
            "FATAL:  could not read blocks 0..0 in file \"base/5/1259\": Permission denied",
            "FATAL:  lock file \"postmaster.pid\" already exists",
            "FATAL:  could not create shared memory segment: Cannot allocate memory",
            // Damage only as a statement logged, not said stopping.
            "ERROR:  invalid page in block 0 of relation base/5/16384",
        ];
        for line in not {
            assert!(!names_damage(&format!("{PREFIX}{line}\n")), "{line}");
        }
        let both = format!("{PREFIX}PANIC:  invalid page in block 1 of relation base/5/1259\n{PREFIX}FATAL:  out of memory\n");
        assert!(!names_damage(&both), "the computer's, too: never taken");
    }
}
