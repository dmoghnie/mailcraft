//! Everything MailCraft keeps, copied into a new folder while MailCraft runs, and brought back
//! into a data folder that has nothing yet (another computer's, or one set aside first): what
//! `mailcraft-cli backup FOLDER` and `restore FOLDER` do (issue 128). It returns what happened
//! instead of printing it. Native only: it reads the clock and writes files.
//!
//! What's copied: the data folder (the account list, settings, plugins, the cache and the
//! agents' store's backup) into `settings/`, and the data files' folder (each account's
//! `.mailcraft` file) into `files/`, wherever it is. A file is copied whole: one that changes
//! while it's copied is copied again, so each is as it was at one moment, never half of one
//! write and half of another; the data files are written so that any such moment opens. The
//! agents' store goes as the backup MailCraft keeps of it beside its folder (taken every few
//! minutes while it runs, and as it quits), which any kind of processor opens; brought back,
//! MailCraft makes the store again from it at its next start. Its database's own files go too
//! only when nothing has them open and that backup isn't up to date (see `store_copy` in
//! `backups/copy.rs`); on Windows, which keeps no such backup yet, the store isn't in it.
//! `backup.json` lists every file and its size, checked before anything is restored.
//!
//! Never copied: where the data files were moved to (`location.json`, this computer's own path:
//! a restore puts them where this computer keeps them), a move asked for, which computer the
//! folder last started on, an update being downloaded, the open window's connection for agents,
//! the folders the agents' store set aside or is restoring into beside it, and the copies a
//! compaction is making beside a data file (`<name>.mailcraft.compacting`).
//! Passwords and keys aren't in any of it: they stay in the system keychain.
//!
//! [`back_up`] makes a backup (`backups/copy.rs`); [`bring_back`] checks `backup.json` and
//! restores one (`backups/manifest.rs`).

use std::path::{Component, Path, PathBuf};

mod copy;
mod manifest;

pub use copy::back_up;
pub use manifest::bring_back;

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
/// computer it last started on, an update being downloaded.
const LEFT_OUT: [&str; 4] = [super::LOCATION, super::PENDING, "computer.json", ".mailcraft-update"];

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
}

/// Something to say about a backup that was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupNote {
    /// The agents' store isn't in it: on this system (Windows) nothing says whether it's written.
    UnmarkedStore,
    /// The agents' store went as its database files, as nothing had it open.
    StoreAsFiles,
    /// The agents' store isn't in it: its backup couldn't be brought up to date while it's open.
    StoreBackupBehind,
    /// The agents' store isn't in it: it's open and hasn't saved its backup yet.
    StoreBackupNotYet,
}

impl std::fmt::Display for BackupNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnmarkedStore => "the agents' store isn't in it: on this system MailCraft can't yet say whether it's being written",
            Self::StoreAsFiles => "the agents' store is copied as its database files, as MailCraft has it closed",
            Self::StoreBackupBehind => {
                "the agents' store isn't in it: MailCraft couldn't bring its backup up to date; quit MailCraft and back up again"
            }
            Self::StoreBackupNotYet => "the agents' store isn't in it: MailCraft hasn't saved its backup yet; try again in five minutes",
        })
    }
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
}

impl std::fmt::Display for BackupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotDataFolder(root) => write!(f, "{} isn't a MailCraft data folder", root.display()),
            Self::InsideDataFolder => f.write_str("choose a folder outside MailCraft's data folders for the backup"),
            Self::NotEmpty(to) => write!(f, "{} already has files in it: choose a new folder", to.display()),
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
