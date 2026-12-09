//! Making a backup: what of the data folder goes, and each file copied as it was at one moment.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;

/// What the data folder says about the agents' store.
pub(super) struct AgentStore {
    /// Its database folder is there.
    pub(super) exists: bool,
    /// The backup MailCraft keeps of it is beside it.
    pub(super) backed_up: bool,
    /// That backup couldn't be brought up to date.
    pub(super) behind: bool,
    /// A MailCraft has it open, or stopped without closing it.
    pub(super) open: bool,
    /// MailCraft keeps that backup and marks the store open here (not yet on Windows): without
    /// those, the folder can't say whether the store's files are being written.
    pub(super) marked: bool,
}

/// Whether the agents' store's own database files are copied, and anything to say about it. Its
/// backup, beside it, is copied whenever there is one. The files are taken only when nothing
/// has them open (copied while written, they may be half of one write and half of another), and
/// then only when the backup isn't up to date: the backup opens on any kind of processor.
pub(super) fn store_copy(store: &AgentStore) -> (bool, Option<BackupNote>) {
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
pub fn back_up(root: &Path, files: &Path, to: &Path, leave_out: &[&str]) -> Result<Backed, BackupFailure> {
    if !root.is_dir() {
        return Err(BackupFailure::NotDataFolder(root.to_path_buf()));
    }
    // Compared as the file system has them: a folder named through a link, a firmlink or a bind
    // mount, or in another case on a file system that ignores case, is still the one it names.
    if within(to, root) || within(to, files) {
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
        // A copy a compaction is making beside a data file is half made, written all the while,
        // and removed when the data files next open: the data file it's of is copied instead.
        let copying = |rel: &Path| rel.components().count() == 1 && rel.to_str().is_some_and(crate::packed::is_compaction_copy);
        copy_tree(files, files, &to.join(FILES), FILES, &copying, &mut backed)?;
    }
    let listed: Vec<Value> = backed.entries.iter().map(|e| json!({"path": e.path, "size": e.size})).collect();
    let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let manifest = json!({"format": FORMAT, "made": made, "files": listed});
    let manifest_path = to.join(MANIFEST);
    std::fs::write(&manifest_path, manifest.to_string()).map_err(io(&manifest_path))?;
    Ok(backed)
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
