//! `backup.json` written, read and checked, and a backup restored: everything it lists is
//! checked before anything is written.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

use super::durable::flush_file;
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
    Ok(Listed { made: manifest["made"].as_u64(), set: manifest["set"].as_str().map(str::to_string), files, outside })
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
#[derive(Debug)]
pub struct Checked {
    listed: Listed,
    /// Each file listed: where it is in the backup, and where it goes (in the data folder or
    /// the data files' folder) as a path under it.
    plan: Vec<(PathBuf, &'static str, PathBuf)>,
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
}

/// What a restore brought back: how many files, and the data files the backup left out as they
/// were kept outside the data files' folder, by name.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub files: usize,
    pub outside: Vec<String>,
}

/// The backup in `from`, checked: its `backup.json` read, and every file it lists a plain file
/// there, at the size it was saved at. Nothing is written.
pub fn check_backup(from: &Path) -> Result<Checked, BackupFailure> {
    let listed = read_manifest(from)?;
    let mut plan = Vec::with_capacity(listed.files.len());
    for (path, size) in &listed.files {
        let (tree, rel) = listed_path(path).ok_or_else(|| BackupFailure::NamesOutside(path.clone()))?;
        let source = from.join(tree).join(&rel);
        let actual = std::fs::symlink_metadata(&source).map_err(|error| BackupFailure::MissingFromBackup { path: path.clone(), error })?;
        if !actual.is_file() || actual.len() != *size {
            return Err(BackupFailure::Changed(path.clone()));
        }
        plan.push((source, tree, rel));
    }
    Ok(Checked { listed, plan })
}

/// The backup `checked` brought into `root` and `files`, which have to have nothing in them yet:
/// each file copied and flushed to the disk. How many files.
pub(super) fn bring_in(checked: &Checked, root: &Path, files: &Path) -> Result<usize, BackupFailure> {
    for (folder, data_files) in [(root, false), (files, true)] {
        if has_entries(folder) {
            return Err(BackupFailure::RestoreNotEmpty { folder: folder.to_path_buf(), data_files });
        }
    }
    copy_in(checked, root, files)
}

/// The files of the backup `checked` copied into `root` and `files` (made when they aren't
/// there), each flushed to the disk; how many. What's there already of another name is left.
pub(super) fn copy_in(checked: &Checked, root: &Path, files: &Path) -> Result<usize, BackupFailure> {
    make_private_dir(root)?;
    std::fs::create_dir_all(files).map_err(io(files))?;
    for (source, tree, rel) in &checked.plan {
        let target = if *tree == SETTINGS { root.join(rel) } else { files.join(rel) };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::copy(source, &target).map_err(io(&target))?;
        // On the disk before the restore says it's done, and the folders set aside are let be.
        std::fs::File::open(&target).and_then(|f| flush_file(&f, &target)).map_err(io(&target))?;
    }
    super::durable::flush_folders(root);
    if !files.starts_with(root) {
        super::durable::flush_folders(files);
    }
    Ok(checked.plan.len())
}

/// Bring the backup in `from` into `root` and `files`, which have to have nothing in them yet:
/// everything it lists is checked before anything is written ([`check_backup`]).
pub fn bring_back(from: &Path, root: &Path, files: &Path) -> Result<Brought, BackupFailure> {
    let checked = check_backup(from)?;
    let n = bring_in(&checked, root, files)?;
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
