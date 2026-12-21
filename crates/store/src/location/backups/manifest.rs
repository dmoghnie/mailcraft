//! `backup.json` written, read and checked, and a backup restored: everything it lists is
//! checked before anything is written. A locked backup's list is read from `locked/list` once
//! its password opens it (`locked.rs`).

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

use super::durable::flush_file;
use super::locked::{CHUNK, LIST, LOCKED, LOCKED_FORMAT, Lock, LockParams, Opener, Sealed, sealed_len};
use super::retention::{partial_name, partial_of};
use super::*;

/// The most data files left outside a backup that are taken from its `backup.json`, and the
/// longest name of one (a file's name, in bytes): they're said in a notice as MailCraft starts
/// and printed by the CLI, and a backup's folder is on a drive anyone may have written to.
const OUTSIDE_MAX: usize = 100;
const OUTSIDE_NAME_MAX: usize = 255;

/// What a backup's `backup.json` says, checked: every file it lists is a plain path under
/// `settings/` or `files/`, with its size.
#[derive(Debug)]
pub(super) struct Listed {
    /// When it was made (seconds since 1970), when it says.
    pub(super) made: Option<u64>,
    /// The set of dated backups it's of, when it's one.
    pub(super) set: Option<String>,
    /// Each file: its path there (`settings/accounts.json`) and its size.
    pub(super) files: Vec<(String, u64)>,
    /// The data files left out as they're kept outside the data files' folder, by name.
    pub(super) outside: Vec<String>,
    /// A locked backup's lock, as its `backup.json` says, with that file's bytes (every chunk is
    /// bound to them). Its files and what was left outside are in its sealed list, unread here.
    pub(super) locked: Option<(LockParams, Vec<u8>)>,
}

/// What a dated backup's `backup.json` says besides what every backup's does: the set it's of,
/// and whether it was made on a schedule.
pub(super) struct Marks<'a> {
    pub(super) set: &'a str,
    pub(super) scheduled: bool,
}

/// The text of a `backup.json` listing `entries`, and the data files left `outside` it by name,
/// made at `made` (seconds since 1970).
pub(super) fn manifest_text(entries: &[Entry], outside: &[String], made: u64, marks: Option<Marks<'_>>) -> String {
    let listed: Vec<Value> = entries.iter().map(|e| json!({"path": e.path, "size": e.size})).collect();
    let mut manifest = json!({"format": FORMAT, "made": made, "version": env!("CARGO_PKG_VERSION"), "files": listed});
    if let Some(fields) = manifest.as_object_mut() {
        if !outside.is_empty() {
            fields.insert("outside".into(), outside.into());
        }
        if let Some(marks) = marks {
            fields.insert("set".into(), marks.set.into());
            fields.insert("scheduled".into(), marks.scheduled.into());
        }
    }
    manifest.to_string()
}

/// A path `backup.json` lists, as a place under `settings/` or `files/` (plain names only).
pub(super) fn listed_path(path: &str) -> Option<(&'static str, PathBuf)> {
    let (tree, rest) = path.split_once('/')?;
    let tree = [SETTINGS, FILES].into_iter().find(|t| *t == tree)?;
    let rel = PathBuf::from(rest);
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
    (plain && !rest.is_empty() && !rest.contains('\\')).then_some((tree, rel))
}

/// `text`, the `backup.json` at `manifest_path` of the backup in `folder`, checked.
pub(super) fn parse_manifest(text: &str, folder: &Path, manifest_path: &Path) -> Result<Listed, BackupFailure> {
    let damaged = || BackupFailure::Damaged(manifest_path.to_path_buf());
    let manifest: Value = serde_json::from_str(text).map_err(|_| damaged())?;
    if manifest["format"] == LOCKED_FORMAT {
        let params = LockParams::parse(&manifest["lock"]).ok_or_else(damaged)?;
        let set = manifest["set"].as_str().map(str::to_string);
        let locked = Some((params, text.as_bytes().to_vec()));
        return Ok(Listed { made: manifest["made"].as_u64(), set, files: Vec::new(), outside: Vec::new(), locked });
    }
    if manifest["format"] != FORMAT {
        return Err(BackupFailure::OtherFormat(folder.to_path_buf()));
    }
    let listed = manifest["files"].as_array().ok_or(BackupFailure::ListsNoFiles)?;
    let mut files = Vec::with_capacity(listed.len());
    for item in listed {
        let path = item["path"].as_str().ok_or_else(damaged)?;
        let size = item["size"].as_u64().ok_or_else(damaged)?;
        listed_path(path).ok_or_else(|| BackupFailure::NamesOutside(path.to_string()))?;
        files.push((path.to_string(), size));
    }
    // Only said, never a path to read: what isn't text, or a name too long for a file's, is
    // passed over, and no more are taken than a notice can say.
    let outside = manifest["outside"]
        .as_array()
        .map(|names| names.iter().filter_map(Value::as_str).filter(|n| n.len() <= OUTSIDE_NAME_MAX).take(OUTSIDE_MAX).map(str::to_string).collect())
        .unwrap_or_default();
    Ok(Listed { made: manifest["made"].as_u64(), set: manifest["set"].as_str().map(str::to_string), files, outside, locked: None })
}

