//! Everything MailCraft keeps, copied into a new folder while MailCraft runs, and brought back
//! into a data folder that has nothing yet (another computer's, or one set aside first): what
//! `mailcraft-cli backup FOLDER` and `restore FOLDER` do (issue 128). It returns what happened
//! instead of printing it. Native only: it reads the clock and writes files.
//!
//! What's copied: the data folder (the account list, settings, plugins, the cache and the
//! agents' store's backup) into `settings/`, and the data files' folder (each account's
//! `.mailcraft` file) into `files/`, wherever it is. A file is copied whole: one that changes
//! while it's copied is copied again, so each is as it was at one moment, never half of one
//! write and half of another; the data files are written so that any such moment opens. When
//! the store that has the data files open makes the backup, each of its data files is copied by
//! it instead, as it was at one moment while it goes on writing it (`Store::snapshot_data_file`):
//! a data file synced all the while is never copied again and again. The
//! agents' store goes as the backup MailCraft keeps of it beside its folder (taken every few
//! minutes while it runs, and as it quits), which any kind of processor opens; brought back,
//! MailCraft makes the store again from it at its next start. Its database's own files go too
//! only when nothing has them open and that backup isn't up to date (see `store_copy` in
//! `backups/copy.rs`); on Windows, which keeps no such backup yet, the store isn't in it.
//! `backup.json` lists every file and its size, checked before anything is restored. A backup
//! can be locked with a password (`backups/locked.rs`): then every file, their names and that
//! list are sealed, and only what keeping the newest few needs is said in `backup.json`.
//!
//! Never copied: where the data files were moved to (`location.json`, this computer's own path:
//! a restore puts them where this computer keeps them), a move asked for, which computer the
//! folder last started on, an update being downloaded, the backup schedule (`backups.json`, this
//! computer's: `backups/schedule.rs`), the open window's connection for agents,
//! the folders the agents' store set aside or is restoring into beside it, and the copies a
//! compaction is making beside a data file (`<name>.mailcraft.compacting`).
//! Passwords and keys aren't in any of it: they stay in the system keychain.
//!
//! [`back_up`] makes a backup in a folder named for it (`backups/copy.rs`); [`back_up_into`]
//! makes a dated one inside a folder chosen to keep them in, appearing whole or not at all, and
//! keeps the newest few of its set (`backups/dated.rs`, `backups/retention.rs`); [`bring_back`]
//! checks `backup.json` and restores one (`backups/manifest.rs`); [`ask_restore`] and
//! [`apply_pending_restore`] restore one from the window over the folders in use, set aside at
//! the next start (`backups/restore.rs`); [`read_schedule`] and [`write_schedule`] keep when the
//! data folder is backed up on its own (`backups/schedule.rs`).

use std::path::{Component, Path, PathBuf};

use mailcraft_model::job::Work;
/// What a backup is doing, and what it has to say: the model's, as they go to the window too.
pub use mailcraft_model::job::{BackupNote, BackupPhase as Phase};

mod copy;
mod dated;
mod durable;
mod locked;
mod manifest;
mod restore;
mod retention;
mod schedule;

pub use copy::{back_up, back_up_with};
pub use dated::{Dated, Made, back_up_into};
pub use locked::{Password, fuzz_locked};
pub use manifest::{Brought, Checked, backup_locked, bring_back, bring_back_holding, check_backup, fuzz_manifest};
pub use restore::{
    ASIDE_MARK, NotRestored, PendingRestore, RestoreOutcome, Restored, apply_pending_restore, ask_restore, cancel_restore, delete_set_aside,
    fuzz_restore_record, pending_restore, restore_file, set_aside_folders,
};
pub use retention::{BackupName, backup_name};
pub use schedule::{
    Every, KEEP_DEFAULT, KEEP_MAX, LastBackup, SCHEDULE, Schedule, fuzz_schedule, kept_set, read_schedule, turn_off_moved_in, usable_folder,
    write_schedule,
};

