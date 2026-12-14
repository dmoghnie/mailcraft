//! Making a backup: what of the data folder goes, and each file copied as it was at one moment;
//! into a locked backup, each sealed as it's copied (`locked.rs`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use super::durable::flush_file;
use super::locked::{LIST, LOCKED, Lock, Sealed, Sealer};
use super::manifest::{Marks, manifest_text};
use super::*;
use crate::{Snapshot, Store};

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
/// files named in `leave_out` as well as those it never copies, locked with `password` when
/// one is given; what was copied, and anything to say about it. Each data file is copied a file
/// at a time: this process doesn't have them open.
pub fn back_up(root: &Path, files: &Path, to: &Path, leave_out: &[&str], password: Option<&Password>) -> Result<Backed, BackupFailure> {
    back_up_with(root, files, to, leave_out, None, password, &mut |_| true)
}

/// Seconds since 1970, as `backup.json` says when a backup was made.
pub(super) fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// [`back_up`], the data files `store` has open copied as each was at one moment while it goes
/// on writing them (none, in a process without the store open). `go_on` hears how far it has
/// come, and stops it by saying no. Whatever way it fails, what it put in `to` is taken away
/// again, and `to` too when it made it, with the folders above it that it made: a stopped
/// backup leaves nothing, as a dated one leaves nothing. With `password`, it's locked.
pub fn back_up_with(
    root: &Path,
    files: &Path,
    to: &Path,
    leave_out: &[&str],
    store: Option<&Store>,
    password: Option<&Password>,
    go_on: &mut dyn FnMut(Progress) -> bool,
) -> Result<Backed, BackupFailure> {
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
    let lock = password.map(|p| Lock::new(p, now_s(), None)).transpose()?;
    // `to` and the folders above it that aren't there yet, nearest first: made with it.
    let missing: Vec<&Path> = to.ancestors().take_while(|p| !p.as_os_str().is_empty() && std::fs::symlink_metadata(p).is_err()).collect();
    let made = make_private_dir(to)
        .and_then(|()| fill(root, files, to, leave_out, &mut Run::new(go_on, store, files).locked(lock.as_ref(), to)))
        .and_then(|backed| write_manifest(to, &backed, None, lock.as_ref()).map(|()| backed));
    if made.is_err() {
        take_away(to, &missing);
    }
    made
}

/// What a backup that failed put in `to` taken away: its two folders and `backup.json`, then
/// the folders it made (`made`, `to` first and upward), each only while nothing else is in it.
fn take_away(to: &Path, made: &[&Path]) {
    for folder in [SETTINGS, FILES, LOCKED] {
        let _ = std::fs::remove_dir_all(to.join(folder));
    }
    let _ = std::fs::remove_file(to.join(MANIFEST));
    for dir in made {
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
    }
}

/// `backup.json` written into `to`, listing what `backed` copied: written last, so a backup
/// without it was never finished. Locked with `lock`, the list is sealed into `locked/list`
/// first, and `backup.json` is the one the lock is bound to.
pub(super) fn write_manifest(to: &Path, backed: &Backed, marks: Option<Marks<'_>>, lock: Option<&Lock>) -> Result<(), BackupFailure> {
    let text = manifest_text(&backed.entries, &backed.outside, now_s(), marks);
    let manifest_path = to.join(MANIFEST);
    let header = match lock {
        None => text.into_bytes(),
        Some(lock) => {
            let list = to.join(LOCKED).join(LIST);
            let file = std::fs::File::create(&list).map_err(io(&list))?;
            let mut sealer = Sealer::new(lock, Sealed::List, file).map_err(io(&list))?;
            sealer.write_all(text.as_bytes()).map_err(io(&list))?;
            let file = sealer.finish().map_err(io(&list))?;
            flush_file(&file, &list).map_err(io(&list))?;
            lock.header().to_vec()
        }
    };
    let mut file = std::fs::File::create(&manifest_path).map_err(io(&manifest_path))?;
    file.write_all(&header).map_err(io(&manifest_path))?;
    flush_file(&file, &manifest_path).map_err(io(&manifest_path))
}

/// How a backup is going: told to whoever asked for it, who says whether to go on.
pub(super) struct Run<'a> {
    go_on: &'a mut dyn FnMut(Progress) -> bool,
    pub(super) phase: Phase,
    work: Work,
    /// The store whose data files are copied as each was at one moment, while it writes them.
    store: Option<&'a Store>,
    /// Its data files in the data files' folder, by name, with their accounts.
    kept: HashMap<String, String>,
    /// A locked backup's lock, and the folder its files are sealed into.
    lock: Option<(&'a Lock, PathBuf)>,
}

