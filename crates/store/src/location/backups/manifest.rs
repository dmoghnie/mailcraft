//! `backup.json` read and checked, and a backup restored: everything it lists is checked before
//! anything is written.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::*;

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
    Ok(Listed { made: manifest["made"].as_u64(), set: manifest["set"].as_str().map(str::to_string), files })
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

/// Bring the backup in `from` into `root` and `files`; how many files.
pub fn bring_back(from: &Path, root: &Path, files: &Path) -> Result<usize, BackupFailure> {
    let listed = read_manifest(from)?;
    // Everything is checked before anything is written.
    let mut plan = Vec::with_capacity(listed.files.len());
    for (path, size) in &listed.files {
        let (tree, rel) = listed_path(path).ok_or_else(|| BackupFailure::NamesOutside(path.clone()))?;
        let source = from.join(tree).join(&rel);
        let actual = std::fs::symlink_metadata(&source).map_err(|error| BackupFailure::MissingFromBackup { path: path.clone(), error })?;
        if !actual.is_file() || actual.len() != *size {
            return Err(BackupFailure::Changed(path.clone()));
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
