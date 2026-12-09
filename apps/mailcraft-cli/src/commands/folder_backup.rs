//! `backup FOLDER` and `restore FOLDER` (issue 128): everything MailCraft keeps, copied into a new
//! folder while MailCraft runs, and brought back into a data folder that has nothing yet (another
//! computer's, or one set aside first).
//!
//! What's copied: the data folder (the account list, settings, plugins, the cache and the
//! agents' store's backup) into `settings/`, and the data files' folder (each account's
//! `.mailcraft` file) into `files/`, wherever it is. A file is copied whole: one that changes
//! while it's copied is copied again, so each is as it was at one moment, never half of one
//! write and half of another; the data files are written so that any such moment opens. The
//! agents' store goes as the backup MailCraft keeps of it beside its folder (taken every few
//! minutes while it runs, and as it quits), which any kind of processor opens; brought back,
//! MailCraft makes the store again from it at its next start. Its database's own files go too
//! only when nothing has them open and that backup isn't up to date (see [`store_copy`]); on
//! Windows, which keeps no such backup yet, the store isn't in it. `backup.json` lists every
//! file and its size, checked before anything is restored.
//!
//! Never copied: where the data files were moved to (`location.json`, this computer's own path:
//! a restore puts them where this computer keeps them), a move asked for, which computer the
//! folder last started on, an update being downloaded, the open window's connection for agents,
//! and the folders the agents' store set aside or is restoring into beside it.
//! Passwords and keys aren't in any of it: they stay in the system keychain.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::*;

// The CLI's side: the commands, what they print, and what only the CLI knows.

/// The open window's files for agents (its connection and its key), which a backup never
/// carries: the core is told them, so it needs nothing of craft_control's.
const LEAVE_OUT: [&str; 2] = [craft_control::agents::CONNECTION_FILE, craft_control::agents::TOKEN_FILE];

fn absolute(path: &str) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{path}: {e}"))
}

/// `backup FOLDER`: a new backup of `root` and `files` in FOLDER, which has to be new or empty.
pub(crate) fn backup(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    let to = absolute(&args.positional(1).ok_or("backup FOLDER: say which new folder to put the backup in")?)?;
    let backed = back_up(root, files, &to, &LEAVE_OUT).map_err(|e| e.to_string())?;
    for path in &backed.skipped {
        errln!("left out, as its name isn't Unicode: {}", path.display());
    }
    outln!("backed up {} files ({} MB) to {}", backed.entries.len(), backed.bytes.div_ceil(1 << 20), to.display());
    for note in &backed.notes {
        outln!("{note}");
    }
    outln!("passwords and model keys aren't in it: MailCraft asks for them again on another computer");
    Ok(())
}

/// `restore FOLDER`: the backup in FOLDER brought into `root` and `files`, which have to have
/// nothing in them yet.
pub(crate) fn restore(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    let from = absolute(&args.positional(1).ok_or("restore FOLDER: say which backup folder to restore")?)?;
    let n = bring_back(&from, root, files).map_err(|e| e.to_string())?;
    outln!("restored {n} files into {} and {}", root.display(), files.display());
    outln!("start MailCraft: it makes the agents' store again from its backup, and asks for each password and model key");
    Ok(())
}

// The core: it copies and restores, and returns what happened instead of printing it.

/// What `backup.json` says it is.
const FORMAT: &str = "mailcraft-folder-backup-v1";
const MANIFEST: &str = "backup.json";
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
const MARKED: bool = cfg!(any(target_os = "linux", target_os = "macos"));
/// In the data folder, never copied: where the data files were moved to, a move asked for, the
/// computer it last started on, an update being downloaded.
const LEFT_OUT: [&str; 4] = ["location.json", "move-pending.json", "computer.json", ".mailcraft-update"];

/// A file of the backup: its path there (`settings/accounts.json`) and its size.
#[derive(Debug)]
struct Entry {
    path: String,
    size: u64,
}

/// What a backup copied, and what it has to say.
#[derive(Debug, Default)]
struct Backed {
    /// Every file copied, as `backup.json` lists it.
    entries: Vec<Entry>,
    /// Their sizes added up.
    bytes: u64,
    /// What the person should know about what's in it.
    notes: Vec<BackupNote>,
    /// Files left out as their names aren't Unicode (`backup.json` can't name them).
    skipped: Vec<PathBuf>,
}