impl<'a> Run<'a> {
    /// A run telling `go_on`, copying the data files `store` keeps in `files` as each was at one
    /// moment (the others, and every data file without a store, a file at a time).
    pub(super) fn new(go_on: &'a mut dyn FnMut(Progress) -> bool, store: Option<&'a Store>, files: &Path) -> Run<'a> {
        let same = store.and_then(Store::data_files_dir).is_some_and(|dir| resolved(&dir) == resolved(files));
        let kept = if same {
            store
                .map(Store::data_files_kept)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(account, path)| Some((path.file_name()?.to_str()?.to_string(), account)))
                .collect()
        } else {
            HashMap::new()
        };
        Run { go_on, phase: Phase::Measuring, work: Work::default(), store: store.filter(|_| same), kept, lock: None }
    }

    /// The run sealing what it copies into the backup in `to` with `lock`, when there's one.
    pub(super) fn locked(mut self, lock: Option<&'a Lock>, to: &Path) -> Run<'a> {
        self.lock = lock.map(|lock| (lock, to.join(LOCKED)));
        self
    }

    /// Whoever asked told how far it has come; whether to go on.
    pub(super) fn tell(&mut self) -> bool {
        // A file made, or grown, since they were added up is still part of it.
        self.work.total = self.work.total.max(self.work.done);
        self.work.bytes_total = self.work.bytes_total.max(self.work.bytes_done);
        (self.go_on)(Progress { phase: self.phase, work: self.work })
    }

    /// The data files copied by the store, by name.
    #[cfg(test)]
    pub(super) fn kept_files(&self) -> Vec<&str> {
        self.kept.keys().map(String::as_str).collect()
    }

    /// How far it has come.
    pub(super) fn work(&self) -> Work {
        self.work
    }

    /// Told, and stopped when whoever asked says so.
    fn go_on(&mut self) -> Result<(), BackupFailure> {
        if self.tell() { Ok(()) } else { Err(BackupFailure::Stopped) }
    }
}

/// Copy `root` and `files` into `to` as [`back_up`] does, telling `run` how it goes.
pub(super) fn fill(root: &Path, files: &Path, to: &Path, leave_out: &[&str], run: &mut Run<'_>) -> Result<Backed, BackupFailure> {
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
    // A copy a compaction is making beside a data file is half made, written all the while, and
    // removed when the data files next open: the data file it's of is copied instead.
    let copying = |rel: &Path| rel.components().count() == 1 && rel.to_str().is_some_and(crate::packed::is_compaction_copy);
    run.phase = Phase::Measuring;
    run.go_on()?;
    let mut work = Work::default();
    measure(root, root, &skip, &mut work);
    if files.is_dir() {
        measure(files, files, &copying, &mut work);
    }
    run.work = work;
    run.phase = Phase::Copying;
    if let Some((_, dir)) = &run.lock {
        make_private_dir(dir)?;
    }
    let mut backed = Backed { notes: note.into_iter().collect(), ..Backed::default() };
    backed.outside = kept_outside(root, files);
    backed.notes.extend(backed.outside.iter().map(|name| BackupNote::KeptElsewhere(name.clone())));
    copy_tree(&Tree { base: root, to: &to.join(SETTINGS), named: SETTINGS, skip: &skip, data_files: false }, root, &mut backed, run)?;
    if files.is_dir() {
        copy_tree(&Tree { base: files, to: &to.join(FILES), named: FILES, skip: &copying, data_files: true }, files, &mut backed, run)?;
    }
    Ok(backed)
}

/// The most of the data folder's list of data files read.
const NAMES_MAX: u64 = 16 << 20;

/// The data files the data folder's list names outside `files`, by name: an Outlook data file's
/// copy kept beside it, a POP account's data file taken where it was. Never copied: the list
/// names them by their whole path, which another computer doesn't have. Only those there now
/// (an online-only account's has gone); none when the list can't be read (the data files then
/// find theirs again in their own folder, `packed/names.rs`).
pub(super) fn kept_outside(root: &Path, files: &Path) -> Vec<String> {
    let path = root.join(crate::packed::NAMES);
    let mut bytes = Vec::new();
    let read = std::fs::File::open(&path).and_then(|f| f.take(NAMES_MAX).read_to_end(&mut bytes));
    if read.is_err() {
        return Vec::new();
    }
    let Ok(names) = serde_json::from_slice::<std::collections::BTreeMap<String, String>>(&bytes) else { return Vec::new() };
    let mut outside: Vec<String> = names
        .values()
        .map(Path::new)
        .filter(|p| p.is_absolute() && p.is_file() && !within(p, files))
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .collect();
    outside.sort();
    outside
}

