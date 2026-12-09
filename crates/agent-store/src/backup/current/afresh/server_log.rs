//! What PostgreSQL itself said as a server this process started stopped. pglite tells only how
//! the process ended ("exit status: 1", a signal), or, for a connection the server turned away as
//! it read the store, that the connection ended ("failed to fill whole buffer"), the server's
//! answer and its SQLSTATE lost. PostgreSQL's reason is in its own log, which pglite writes
//! beside the server's socket folder, as `pgl-<this process>-<n>.log` in the folder it keeps
//! sockets in, and never reads; MailCraft has each of its lines begin with the SQLSTATE
//! ([`LOG_LINE_PREFIX`]). Only a line that names damage to the store's files counts; one about
//! the computer (permissions, memory, room, a lock) never does.
use crate::Failed;
use pglite::Error;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What the server's log lines begin with: when, which process, and the SQLSTATE of what the
/// line says, kept there since the answer that carried it is lost.
pub(crate) const LOG_LINE_PREFIX: &str = "log_line_prefix=%m [%p] %e ";
/// The most of a log's end read: the server's last moments.
const TAIL: u64 = 64 << 10;
/// How much earlier than the server's start its log may say it was written: a file's times can
/// lag the clock.
const CLOCK_SLACK: Duration = Duration::from_secs(2);
/// PostgreSQL's SQLSTATEs for a damaged page (data_corrupted) and index (index_corrupted).
const DAMAGED: [&str; 2] = ["XX001", "XX002"];
/// What PostgreSQL says, stopping, of damage to a store's files: its control file, its
/// write-ahead log's checkpoint, a page, the end of a table, an index's page.
const DAMAGE: [&str; 6] = [
    "incorrect checksum in control file",
    "checkpoint record",
    "invalid page in block",
    "unexpected data beyond EOF",
    "references to invalid pages",
    "contains unexpected zero page",
];
/// What it says of the computer: then it's never taken as damage, whatever else it says.
const COMPUTER: [&str; 7] =
    ["Permission denied", "invalid permissions", "Operation not permitted", "out of memory", "No space left", "Too many open files", "lock file"];

/// `error`, from starting a server at `since` (no other one started here since) on the store in
/// `cluster`, with PostgreSQL's word on whether the store's files are damaged, or the folder's
/// that it lacks what every store has.
pub(crate) fn on_start(error: Error, since: SystemTime, cluster: &Path) -> Failed {
    let started = matches!(error, Error::PostmasterStart(_));
    // An unreadable log says nothing: the store is then left as it is.
    let logged = started && log_since(since).is_some_and(|log| names_damage(&log));
    let missing = started && super::incomplete(cluster);
    let failed = Failed::from(error);
    Failed { damaged: failed.damaged || logged || missing, ..failed }
}

/// The SQLSTATE at the start of a log `line`, before its level `tag`.
fn sqlstate<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
    let (prefix, _) = line.split_once(tag)?;
    let code = prefix.split_whitespace().next_back()?;
    (code.len() == 5 && code.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())).then_some(code)
}

/// Whether a log `line`, stopping, names damage to the store's files.
fn says_damaged(line: &str) -> bool {
    let state = sqlstate(line, "FATAL:").or_else(|| sqlstate(line, "PANIC:"));
    state.is_some_and(|state| DAMAGED.contains(&state))
        || DAMAGE.iter().any(|said| line.contains(said))
        || short_read(line)
        || bad_relation_map(line)
        || missing_relation_file(line)
}

/// Whether the log `log` says, stopping, that the store's files are damaged, and nothing of the
/// computer's.
fn names_damage(log: &str) -> bool {
    let stopping = log.lines().filter(|line| line.contains("FATAL:") || line.contains("PANIC:")).collect::<Vec<_>>();
    let computer = stopping.iter().any(|line| COMPUTER.iter().any(|said| line.contains(said)));
    !computer && stopping.iter().any(|line| says_damaged(line))
}

/// A file shorter than PostgreSQL wrote it: "could not read blocks … read only 0 of 8192 bytes",
/// "could not read file "global/pg_control": read 0 of 296".
fn short_read(line: &str) -> bool {
    (line.contains("could not read block") && line.contains(": read only ")) || (line.contains("could not read file") && line.contains("\": read "))
}

/// A database's relation map (`pg_filenode.map`) that doesn't read as PostgreSQL wrote it
/// (XX000): "relation mapping file "base/5/pg_filenode.map" contains invalid data", or "…
/// contains incorrect checksum".
fn bad_relation_map(line: &str) -> bool {
    line.contains("relation mapping file") && (line.contains("contains invalid data") || line.contains("contains incorrect checksum"))
}

/// A table's or a catalogue's file that isn't there (58P01): "could not open file "base/5/1259":
/// No such file or directory". Only the store's own files, which PostgreSQL names from inside
/// the folder: never its program's (`$libdir`), which a repaired runtime brings back.
fn missing_relation_file(line: &str) -> bool {
    (line.contains("could not open file \"base/") || line.contains("could not open file \"global/")) && line.contains("No such file or directory")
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
    /// As MailCraft has the server begin its lines: with the SQLSTATE.
    fn said(sqlstate: &str, line: &str) -> String {
        format!("{PREFIX}{sqlstate} {line}\n")
    }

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

    /// A connection turned away as the server read the store: its SQLSTATE, lost from the answer,
    /// is at the start of the line; a relation map or a catalogue's file that's damaged or gone.
    #[test]
    fn damage_found_as_a_connection_starts_counts() {
        let damaged = [
            said("XX002", "FATAL:  index \"pg_class_oid_index\" contains unexpected zero page at block 1"),
            said("XX002", "FATAL:  index \"pg_attribute_relid_attnum_index\" contains corrupted page at block 2"),
            said("XX001", "FATAL:  invalid page in block 4 of relation base/5/2662"),
            said("XX000", "FATAL:  relation mapping file \"base/5/pg_filenode.map\" contains invalid data"),
            said("XX000", "FATAL:  relation mapping file \"global/pg_filenode.map\" contains incorrect checksum"),
            said("58P01", "FATAL:  could not open file \"base/5/1259\": No such file or directory"),
        ];
        for log in damaged {
            assert!(names_damage(&log), "{log}");
        }
        let not = [
            said("XX000", "FATAL:  could not open shared memory segment"),
            said("58P01", "FATAL:  could not access file \"$libdir/vector\": No such file or directory"),
            said("57P03", "FATAL:  the database system is starting up"),
            said("53300", "FATAL:  sorry, too many clients already"),
            said("42501", "FATAL:  could not open file \"base/5/1259\": Permission denied"),
            said("XX002", "ERROR:  index \"agent_sessions_pkey\" contains corrupted page at block 1"),
            said("00000", "LOG:  database system is ready to accept connections"),
        ];
        for log in not {
            assert!(!names_damage(&log), "{log}");
        }
    }
}