/// Something to say about a backup that was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackupNote {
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
enum BackupFailure {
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

fn has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

/// What the data folder says about the agents' store.
struct AgentStore {
    /// Its database folder is there.
    exists: bool,
    /// The backup MailCraft keeps of it is beside it.
    backed_up: bool,
    /// That backup couldn't be brought up to date.
    behind: bool,
    /// A MailCraft has it open, or stopped without closing it.
    open: bool,
    /// MailCraft keeps that backup and marks the store open here (not yet on Windows): without
    /// those, the folder can't say whether the store's files are being written.
    marked: bool,
}

/// Whether the agents' store's own database files are copied, and anything to say about it. Its
/// backup, beside it, is copied whenever there is one. The files are taken only when nothing
/// has them open (copied while written, they may be half of one write and half of another), and
/// then only when the backup isn't up to date: the backup opens on any kind of processor.
fn store_copy(store: &AgentStore) -> (bool, Option<BackupNote>) {
    if !store.exists {
        return (false, None);
    }
    if !store.marked {
        return (false, Some(BackupNote::UnmarkedStore));
    }
    match (store.open, store.backed_up && !store.behind) {
        (_, true) => (false, None),
        (false, false) => (true, Some(BackupNote::StoreAsFiles)),
        (true, false) if store.backed_up => (false, Some(BackupNote::StoreBackupBehind)),
        (true, false) => (false, Some(BackupNote::StoreBackupNotYet)),
    }
}

/// Copy `root` and `files` into the new folder `to`, leaving out the data folder's top-level
/// files named in `leave_out` as well as those it never copies; what was copied, and anything
/// to say about it.
fn back_up(root: &Path, files: &Path, to: &Path, leave_out: &[&str]) -> Result<Backed, BackupFailure> {
    if !root.is_dir() {
        return Err(BackupFailure::NotDataFolder(root.to_path_buf()));
    }
    if to.starts_with(root) || to.starts_with(files) {
        return Err(BackupFailure::InsideDataFolder);
    }
    if has_entries(to) {
        return Err(BackupFailure::NotEmpty(to.to_path_buf()));
    }
    make_private_dir(to)?;
    let (store_files, note) = store_copy(&AgentStore {
        exists: root.join(AGENT_STORE).is_dir(),
        backed_up: root.join(AGENT_BACKUP).is_file(),
        behind: root.join(AGENT_BEHIND).exists(),
        open: root.join(AGENT_OPEN).exists(),
        marked: MARKED,
    });
    let files_inside = files.starts_with(root);
    let skip = |rel: &Path| -> bool {
        let Some(first) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else { return false };
        let top = rel.components().count() == 1;
        (top && (LEFT_OUT.contains(&first) || first == AGENT_OPEN || leave_out.contains(&first)))
            || first.starts_with(AGENT_SET_ASIDE)
            || first.starts_with(AGENT_AFRESH)
            || first == AGENT_RESTORING
            || (first == AGENT_STORE && !store_files)
            || (files_inside && root.join(rel) == files)
    };
    let mut backed = Backed { notes: note.into_iter().collect(), ..Backed::default() };
    copy_tree(root, root, &to.join(SETTINGS), SETTINGS, &skip, &mut backed)?;
    if files.is_dir() {
        copy_tree(files, files, &to.join(FILES), FILES, &|_| false, &mut backed)?;
    }
    let listed: Vec<Value> = backed.entries.iter().map(|e| json!({"path": e.path, "size": e.size})).collect();
    let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let manifest = json!({"format": FORMAT, "made": made, "files": listed});
    let manifest_path = to.join(MANIFEST);
    std::fs::write(&manifest_path, manifest.to_string()).map_err(io(&manifest_path))?;
    Ok(backed)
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

/// Copy the files under `dir` (inside `base`) into `to`, each listed under `named` in `backed`;
/// links are left out, and what `skip` says (by its path inside `base`).
fn copy_tree(base: &Path, dir: &Path, to: &Path, named: &str, skip: &dyn Fn(&Path) -> bool, backed: &mut Backed) -> Result<(), BackupFailure> {
    let read = std::fs::read_dir(dir).map_err(io(dir))?;
    for entry in read {
        let entry = entry.map_err(io(dir))?;
        let path = entry.path();
        let rel = path.strip_prefix(base).map_err(|_| BackupFailure::Outside { path: path.clone(), base: base.to_path_buf() })?;
        let name = entry.file_name();
        if skip(rel) || name.to_string_lossy().ends_with(".partial") {
            continue;
        }
        let Some(text) = rel.to_str() else {
            backed.skipped.push(path.clone());
            continue;
        };
        let kind = entry.file_type().map_err(io(&path))?;
        let target = to.join(rel);
        if kind.is_dir() {
            copy_tree(base, &path, to, named, skip, backed)?;
        } else if kind.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(io(parent))?;
            }
            match copy_whole(&path, &target) {
                Ok(size) => {
                    backed.entries.push(Entry { path: format!("{named}/{}", text.replace('\\', "/")), size });
                    backed.bytes = backed.bytes.saturating_add(size);
                }
                // Gone since the folder was read (a file MailCraft replaced or removed).
                Err(Missing) => {}
                Err(Failed(e)) => return Err(e),
            }
        }
    }
    Ok(())
}