/// Whether a file found in a tree is left out: by its path there, or as a copy half made.
fn left_out(rel: &Path, skip: &dyn Fn(&Path) -> bool) -> bool {
    skip(rel) || rel.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".partial"))
}

/// The files under `dir` (inside `base`) a copy would take, and their sizes, added to `work`.
/// Only for telling how far a copy has come: what can't be read is left for the copy to find.
fn measure(base: &Path, dir: &Path, skip: &dyn Fn(&Path) -> bool, work: &mut Work) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(base) else { continue };
        if left_out(rel, skip) || rel.to_str().is_none() {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => measure(base, &path, skip, work),
            Ok(kind) if kind.is_file() => {
                work.total = work.total.saturating_add(1);
                work.bytes_total = work.bytes_total.saturating_add(entry.metadata().map_or(0, |m| m.len()));
            }
            _ => {}
        }
    }
}

/// A tree copied into a backup: the folder it's of, where it goes, what `backup.json` calls it,
/// what's left out (by its path inside it), and whether it's the data files' folder.
struct Tree<'a> {
    base: &'a Path,
    to: &'a Path,
    named: &'a str,
    skip: &'a dyn Fn(&Path) -> bool,
    data_files: bool,
}

/// Copy the files under `dir` (inside `tree.base`) into `tree.to`, each listed in `backed`;
/// links are left out, and what `tree.skip` says.
fn copy_tree(tree: &Tree<'_>, dir: &Path, backed: &mut Backed, run: &mut Run<'_>) -> Result<(), BackupFailure> {
    let read = std::fs::read_dir(dir).map_err(io(dir))?;
    for entry in read {
        let entry = entry.map_err(io(dir))?;
        let path = entry.path();
        let rel = path.strip_prefix(tree.base).map_err(|_| BackupFailure::Outside { path: path.clone(), base: tree.base.to_path_buf() })?;
        if left_out(rel, tree.skip) {
            continue;
        }
        let Some(text) = rel.to_str() else {
            backed.skipped.push(path.clone());
            continue;
        };
        let kind = entry.file_type().map_err(io(&path))?;
        if kind.is_dir() {
            copy_tree(tree, &path, backed, run)?;
        } else if kind.is_file() {
            run.go_on()?;
            // Locked, a file is sealed under its place in the list, and its name is only there.
            let place = u64::try_from(backed.entries.len()).unwrap_or(u64::MAX);
            let (target, seal) = match &run.lock {
                Some((_, dir)) => (dir.join(place.to_string()), Some(Sealed::File(place))),
                None => (tree.to.join(rel), None),
            };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(io(parent))?;
            }
            let account = if tree.data_files && rel.components().count() == 1 { run.kept.get(text).cloned() } else { None };
            let copied = match account {
                Some(account) => copy_data_file(&account, &path, &target, text, backed, run, seal)?,
                None => copy_counted(&path, &target, run, seal)?,
            };
            if let Some(size) = copied {
                backed.entries.push(Entry { path: format!("{}/{}", tree.named, text.replace('\\', "/")), size });
                backed.bytes = backed.bytes.saturating_add(size);
            }
            run.work.done = run.work.done.saturating_add(1);
        }
    }
    Ok(())
}

/// `from` copied to `to` a file at a time ([`copy_whole`]), told to `run` as it goes, and sealed
/// as `seal` says in a locked backup; its size, or `None` when it's gone since its folder was
/// read (a file MailCraft replaced or removed).
fn copy_counted(from: &Path, to: &Path, run: &mut Run<'_>, seal: Option<Sealed>) -> Result<Option<u64>, BackupFailure> {
    let base = run.work.bytes_done;
    let lock = run.lock.as_ref().map(|(lock, _)| *lock);
    let seal = lock.zip(seal);
    let result = copy_whole(from, to, seal, &mut |copied| {
        run.work.bytes_done = base.saturating_add(copied);
        run.tell()
    });
    match result {
        Ok(size) => {
            run.work.bytes_done = base.saturating_add(size);
            Ok(Some(size))
        }
        Err(Missing) => {
            run.work.bytes_done = base;
            Ok(None)
        }
        Err(Stopped) => Err(BackupFailure::Stopped),
        Err(Failed(e)) => Err(e),
    }
}

