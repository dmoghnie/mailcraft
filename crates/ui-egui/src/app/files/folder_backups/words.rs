//! What the window says of backups: why one wasn't made, what to know about what's in one, the
//! last one made, the one being made, and the schedule.

use mailcraft_engine::BackingUp;
use mailcraft_engine::model::dates;
use mailcraft_engine::model::job::{BackupFailure, BackupNote, BackupPhase};

use super::Status;
use crate::*;

/// Why a backup wasn't made, as a sentence that says what to do.
pub(crate) fn failure_words(f: &BackupFailure) -> String {
    match f {
        BackupFailure::FolderMissing { .. } => tl!("The backup folder isn't there. Is its drive connected?").into(),
        BackupFailure::InsideDataFolder => tl!("The backup folder is inside MailCraft's data folder. Choose another.").into(),
        BackupFailure::NoRoom { needs, free } => tf!(
            "There isn't room for it: it needs {needs}, and {free} is free. Keep fewer backups, or choose another drive.",
            needs = widgets::human_bytes(*needs),
            free = widgets::human_bytes(*free)
        ),
        BackupFailure::NotPermitted { .. } => {
            tl!("MailCraft isn't allowed to write there. Allow it in the system's settings, or choose another folder.").into()
        }
        BackupFailure::KeptChanging { .. } | BackupFailure::TooMuchWritten { .. } | BackupFailure::Busy { .. } => {
            tl!("MailCraft's files were too busy to copy. It's tried again later.").into()
        }
        BackupFailure::Disk { path, error } => tf!("Couldn't write {path}: {error}", path = path, error = i18n::error(error)),
        BackupFailure::Unsupported => tl!("Backups of a data folder aren't made here.").into(),
        BackupFailure::NoPassword => {
            tl!("The password backups are locked with isn't kept on this computer any more. Set it again in Options › Data files.").into()
        }
        BackupFailure::Other { error } => tf!("The backup wasn't made: {error}", error = i18n::error(error)),
    }
}

/// [`failure_words`] for the bar over the panes: the same each time it fails the same way (its
/// numbers, and a path in that try's own dated folder, which change from one try to the next,
/// left out), so put away it stays away.
pub(crate) fn failure_short(f: &BackupFailure) -> String {
    match f {
        BackupFailure::NoRoom { .. } => tl!("There isn't room for it on the backup drive").into(),
        BackupFailure::Disk { error, .. } => tf!("A file couldn't be read or written: {error}", error = i18n::error(error)),
        other => failure_words(other),
    }
}

/// Something to know about what's in a backup.
pub(crate) fn note_words(n: &BackupNote) -> String {
    match n {
        BackupNote::UnmarkedStore => tl!("The agents' store isn't in it: on Windows, MailCraft can't back it up yet").into(),
        BackupNote::StoreAsFiles => tl!("The agents' store is in it as its database files").into(),
        BackupNote::StoreBackupBehind => {
            tl!("The agents' store isn't in it: its own backup couldn't be brought up to date. Quit MailCraft and back up again.").into()
        }
        BackupNote::StoreBackupNotYet => tl!("The agents' store isn't in it yet: back up again in five minutes").into(),
        BackupNote::DamagedCopiedWhole(file) => tf!("{file} has damaged mail in it, so it was copied as it is", file = file),
        BackupNote::AccountGone(file) => tf!("{file} isn't in it: its account was removed meanwhile", file = file),
        BackupNote::KeptElsewhere(file) => {
            tf!("{file} isn't in it: it's kept outside MailCraft's data files' folder. Back it up yourself.", file = file)
        }
    }
}

/// Why the last backup wasn't made, when it wasn't: as it ended in this session, or (MailCraft
/// started since) only that it failed, where the schedule tries it again.
pub(crate) fn failed_words(s: &Session, status: &Status) -> Option<String> {
    if s.backups.running.is_some() {
        return None;
    }
    match &s.backups.last {
        Some(l) => l.report.error.as_ref().map(failure_words),
        None => status
            .schedule
            .as_ref()
            .filter(|sc| sc.on() && sc.last_failure.is_some())
            .map(|_| tl!("The last backup wasn't made. It's tried again later.").to_string()),
    }
}

/// The backup being made, in words: what it's doing, and how far.
pub(crate) fn progress_words(r: &BackingUp) -> String {
    if r.stopping {
        return tl!("Stopping…").into();
    }
    match r.phase {
        BackupPhase::Measuring => tl!("Measuring…").into(),
        BackupPhase::Copying => {
            tf!("{done} of {total}", done = widgets::human_bytes(r.work.bytes_done), total = widgets::human_bytes(r.work.bytes_total))
        }
        BackupPhase::Finishing => tl!("Finishing…").into(),
        BackupPhase::Pruning => tl!("Removing older backups…").into(),
    }
}

/// The last backup made (when, how much), or the one being made.
pub(crate) fn last_words(s: &Session, status: &Status) -> String {
    if let Some(r) = &s.backups.running {
        return format!("{} · {}", tl!("Backing up"), progress_words(r));
    }
    let Some(last) = status.schedule.as_ref().and_then(|sc| sc.last_ok.as_ref()) else { return tl!("No backup made yet").into() };
    let (when, size) = (i18n::date(&dates::when_text(last.at, &s.clock)), widgets::human_bytes(last.bytes));
    if last.files == 1 {
        tf!("{when}: {size} in 1 file", when = when, size = size)
    } else {
        tf!("{when}: {size} in {n} files", when = when, size = size, n = i18n::number(last.files))
    }
}

/// How often backups are made, and how many are kept.
pub(crate) fn schedule_words(status: &Status) -> String {
    let Some(sc) = status.schedule.as_ref() else { return tl!("Off").into() };
    match sc.every.as_str() {
        "day" => tf!("Every day, keeping the newest {n}", n = sc.keep),
        "week" => tf!("Every week, keeping the newest {n}", n = sc.keep),
        _ => tl!("Off").into(),
    }
}