/// The `backup.json` of the backup in `folder`, read (at most [`MANIFEST_MAX`]) and checked.
pub(super) fn read_manifest(folder: &Path) -> Result<Listed, BackupFailure> {
    let manifest_path = folder.join(MANIFEST);
    let mut text = String::new();
    std::fs::File::open(&manifest_path)
        .and_then(|f| f.take(MANIFEST_MAX).read_to_string(&mut text))
        .map_err(|error| BackupFailure::NotABackup { folder: folder.to_path_buf(), error })?;
    parse_manifest(&text, folder, &manifest_path)
}

/// A backup checked as [`check_backup`] checks it, ready to bring back.
pub struct Checked {
    listed: Listed,
    /// Each file listed: where it is in the backup, and where it goes (in the data folder or
    /// the data files' folder) as a path under it, with its path as listed and its size.
    plan: Vec<Planned>,
    /// A locked backup's lock, opened with its password.
    lock: Option<Lock>,
}

/// A file of a backup to bring back.
struct Planned {
    source: PathBuf,
    tree: &'static str,
    rel: PathBuf,
    listed: String,
    size: u64,
}

impl std::fmt::Debug for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checked").field("files", &self.plan.len()).field("locked", &self.lock.is_some()).finish()
    }
}

impl Checked {
    /// How many files it holds.
    pub fn files(&self) -> usize {
        self.plan.len()
    }

    /// The data files it left out as they're kept outside the data files' folder, by name.
    pub fn outside(&self) -> &[String] {
        &self.listed.outside
    }

    /// When it was made (seconds since 1970), when it says.
    pub fn made(&self) -> Option<u64> {
        self.listed.made
    }

    /// Whether it's locked with a password.
    pub fn locked(&self) -> bool {
        self.lock.is_some()
    }
}

/// What a restore brought back: how many files, and the data files the backup left out as they
/// were kept outside the data files' folder, by name.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub files: usize,
    pub outside: Vec<String>,
}

/// Whether the backup in `folder` is locked with a password: restoring it asks for it.
pub fn backup_locked(folder: &Path) -> bool {
    read_manifest(folder).is_ok_and(|listed| listed.locked.is_some())
}

/// The backup in `from`, checked: its `backup.json` read, and every file it lists a plain file
/// there, at the size it was saved at. A locked one is opened with `password` first, and its
/// list read: [`BackupFailure::Locked`] without one, [`BackupFailure::WrongPassword`] with
/// another. Nothing is written.
pub fn check_backup(from: &Path, password: Option<&Password>) -> Result<Checked, BackupFailure> {
    let mut listed = read_manifest(from)?;
    let lock = match &listed.locked {
        None => None,
        Some((params, header)) => {
            let password = password.ok_or(BackupFailure::Locked)?;
            let lock = Lock::open(header, params, password)?;
            let inner = read_list(from, &lock)?;
            (listed.files, listed.outside) = (inner.files, inner.outside);
            Some(lock)
        }
    };
    let mut plan = Vec::with_capacity(listed.files.len());
    for (place, (path, size)) in listed.files.iter().enumerate() {
        let (tree, rel) = listed_path(path).ok_or_else(|| BackupFailure::NamesOutside(path.clone()))?;
        let (source, stored) = match lock {
            Some(_) => (from.join(LOCKED).join(place.to_string()), sealed_len(*size, CHUNK)),
            None => (from.join(tree).join(&rel), Some(*size)),
        };
        let actual = std::fs::symlink_metadata(&source).map_err(|error| BackupFailure::MissingFromBackup { path: path.clone(), error })?;
        if !actual.is_file() || Some(actual.len()) != stored {
            return Err(BackupFailure::Changed(path.clone()));
        }
        plan.push(Planned { source, tree, rel, listed: path.clone(), size: *size });
    }
    Ok(Checked { listed, plan, lock })
}