/// What `backup.json` says it is.
const FORMAT: &str = "mailcraft-folder-backup-v1";
pub const MANIFEST: &str = "backup.json";
/// The longest `backup.json` read.
const MANIFEST_MAX: u64 = 64 << 20;
/// Where the data folder's files go in a backup, and the data files' folder's.
const SETTINGS: &str = "settings";
const FILES: &str = "files";
/// How many times a file that changes while it's copied is copied again.
const TRIES: u32 = 8;
/// How much of a file is copied between asking whether to go on.
const STOP_EVERY: u64 = 8 << 20;
/// In a dated backup's folder while it's made: the set it's of, held locked while it's made.
const PARTIAL_MARK: &str = "backup-partial";
/// The agents' store's database folder, the backup of it kept beside it, the marker that says
/// that backup is behind, the marker that says it's open, what the folders it set aside are
/// called, the folder a backup is restored into before it takes the store's place, and what a
/// new store made for a damaged one, and the record of that, are called (fork issue 79).
const AGENT_STORE: &str = "agent-store";
const AGENT_BACKUP: &str = "agent-store-backup.json";
const AGENT_BEHIND: &str = "agent-store-backup-behind";
const AGENT_OPEN: &str = "agent-store-open";
const AGENT_SET_ASIDE: &str = "agent-store-set-aside-";
const AGENT_RESTORING: &str = "agent-store-restoring";
const AGENT_AFRESH: &str = "agent-store-afresh";
/// Whether MailCraft here keeps the store's backup and its open marker (`backup::current`).
pub const MARKED: bool = cfg!(any(target_os = "linux", target_os = "macos"));
/// In the data folder, never copied: where the data files were moved to, a move asked for, the
/// computer it last started on, an update being downloaded, and the backup schedule (this
/// computer's folder and set: `backups/schedule.rs`).
const LEFT_OUT: [&str; 5] = [super::LOCATION, super::PENDING, super::computer::LAST_COMPUTER, ".mailcraft-update", SCHEDULE];

/// A file of the backup: its path there (`settings/accounts.json`) and its size.
#[derive(Debug)]
pub struct Entry {
    pub path: String,
    pub size: u64,
}

/// What a backup copied, and what it has to say.
#[derive(Debug, Default)]
pub struct Backed {
    /// Every file copied, as `backup.json` lists it.
    pub entries: Vec<Entry>,
    /// Their sizes added up.
    pub bytes: u64,
    /// What the person should know about what's in it.
    pub notes: Vec<BackupNote>,
    /// Files left out as their names aren't Unicode (`backup.json` can't name them).
    pub skipped: Vec<PathBuf>,
    /// Data files left out as they're kept outside the data files' folder, by name: an Outlook
    /// data file's copy beside it, a POP account's data file taken where it was
    /// (`backup.json`'s `outside`).
    pub outside: Vec<String>,
}

/// How far a backup has come: files and bytes copied of those there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub work: Work,
}

/// Why a backup or a restore didn't happen.
#[derive(Debug)]
pub enum BackupFailure {
    /// What was to be backed up isn't a data folder.
    NotDataFolder(PathBuf),
    /// The backup would go inside one of the data folders it copies.
    InsideDataFolder,
    /// The folder the backup was to go in already has files in it.
    NotEmpty(PathBuf),
    /// The folder backups are kept in isn't there (a drive not plugged in): it's never made.
    FolderMissing(PathBuf),
    /// A dated backup's name isn't one [`backup_name`] makes.
    BadName(String),
    /// A dated backup's set isn't a plain id.
    BadSet,
    /// Stopped by whoever asked for it: nothing of it is left.
    Stopped,
    /// This data file is being copied already (a compaction): tried again later.
    Busy(String),
    /// So much was written to this data file while it was copied that the copy was given up:
    /// tried again later.
    TooMuchWritten(String),
    /// A file kept changing while it was copied, every time.
    KeptChanging(PathBuf),
    /// A file found under a folder that wasn't under it (never expected).
    Outside { path: PathBuf, base: PathBuf },
    /// Reading or writing a file or folder failed.
    Io { path: PathBuf, error: std::io::Error },
    /// The folder to restore has no `backup.json` that could be read.
    NotABackup { folder: PathBuf, error: std::io::Error },
    /// `backup.json` isn't what a backup writes.
    Damaged(PathBuf),
    /// The backup is of another format.
    OtherFormat(PathBuf),
    /// `backup.json` has no list of files.
    ListsNoFiles,
    /// `backup.json` names a file outside the backup.
    NamesOutside(String),
    /// A file `backup.json` lists isn't in the backup.
    MissingFromBackup { path: String, error: std::io::Error },
    /// A file `backup.json` lists isn't the size it was saved at.
    Changed(String),
    /// A folder to restore into already has files in it (the data files' folder, or the data folder).
    RestoreNotEmpty { folder: PathBuf, data_files: bool },
    /// The backup to restore is inside one of the folders it would replace.
    RestoreFromInside,
    /// The backup is locked with a password, and none was given.
    Locked,
    /// The password given isn't the one the backup was locked with.
    WrongPassword,
    /// A backup to lock was given an empty password.
    NoPassword,
    /// A folder asked to be deleted that isn't one a restore set aside.
    NotSetAside(PathBuf),
}

