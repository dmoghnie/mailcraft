//! The folders a restore set aside (`MailCraft before restore 2026-12-14 1030`), offered to be
//! deleted once the restored mail is as wanted (gap 20). Only a folder MailCraft set aside
//! itself is: beside the data folder or the data files' folder, under the name a restore gives
//! it, a folder and not a link, holding the mark a restore leaves in it once it's done
//! ([`ASIDE_MARK`]). One a MailCraft before this set aside has no mark, and isn't offered.

use std::path::{Component, Path, PathBuf};

use super::{ASIDE, BackupFailure, absolute, io, restores_name, within};

/// In each folder a finished restore set aside: what says MailCraft set it aside, and that it
/// may be deleted.
pub const ASIDE_MARK: &str = ".mailcraft-set-aside";
/// The most entries looked at beside each of the two folders, and the most folders listed.
const ENTRIES_MAX: usize = 10_000;
const LISTED_MAX: usize = 64;

/// `folder`, set aside by a restore that's done, marked as MailCraft's to delete. A mark that
/// can't be written leaves it unoffered, never lost.
pub(super) fn mark(folder: &Path) {
    let mark = folder.join(ASIDE_MARK);
    if let Err(e) = std::fs::File::create(&mark).and_then(|f| f.sync_all()) {
        log::warn!("{}: not written: {e}", mark.display());
    }
}

/// The mark taken out of `folder`, back in use after a restore was put back.
pub(super) fn unmark(folder: &Path) {
    let mark = folder.join(ASIDE_MARK);
    if let Err(e) = std::fs::remove_file(&mark)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("{}: not removed: {e}", mark.display());
    }
}

/// The folders restores set aside beside the data folder `root` and the data files' folder
/// `files`, by name: none when there are none (or their folders can't be read).
pub fn set_aside_folders(root: &Path, files: &Path) -> Vec<PathBuf> {
    let (root, files) = (absolute(root), absolute(files));
    let mut found: Vec<PathBuf> = Vec::new();
    for of in [&root, &files] {
        let Some(dir) = of.parent().and_then(|p| std::fs::read_dir(p).ok()) else { continue };
        for entry in dir.take(ENTRIES_MAX).flatten() {
            let path = entry.path();
            if found.len() < LISTED_MAX && !found.contains(&path) && set_aside_by_restore(&path, of, &root, &files) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Delete `folder`, one a restore set aside beside the data folder `root` or the data files'
/// folder `files`: refused for any other.
pub fn delete_set_aside(root: &Path, files: &Path, folder: &Path) -> Result<(), BackupFailure> {
    let (root, files) = (absolute(root), absolute(files));
    let plain = folder.is_absolute() && folder.components().all(|c| matches!(c, Component::Normal(_) | Component::RootDir | Component::Prefix(_)));
    if !plain || ![&root, &files].into_iter().any(|of| set_aside_by_restore(folder, of, &root, &files)) {
        return Err(BackupFailure::NotSetAside(folder.to_path_buf()));
    }
    std::fs::remove_dir_all(folder).map_err(io(folder))?;
    log::info!("a folder a restore set aside is deleted");
    Ok(())
}

/// Whether `path` is a folder a restore set aside beside `of` (the data folder or the data
/// files' folder): named for it, a folder and not a link, marked, and neither in use.
fn set_aside_by_restore(path: &Path, of: &Path, root: &Path, files: &Path) -> bool {
    restores_name(path, of, ASIDE)
        && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
        && std::fs::symlink_metadata(path.join(ASIDE_MARK)).is_ok_and(|m| m.is_file())
        && !within(root, path)
        && !within(files, path)
}