/// A locked backup's list of files, opened with `lock`: what a plain backup's `backup.json`
/// says, checked the same way. One that isn't as it was sealed is damaged.
fn read_list(from: &Path, lock: &Lock) -> Result<Listed, BackupFailure> {
    let path = from.join(LOCKED).join(LIST);
    let damaged = || BackupFailure::Damaged(path.clone());
    let file = std::fs::File::open(&path).map_err(|error| BackupFailure::NotABackup { folder: from.to_path_buf(), error })?;
    let mut text = Vec::new();
    Opener::new(lock, Sealed::List, file.take(sealed_len(MANIFEST_MAX, CHUNK).unwrap_or(MANIFEST_MAX)))
        .read_to_end(&mut text)
        .map_err(|_| damaged())?;
    let text = String::from_utf8(text).map_err(|_| damaged())?;
    let inner = parse_manifest(&text, from, &path)?;
    if inner.locked.is_some() {
        return Err(damaged());
    }
    Ok(inner)
}

/// The backup `checked` brought into `root` and `files`, which have to have nothing in them yet
/// but the lock file `held`, the restoring process's own (issue #222: the CLI holds the data
/// folder's window lock while it restores, so nothing starts on the folder meanwhile): each file
/// copied and flushed to the disk. How many files. Should one fail (a locked file found changed
/// as it's opened), what was brought is taken away again, so the folders are as empty as they
/// were.
pub(super) fn bring_in(checked: &Checked, root: &Path, files: &Path, held: Option<&Path>) -> Result<usize, BackupFailure> {
    for (folder, data_files) in [(root, false), (files, true)] {
        if has_entries_but(folder, held) {
            return Err(BackupFailure::RestoreNotEmpty { folder: folder.to_path_buf(), data_files });
        }
    }
    copy_in(checked, root, files).inspect_err(|_| {
        for folder in [root, files] {
            empty_out(folder, held);
        }
    })
}

/// Whether `folder` has anything in it but the lock file `held` (and the folders it's in).
fn has_entries_but(folder: &Path, held: Option<&Path>) -> bool {
    let Ok(read) = std::fs::read_dir(folder) else { return false };
    read.flatten().any(|entry| !held.is_some_and(|held| only_held(&entry.path(), held)))
}

/// Whether `path` is the lock file `held` (a plain file), or a folder with nothing in it but it.
/// Anything else beside it, another process's lock too, counts.
fn only_held(path: &Path, held: &Path) -> bool {
    let Ok(kind) = std::fs::symlink_metadata(path).map(|m| m.file_type()) else { return false };
    if path == held {
        return kind.is_file();
    }
    kind.is_dir() && held.starts_with(path) && std::fs::read_dir(path).is_ok_and(|read| read.flatten().all(|e| only_held(&e.path(), held)))
}