enum CopyError {
    Missing,
    Failed(BackupFailure),
}
use CopyError::{Failed, Missing};

/// When the open file was last changed and its size: unchanged across a copy, the copy is whole.
fn stamp(file: &std::fs::File, path: &Path) -> Result<(u64, Option<std::time::SystemTime>), CopyError> {
    let m = file.metadata().map_err(|e| Failed(io(path)(e)))?;
    Ok((m.len(), m.modified().ok()))
}

/// Copy the open file `source` into a new file at `partial`, readable as `from` is; its size.
fn copy_open(source: &mut std::fs::File, from: &Path, partial: &Path) -> Result<u64, CopyError> {
    let failed = |e: std::io::Error| Failed(io(from)(e));
    let mut out = std::fs::File::create(partial).map_err(failed)?;
    let copied = std::io::copy(source, &mut out).map_err(failed)?;
    out.set_permissions(source.metadata().map_err(failed)?.permissions()).map_err(failed)?;
    Ok(copied)
}

/// Copy `from` to `to` as it is at one moment. The file is copied as it's open: one replaced
/// while it's copied (written whole beside it and renamed over it, as MailCraft writes its
/// settings) is still the one opened, whole; one written in place is copied again while it
/// changes as it's copied.
fn copy_whole(from: &Path, to: &Path) -> Result<u64, CopyError> {
    let partial = to.with_extension(format!("{}partial", to.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()));
    for attempt in 0..TRIES {
        let mut source = match std::fs::File::open(from) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Missing),
            Err(e) => return Err(Failed(io(from)(e))),
        };
        let before = stamp(&source, from)?;
        let copied = copy_open(&mut source, from, &partial)?;
        if stamp(&source, from)? == before && copied == before.0 {
            std::fs::rename(&partial, to).map_err(|e| Failed(io(to)(e)))?;
            return Ok(copied);
        }
        std::thread::sleep(Duration::from_millis(100 * u64::from(attempt + 1)));
    }
    let _ = std::fs::remove_file(&partial);
    Err(Failed(BackupFailure::KeptChanging(from.to_path_buf())))
}

/// A path `backup.json` lists, as a place under `settings/` or `files/` (plain names only).
fn listed_path(path: &str) -> Option<(&'static str, PathBuf)> {
    let (tree, rest) = path.split_once('/')?;
    let tree = [SETTINGS, FILES].into_iter().find(|t| *t == tree)?;
    let rel = PathBuf::from(rest);
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
    (plain && !rest.is_empty() && !rest.contains('\\')).then_some((tree, rel))
}

/// Bring the backup in `from` into `root` and `files`; how many files.
fn bring_back(from: &Path, root: &Path, files: &Path) -> Result<usize, BackupFailure> {
    let manifest_path = from.join(MANIFEST);
    let mut text = String::new();
    std::fs::File::open(&manifest_path)
        .and_then(|f| f.take(MANIFEST_MAX).read_to_string(&mut text))
        .map_err(|error| BackupFailure::NotABackup { folder: from.to_path_buf(), error })?;
    let damaged = || BackupFailure::Damaged(manifest_path.clone());
    let manifest: Value = serde_json::from_str(&text).map_err(|_| damaged())?;
    if manifest["format"] != FORMAT {
        return Err(BackupFailure::OtherFormat(from.to_path_buf()));
    }
    let listed = manifest["files"].as_array().ok_or(BackupFailure::ListsNoFiles)?;
    // Everything is checked before anything is written.
    let mut plan = Vec::with_capacity(listed.len());
    for item in listed {
        let path = item["path"].as_str().ok_or_else(damaged)?;
        let size = item["size"].as_u64().ok_or_else(damaged)?;
        let (tree, rel) = listed_path(path).ok_or_else(|| BackupFailure::NamesOutside(path.to_string()))?;
        let source = from.join(tree).join(&rel);
        let actual = std::fs::symlink_metadata(&source).map_err(|error| BackupFailure::MissingFromBackup { path: path.to_string(), error })?;
        if !actual.is_file() || actual.len() != size {
            return Err(BackupFailure::Changed(path.to_string()));
        }
        plan.push((source, if tree == SETTINGS { root.join(rel) } else { files.join(rel) }));
    }
    for (folder, data_files) in [(root, false), (files, true)] {
        if has_entries(folder) {
            return Err(BackupFailure::RestoreNotEmpty { folder: folder.to_path_buf(), data_files });
        }
    }
    make_private_dir(root)?;
    std::fs::create_dir_all(files).map_err(io(files))?;
    for (source, target) in &plan {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::copy(source, target).map_err(io(target))?;
    }
    Ok(plan.len())
}

#[cfg(test)]
mod tests;