impl std::fmt::Display for BackupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotDataFolder(root) => write!(f, "{} isn't a MailCraft data folder", root.display()),
            Self::InsideDataFolder => f.write_str("choose a folder outside MailCraft's data folders for the backup"),
            Self::NotEmpty(to) => write!(f, "{} already has files in it: choose a new folder", to.display()),
            Self::FolderMissing(folder) => write!(f, "{} isn't there: plug in its drive, or choose another folder", folder.display()),
            Self::BadName(name) => write!(f, "{name} isn't a backup's name"),
            Self::BadSet => f.write_str("the backups' set isn't a plain id"),
            Self::Stopped => f.write_str("the backup was stopped"),
            Self::Busy(file) => write!(f, "{file} is being made smaller: the backup is tried again later"),
            Self::TooMuchWritten(file) => write!(f, "so much was written to {file} while it was copied that the backup is tried again later"),
            Self::KeptChanging(from) => write!(f, "{} kept changing while it was copied: try again, or quit MailCraft first", from.display()),
            Self::Outside { path, base } => write!(f, "{} is outside {}", path.display(), base.display()),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::NotABackup { folder, error } => write!(f, "{} isn't a MailCraft backup ({error})", folder.display()),
            Self::Damaged(manifest) => write!(f, "{} is damaged", manifest.display()),
            Self::OtherFormat(folder) => write!(f, "{} isn't a backup this MailCraft restores", folder.display()),
            Self::ListsNoFiles => f.write_str("backup.json lists no files"),
            Self::NamesOutside(path) => write!(f, "backup.json names a file outside the backup: {path}"),
            Self::MissingFromBackup { path, error } => write!(f, "{path} is missing from the backup ({error})"),
            Self::Changed(path) => write!(f, "{path} in the backup isn't as it was saved"),
            Self::RestoreNotEmpty { folder, data_files } => write!(
                f,
                "the {}, {}, already has files in it: quit MailCraft and move it aside first, or restore into a new data folder with --data",
                if *data_files { "data files' folder" } else { "data folder" },
                folder.display()
            ),
            Self::RestoreFromInside => {
                f.write_str("the backup is inside MailCraft's data folders, which are set aside as it's restored: move it elsewhere first")
            }
            Self::Locked => f.write_str("the backup is locked with a password: give its password to restore it"),
            Self::WrongPassword => f.write_str("that isn't the backup's password"),
            Self::NoPassword => f.write_str("a backup can't be locked with an empty password"),
            Self::NotSetAside(folder) => write!(f, "{} isn't a folder a restore set aside", folder.display()),
        }
    }
}

impl std::error::Error for BackupFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { error, .. } | Self::NotABackup { error, .. } | Self::MissingFromBackup { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// A failed read or write of `path`.
fn io(path: &Path) -> impl FnOnce(std::io::Error) -> BackupFailure + '_ {
    move |error| BackupFailure::Io { path: path.to_path_buf(), error }
}

/// `path` as the file system names it: its longest part that exists with every link and `..`
/// resolved and in the case the file system keeps, followed by the rest as written, which can't
/// be a link as it doesn't exist yet. A `..` in the rest goes back up, perhaps into folders that
/// exist, so the result is resolved again (once: it has no `..` left). Unchanged if no part of it
/// can be resolved.
fn resolved(path: &Path) -> PathBuf {
    let parts: Vec<Component> = path.components().collect();
    for exists in (0..=parts.len()).rev() {
        let head: PathBuf = parts.iter().take(exists).collect();
        let at = if head.as_os_str().is_empty() { Path::new(".") } else { head.as_path() };
        let Ok(mut real) = std::fs::canonicalize(at) else { continue };
        let mut went_up = false;
        for part in parts.iter().skip(exists) {
            match part {
                Component::ParentDir => {
                    real.pop();
                    went_up = true;
                }
                Component::CurDir => {}
                other => real.push(other),
            }
        }
        return if went_up { resolved(&real) } else { real };
    }
    path.to_path_buf()
}

/// Whether `inside` is `folder` or in it. The paths are compared as [`resolved`]; on Unix, also
/// whether `folder` is the same folder (device and inode) as `inside` or one of its folders that
/// exist, as resolving a path follows no firmlink (macOS's `/System/Volumes/Data` names
/// `/Users` and `/private` otherwise), no bind mount, and on Linux no other case on a file
/// system that ignores it: one folder can have two names that resolve apart.
fn within(inside: &Path, folder: &Path) -> bool {
    let (inside, folder) = (resolved(inside), resolved(folder));
    if inside.starts_with(&folder) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
        if let Some(folder) = id(&folder) {
            return inside.ancestors().any(|a| id(a) == Some(folder));
        }
    }
    false
}

fn has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

fn make_private_dir(dir: &Path) -> Result<(), BackupFailure> {
    std::fs::create_dir_all(dir).map_err(io(dir))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(io(dir))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