/// Everything in `folder` removed, never through a link: it had nothing before a restore began
/// but the lock file `held`, which stays. Removed, a lock still held would let the next process
/// lock a new file of its name: two holders at once.
fn empty_out(folder: &Path, held: Option<&Path>) {
    let Ok(read) = std::fs::read_dir(folder) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        match held {
            Some(held) if path == held => {}
            Some(held) if is_dir && held.starts_with(&path) => empty_out(&path, Some(held)),
            _ if is_dir => {
                let _ = std::fs::remove_dir_all(&path);
            }
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// The files of the backup `checked` copied into `root` and `files` (made when they aren't
/// there), each flushed to the disk; how many. What's there already of another name is left.
pub(super) fn copy_in(checked: &Checked, root: &Path, files: &Path) -> Result<usize, BackupFailure> {
    make_private_dir(root)?;
    std::fs::create_dir_all(files).map_err(io(files))?;
    for (place, file) in checked.plan.iter().enumerate() {
        let target = if file.tree == SETTINGS { root.join(&file.rel) } else { files.join(&file.rel) };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        match &checked.lock {
            None => {
                std::fs::copy(&file.source, &target).map_err(io(&target))?;
            }
            Some(lock) => open_into(lock, place as u64, file, &target)?,
        }
        // On the disk before the restore says it's done, and the folders set aside are let be.
        std::fs::File::open(&target).and_then(|f| flush_file(&f, &target)).map_err(io(&target))?;
    }
    super::durable::flush_folders(root);
    if !files.starts_with(root) {
        super::durable::flush_folders(files);
    }
    Ok(checked.plan.len())
}

/// The locked file at `place` in the list, `file`, opened into a new file at `target`: one whose
/// chunks aren't as they were sealed, or that opens to another size than listed, is refused as
/// changed.
fn open_into(lock: &Lock, place: u64, file: &Planned, target: &Path) -> Result<(), BackupFailure> {
    let changed = || BackupFailure::Changed(file.listed.clone());
    let source = std::fs::File::open(&file.source).map_err(io(&file.source))?;
    let mut opener = Opener::new(lock, Sealed::File(place), source);
    let mut out = std::fs::File::create(target).map_err(io(target))?;
    let mut buffer = vec![0u8; 1 << 20];
    let mut opened = 0u64;
    loop {
        let n = match opener.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Err(changed()),
            Err(e) => return Err(io(&file.source)(e)),
        };
        out.write_all(buffer.get(..n).unwrap_or_default()).map_err(io(target))?;
        opened = opened.saturating_add(n as u64);
    }
    if opened != file.size {
        return Err(changed());
    }
    Ok(())
}

/// Bring the backup in `from` into `root` and `files`, which have to have nothing in them yet:
/// everything it lists is checked before anything is written ([`check_backup`]), a locked one
/// opened with `password`.
pub fn bring_back(from: &Path, root: &Path, files: &Path, password: Option<&Password>) -> Result<Brought, BackupFailure> {
    bring_back_holding(from, root, files, password, None)
}

/// [`bring_back`] by a process holding the lock file `held` in `root` (the CLI's window lock,
/// taken so nothing starts on the data folder while it's restored into): that file isn't counted
/// as something in the folder, and stays should the restore fail.
pub fn bring_back_holding(
    from: &Path,
    root: &Path,
    files: &Path,
    password: Option<&Password>,
    held: Option<&Path>,
) -> Result<Brought, BackupFailure> {
    let checked = check_backup(from, password)?;
    let n = bring_in(&checked, root, files, held)?;
    Ok(Brought { files: n, outside: checked.listed.outside })
}

/// For the fuzz target (`fuzz/fuzz_targets/store/backup_manifest.rs`): `input` read as a backup's
/// `backup.json`, and as the name of a folder found among backups. Every file `backup.json` is
/// taken to list is a plain path under `settings/` or `files/`, inside the backup's folder, and
/// written again it reads back the same; a name taken for a dated backup's, or for one being
/// made, is exactly the name MailCraft writes for it.
#[doc(hidden)]
pub fn fuzz_manifest(input: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(input) else { return true };
    let name_back = BackupName::parse(text).is_none_or(|n| n.to_string() == text);
    let partial_back = partial_of(text).is_none_or(|n| partial_name(&n.to_string()) == text);
    name_back && partial_back && manifest_reads_back(text)
}

/// Whether what `text` is taken to list, if anything, stays in the backup's folder and reads back
/// the same once written.
fn manifest_reads_back(text: &str) -> bool {
    let folder = Path::new("backup");
    let manifest_path = folder.join(MANIFEST);
    let Ok(listed) = parse_manifest(text, folder, &manifest_path) else { return true };
    // A locked one says no files: they're in its sealed list.
    if listed.locked.is_some() {
        return listed.files.is_empty() && listed.outside.is_empty();
    }
    // Checked apart from `listed_path`, on the text: a known tree, then names, none of them `..`.
    let inside = listed.files.iter().all(|(path, _)| {
        let Some((tree, rest)) = path.split_once('/') else { return false };
        let names = rest.split('/').filter(|name| !name.is_empty() && *name != ".").collect::<Vec<_>>();
        [SETTINGS, FILES].contains(&tree) && !rest.starts_with('/') && !names.is_empty() && !names.contains(&"..") && !rest.contains('\\')
    });
    let entries: Vec<Entry> = listed.files.iter().map(|(path, size)| Entry { path: path.clone(), size: *size }).collect();
    let marks = listed.set.as_deref().map(|set| Marks { set, scheduled: false });
    let made = listed.made.unwrap_or(0);
    let again = parse_manifest(&manifest_text(&entries, &listed.outside, made, marks), folder, &manifest_path);
    let said = listed.outside.len() <= OUTSIDE_MAX && listed.outside.iter().all(|n| n.len() <= OUTSIDE_NAME_MAX);
    inside && said && again.is_ok_and(|a| a.files == listed.files && a.set == listed.set && a.made == Some(made) && a.outside == listed.outside)
}
