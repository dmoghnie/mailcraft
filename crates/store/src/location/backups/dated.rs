//! A dated backup, made inside a folder chosen to keep backups in: built in a hidden folder
//! (`.<name>.partial`) and given its name only once `backup.json` is written and everything in
//! it is flushed to the disk (`durable.rs`), so it appears whole or not at all, even after a
//! power cut; then the newest few of its set are kept (`retention.rs`). The folder
//! it goes in has to be there already: it's never made, so a drive not plugged in leaves its
//! empty mount point on the system's drive empty.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::copy::{Run, fill, now_s, write_manifest};
use super::durable::{flush_folder, flush_folders};
use super::locked::Lock;
use super::manifest::Marks;
use super::retention::{BackupName, clear_partials, free_name, partial_name, prune, remove_partial};
use super::*;
use crate::Store;

/// The longest a backups' set id is.
const SET_MAX: usize = 64;

/// What a dated backup is of, where it goes, and how many of its set are kept.
#[derive(Debug, Clone, Copy)]
pub struct Dated<'a> {
    /// The data folder, and the data files' folder.
    pub root: &'a Path,
    pub files: &'a Path,
    /// The folder backups are kept in, there already.
    pub parent: &'a Path,
    /// Its name, as [`super::backup_name`] makes it (no number).
    pub name: &'a str,
    /// How many backups of its set are kept, this one with them (at least 1).
    pub keep: usize,
    /// The set: this data folder's backups, as no other computer's are.
    pub set: &'a str,
    /// Made on a schedule, not asked for.
    pub scheduled: bool,
    /// The data folder's top-level files never copied besides those it never copies.
    pub leave_out: &'a [&'a str],
    /// The password it's locked with, when it's locked (`locked.rs`).
    pub password: Option<&'a Password>,
}

/// A dated backup made: where it is, what's in it, and which older ones of its set were removed
/// or left (they hold something no backup made, or can't be told to be finished).
#[derive(Debug)]
pub struct Made {
    pub path: PathBuf,
    pub backed: Backed,
    pub pruned: Vec<PathBuf>,
    pub left: Vec<PathBuf>,
}

/// Whether `set` is a plain id: ASCII letters, digits and `-`.
pub(super) fn plain_set(set: &str) -> bool {
    !set.is_empty() && set.len() <= SET_MAX && set.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A new dated backup of `dated.root` and `dated.files` in `dated.parent`: the data files
/// `store` has open copied as each was at one moment, while it goes on writing them (none, in a
/// process without the store open: each is copied a file at a time). `go_on` hears how far it
/// has come, and stops it by saying no until it's named. Whatever way it fails, nothing of it is
/// left, and no older backup is removed.
pub fn back_up_into(dated: &Dated<'_>, store: Option<&Store>, go_on: &mut dyn FnMut(Progress) -> bool) -> Result<Made, BackupFailure> {
    if BackupName::parse(dated.name).is_none_or(|n| n.number.is_some()) {
        return Err(BackupFailure::BadName(dated.name.to_string()));
    }
    if !plain_set(dated.set) {
        return Err(BackupFailure::BadSet);
    }
    if !dated.root.is_dir() {
        return Err(BackupFailure::NotDataFolder(dated.root.to_path_buf()));
    }
    if !std::fs::metadata(dated.parent).is_ok_and(|m| m.is_dir()) {
        return Err(BackupFailure::FolderMissing(dated.parent.to_path_buf()));
    }
    let partial = dated.parent.join(partial_name(dated.name));
    // Compared as the file system has them (`within`).
    if within(&partial, dated.root) || within(&partial, dated.files) {
        return Err(BackupFailure::InsideDataFolder);
    }
    // One this set began and never finished, perhaps under this very name.
    let mut left = clear_partials(dated.parent, dated.set).left;
    std::fs::create_dir(&partial).map_err(io(&partial))?;
    let (backed, work) = match make(dated, &partial, store, go_on) {
        Ok(made) => made,
        Err(failure) => {
            remove_partial(&partial);
            return Err(failure);
        }
    };
    // Its files are flushed as they're written: their names too, before it's named.
    flush_folders(&partial);
    let Some(path) = free_name(dated.parent, dated.name) else {
        remove_partial(&partial);
        return Err(BackupFailure::Io { path: dated.parent.join(dated.name), error: std::io::ErrorKind::AlreadyExists.into() });
    };
    if let Err(error) = std::fs::rename(&partial, &path) {
        remove_partial(&partial);
        return Err(BackupFailure::Io { path, error });
    }
    // Its name made to last before any older backup is removed for it.
    flush_folder(dated.parent);
    // Named, it's made: a stop said now changes nothing.
    let _ = go_on(Progress { phase: Phase::Pruning, work });
    let pruned = prune(dated.parent, dated.set, dated.keep.max(1), &path);
    // A folder found left at the start is found again by the pruning: said once.
    for folder in pruned.left {
        if !left.contains(&folder) {
            left.push(folder);
        }
    }
    Ok(Made { path, backed, pruned: pruned.pruned, left })
}

/// The backup made in `partial`, `backup.json` last, its mark removed: what's in it, and how
/// much that was.
fn make(dated: &Dated<'_>, partial: &Path, store: Option<&Store>, go_on: &mut dyn FnMut(Progress) -> bool) -> Result<(Backed, Work), BackupFailure> {
    make_private_dir(partial)?;
    let mark = mark(partial, dated.set)?;
    let marks = || Marks { set: dated.set, scheduled: dated.scheduled };
    let lock = dated.password.map(|p| Lock::new(p, now_s(), Some(marks()))).transpose()?;
    let mut run = Run::new(go_on, store, dated.files).locked(lock.as_ref(), partial);
    let backed = fill(dated.root, dated.files, partial, dated.leave_out, &mut run)?;
    run.phase = Phase::Finishing;
    if !run.tell() {
        return Err(BackupFailure::Stopped);
    }
    write_manifest(partial, &backed, Some(marks()), lock.as_ref())?;
    // Removed while it's still locked, so another backup of the set never finds it there and
    // not locked, and takes this one for one left unfinished (one that locked it a moment before
    // finds it gone: `retention.rs`). Then let go of: a file open in the folder may keep it from
    // being renamed. (Windows removes a file open as std opens it, its name gone once it's shut.)
    let mark_path = partial.join(PARTIAL_MARK);
    std::fs::remove_file(&mark_path).map_err(io(&mark_path))?;
    drop(mark);
    Ok((backed, run.work()))
}

/// The mark saying which set the backup being made in `partial` is of, held locked while it's
/// made: a folder like it whose mark isn't locked was left by a backup that never finished.
/// On a drive that can't lock files nothing tells whether it's still being made, so such a
/// folder left behind is never removed, only said to be left.
fn mark(partial: &Path, set: &str) -> Result<File, BackupFailure> {
    let path = partial.join(PARTIAL_MARK);
    let mut file = File::options().read(true).write(true).create_new(true).open(&path).map_err(io(&path))?;
    file.write_all(set.as_bytes()).map_err(io(&path))?;
    if let Err(e) = file.try_lock() {
        log::info!("{}: not locked: {e}", path.display());
    }
    Ok(file)
}