/// `account`'s data file `from` (named `name`) copied to `to` as it was at one moment, while the
/// store goes on writing it ([`Store::snapshot_data_file`]); byte for byte instead when files in
/// it are damaged, or when the store no longer has it but it's there. Its size, or `None` when
/// it's gone. Into a locked backup, the copy is made beside the data file first (on the drive
/// that holds it as it is: none of it goes unsealed to the backup's), then sealed into `to`.
fn copy_data_file(
    account: &str,
    from: &Path,
    to: &Path,
    name: &str,
    backed: &mut Backed,
    run: &mut Run<'_>,
    seal: Option<Sealed>,
) -> Result<Option<u64>, BackupFailure> {
    let Some(store) = run.store else { return copy_counted(from, to, run, seal) };
    let lock = run.lock.as_ref().map(|(lock, _)| *lock);
    if let Some((lock, seal)) = lock.zip(seal) {
        let beside = from.with_file_name(format!(".{name}.locking.partial"));
        // Left by a backup that stopped part way (a crash): made new.
        let _ = std::fs::remove_file(&beside);
        let copied = copy_data_file(account, from, &beside, name, backed, run, None);
        let sealed = match copied {
            Ok(Some(size)) => seal_copy(lock, seal, &beside, to, run).map(|()| Some(size)),
            other => other,
        };
        let _ = std::fs::remove_file(&beside);
        return sealed;
    }
    let base = run.work.bytes_done;
    let size = std::fs::metadata(from).map_or(0, |m| m.len());
    let made = store.snapshot_data_file(account, to, &mut |work| {
        run.work.bytes_done = base.saturating_add(work.bytes_done.min(size));
        run.tell()
    });
    run.work.bytes_done = base;
    let made = made.map_err(|e| snapshot_failure(from, e))?;
    match made {
        Snapshot::Made { size: copied } => {
            #[cfg(test)]
            SNAPSHOTS.set(SNAPSHOTS.get().saturating_add(1));
            run.work.bytes_done = base.saturating_add(size);
            Ok(Some(copied))
        }
        Snapshot::Stopped => Err(BackupFailure::Stopped),
        Snapshot::Busy => Err(BackupFailure::Busy(name.to_string())),
        Snapshot::TooMuchWritten => Err(BackupFailure::TooMuchWritten(name.to_string())),
        Snapshot::Damaged(_) => {
            let copied = copy_counted(from, to, run, None)?;
            if copied.is_some() {
                backed.notes.push(BackupNote::DamagedCopiedWhole(name.to_string()));
            }
            Ok(copied)
        }
        Snapshot::Gone => {
            let copied = copy_counted(from, to, run, None)?;
            if copied.is_none() {
                backed.notes.push(BackupNote::AccountGone(name.to_string()));
            }
            Ok(copied)
        }
    }
}

/// The copy of a data file made at `copy` sealed into `to` with `lock`, as `seal` says: stopped
/// when `run` says, a stop heard every [`STOP_EVERY`].
fn seal_copy(lock: &Lock, seal: Sealed, copy: &Path, to: &Path, run: &mut Run<'_>) -> Result<(), BackupFailure> {
    let partial = to.with_extension("partial");
    let mut source = std::fs::File::open(copy).map_err(io(copy))?;
    let sealed = copy_open(&mut source, copy, &partial, Some((lock, seal)), &mut |_| run.tell());
    match sealed {
        Ok(_) => std::fs::rename(&partial, to).map_err(io(to)),
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(match e {
                Stopped => BackupFailure::Stopped,
                Failed(e) => e,
                Missing => BackupFailure::Io { path: copy.to_path_buf(), error: std::io::ErrorKind::NotFound.into() },
            })
        }
    }
}

/// The store's failure to copy the data file `from`, as a backup's: the disk's own kind of
/// error is kept, so a drive that fills up while the copy is made is still said to be full
/// ([`std::io::ErrorKind::StorageFull`]), as it is for every other file.
pub(super) fn snapshot_failure(from: &Path, e: crate::StoreError) -> BackupFailure {
    let kind = match &e {
        crate::StoreError::Io { source, .. } => source.kind(),
        _ => std::io::ErrorKind::Other,
    };
    let error = std::io::Error::new(kind, e.to_string());
    BackupFailure::Io { path: from.to_path_buf(), error }
}

