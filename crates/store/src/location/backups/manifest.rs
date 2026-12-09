//! Restoring a backup: everything `backup.json` lists is checked before anything is written.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use super::*;

/// A path `backup.json` lists, as a place under `settings/` or `files/` (plain names only).
fn listed_path(path: &str) -> Option<(&'static str, PathBuf)> {
    let (tree, rest) = path.split_once('/')?;
    let tree = [SETTINGS, FILES].into_iter().find(|t| *t == tree)?;
    let rel = PathBuf::from(rest);
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
    (plain && !rest.is_empty() && !rest.contains('\\')).then_some((tree, rel))
}

/// Bring the backup in `from` into `root` and `files`; how many files.
pub fn bring_back(from: &Path, root: &Path, files: &Path) -> Result<usize, BackupFailure> {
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