#[cfg(test)]
thread_local! {
    /// Tests: how many data files the store copied on this thread as each was at one moment.
    pub(super) static SNAPSHOTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

enum CopyError {
    Missing,
    Stopped,
    Failed(BackupFailure),
}
use CopyError::{Failed, Missing, Stopped};

/// When the open file was last changed and its size: unchanged across a copy, the copy is whole.
fn stamp(file: &std::fs::File, path: &Path) -> Result<(u64, Option<std::time::SystemTime>), CopyError> {
    let m = file.metadata().map_err(|e| Failed(io(path)(e)))?;
    Ok((m.len(), m.modified().ok()))
}

/// Where a copy is written: a file, or a file it's sealed into.
enum Out<'a> {
    Plain(std::fs::File),
    Sealed(Sealer<'a, std::fs::File>),
}

impl Out<'_> {
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            Out::Plain(f) => f.write_all(data),
            Out::Sealed(s) => s.write_all(data),
        }
    }

    /// The file written, its last chunk sealed.
    fn finish(self) -> std::io::Result<std::fs::File> {
        match self {
            Out::Plain(f) => Ok(f),
            Out::Sealed(s) => s.finish(),
        }
    }
}

/// Copy the open file `source` into a new file at `partial`, readable as `from` is, sealed as
/// `seal` says into a locked backup; its size. `go_on` hears how much is copied every
/// [`STOP_EVERY`], and stops it by saying no.
fn copy_open(
    source: &mut std::fs::File,
    from: &Path,
    partial: &Path,
    seal: Option<(&Lock, Sealed)>,
    go_on: &mut dyn FnMut(u64) -> bool,
) -> Result<u64, CopyError> {
    let failed = |e: std::io::Error| Failed(io(from)(e));
    let file = std::fs::File::create(partial).map_err(failed)?;
    let mut out = match seal {
        None => Out::Plain(file),
        Some((lock, what)) => Out::Sealed(Sealer::new(lock, what, file).map_err(|e| Failed(io(partial)(e)))?),
    };
    let mut buffer = vec![0u8; 1 << 20];
    let (mut copied, mut next) = (0u64, STOP_EVERY);
    loop {
        let n = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(failed(e)),
        };
        out.write_all(buffer.get(..n).unwrap_or_default()).map_err(failed)?;
        copied = copied.saturating_add(n as u64);
        if copied >= next {
            next = next.saturating_add(STOP_EVERY);
            if !go_on(copied) {
                return Err(Stopped);
            }
        }
    }
    let out = out.finish().map_err(|e| Failed(io(partial)(e)))?;
    out.set_permissions(source.metadata().map_err(failed)?.permissions()).map_err(failed)?;
    flush_file(&out, partial).map_err(|e| Failed(io(partial)(e)))?;
    Ok(copied)
}

/// Copy `from` to `to` as it is at one moment. The file is copied as it's open: one replaced
/// while it's copied (written whole beside it and renamed over it, as MailCraft writes its
/// settings) is still the one opened, whole; one written in place is copied again while it
/// changes as it's copied. Sealed as `seal` says into a locked backup. `go_on` hears how much of
/// it is copied, and stops it by saying no.
fn copy_whole(from: &Path, to: &Path, seal: Option<(&Lock, Sealed)>, go_on: &mut dyn FnMut(u64) -> bool) -> Result<u64, CopyError> {
    let partial = to.with_extension(format!("{}partial", to.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()));
    for attempt in 0..TRIES {
        let mut source = match std::fs::File::open(from) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Missing),
            Err(e) => return Err(Failed(io(from)(e))),
        };
        let before = stamp(&source, from)?;
        let copied = match copy_open(&mut source, from, &partial, seal, go_on) {
            Ok(copied) => copied,
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                return Err(e);
            }
        };
        if stamp(&source, from)? == before && copied == before.0 {
            std::fs::rename(&partial, to).map_err(|e| Failed(io(to)(e)))?;
            return Ok(copied);
        }
        std::thread::sleep(Duration::from_millis(100 * u64::from(attempt + 1)));
    }
    let _ = std::fs::remove_file(&partial);
    Err(Failed(BackupFailure::KeptChanging(from.to_path_buf())))
}
