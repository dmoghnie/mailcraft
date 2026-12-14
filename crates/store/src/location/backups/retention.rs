//! Dated backups: their names, and keeping the newest few of a set. Only what a backup of the
//! set made is ever removed: a folder with a dated backup's name, not reached through a link,
//! whose `backup.json` is a backup's and names the set; in it only the files it lists, that
//! `backup.json`, and the folders that leaves empty. Anything else in it stays, and so does the
//! folder, said to be left. A folder a backup of the set began and never finished (MailCraft
//! stopped meanwhile) is removed the same way once nothing is making it; one finished but for
//! its name may be about to be renamed, so it's only said to be left. Backups made by hand,
//! on another computer (another set) or by an older MailCraft (no set) are never touched.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::io::Read;
use std::path::{Path, PathBuf};

use mailcraft_model::dates::{Civil, month_len};

use super::locked::LOCKED;
use super::manifest::{Listed, listed_path, read_manifest};
use super::*;

/// What every dated backup's name starts with: never translated, so any MailCraft finds them.
const NAME_START: &str = "MailCraft backup ";
/// The highest number a name taken already is given another with.
const NUMBER_MAX: u32 = 999;
/// The longest a folder's mark of the set it's of is read.
const MARK_MAX: u64 = 256;

/// A dated backup's name taken apart: the local day and time it was made, to the minute, and its
/// number when a backup had that name already. ASCII, never translated, sorted by date, and
/// with no `:` (which Windows forbids): `MailCraft backup 2026-12-09 0300`, or `… 0300 (2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupName {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// 2 and up: another backup had the name first.
    pub number: Option<u32>,
}

/// The name of a backup made at local time `at`. A year past four digits is written 9999.
pub fn backup_name(at: &Civil) -> String {
    let year = u32::try_from(at.year.clamp(0, 9999)).unwrap_or(0);
    BackupName { year, month: at.month, day: at.day, hour: at.hour, minute: at.minute, number: None }.to_string()
}

impl std::fmt::Display for BackupName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{NAME_START}{:04}-{:02}-{:02} {:02}{:02}", self.year, self.month, self.day, self.hour, self.minute)?;
        match self.number {
            Some(n) => write!(f, " ({n})"),
            None => Ok(()),
        }
    }
}

impl BackupName {
    /// `name` taken apart, when it's exactly a name [`BackupName`] writes: a real day and time,
    /// and a number from 2 to [`NUMBER_MAX`] written plainly.
    pub fn parse(name: &str) -> Option<BackupName> {
        let (day, rest) = name.strip_prefix(NAME_START)?.split_once(' ')?;
        let (time, number) = match rest.split_once(' ') {
            Some((time, number)) => (time, Some(parse_number(number)?)),
            None => (rest, None),
        };
        parse_stamp(day, time, number)
    }

    /// The same name with `number`, for one taken already.
    fn numbered(self, number: u32) -> BackupName {
        BackupName { number: Some(number), ..self }
    }
}

/// `(n)` read as a name's number: 2 to [`NUMBER_MAX`], no leading zero.
fn parse_number(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('(')?.strip_suffix(')')?;
    if digits.is_empty() || digits.len() > 3 || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (2..=NUMBER_MAX).contains(&n).then_some(n)
}

/// `YYYY-MM-DD` and `HHMM` read as a real day and time.
fn parse_stamp(day: &str, time: &str, number: Option<u32>) -> Option<BackupName> {
    let digits = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    let mut parts = day.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 || time.len() != 4 || !time.is_ascii() {
        return None;
    }
    let (year, month, day) = (digits(y)?, digits(m)?, digits(d)?);
    let (hour, minute) = (digits(time.get(..2)?)?, digits(time.get(2..)?)?);
    let real = (1..=12).contains(&month) && day >= 1 && i64::from(day) <= month_len(i64::from(year), month) && hour < 24 && minute < 60;
    real.then_some(BackupName { year, month, day, hour, minute, number })
}

/// What the folder a dated backup is made in is called until it's finished.
pub(super) fn partial_name(name: &str) -> String {
    format!(".{name}.partial")
}

/// The dated backup's name a folder being made is called after, when it's one.
pub(super) fn partial_of(folder: &str) -> Option<BackupName> {
    BackupName::parse(folder.strip_prefix('.')?.strip_suffix(".partial")?)
}

/// The first of `name`, `name (2)`, `name (3)` … that nothing in `parent` has (not even a link).
pub(super) fn free_name(parent: &Path, name: &str) -> Option<PathBuf> {
    let base = BackupName::parse(name)?;
    let named = std::iter::once(base).chain((2..=NUMBER_MAX).map(|n| base.numbered(n)));
    named.map(|n| parent.join(n.to_string())).find(|path| std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
}

/// Whether `path` is a folder itself, not a link to one.
fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Whether `path` is a file itself, not a link to one.
fn real_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// What keeping the newest few did: the backups removed, and the folders left as they hold
/// something no backup made.
#[derive(Debug, Default)]
pub(super) struct Pruned {
    pub(super) pruned: Vec<PathBuf>,
    pub(super) left: Vec<PathBuf>,
}

/// The backups of `set` in `parent` past the newest `keep` (counting `current`, the one just
/// made, which always stays) removed, and every folder a backup of the set began and never
/// finished.
pub(super) fn prune(parent: &Path, set: &str, keep: usize, current: &Path) -> Pruned {
    let mut done = clear_partials(parent, set);
    let Ok(read) = std::fs::read_dir(parent) else { return done };
    let mut ours: Vec<(u64, String, PathBuf, Listed)> = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if path == current || BackupName::parse(&name).is_none() || !real_dir(&path) || !real_file(&path.join(MANIFEST)) {
            continue;
        }
        let Ok(listed) = read_manifest(&path) else { continue };
        if listed.set.as_deref() == Some(set) {
            ours.push((listed.made.unwrap_or(0), name, path, listed));
        }
    }
    // Newest first: by when each says it was made, then by name.
    ours.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
    for (_, _, path, listed) in ours.into_iter().skip(keep.saturating_sub(1)) {
        if remove_listed(&path, &listed) {
            done.pruned.push(path);
        } else {
            done.left.push(path);
        }
    }
    done
}

/// The files `listed` names in the backup `dir`, its `backup.json`, the folders that leaves
/// empty and `dir` itself removed, never through a link; whether `dir` is gone.
fn remove_listed(dir: &Path, listed: &Listed) -> bool {
    let mut folders = BTreeSet::new();
    // A locked backup's files are named only in its sealed list: those of the names it gives
    // them go (`locked/list` and a place in it), never another.
    if listed.locked.is_some() {
        remove_sealed(&dir.join(LOCKED), &mut folders);
    }
    for (path, _) in &listed.files {
        let Some((tree, rel)) = listed_path(path) else { continue };
        let target = dir.join(tree).join(rel);
        let between: Vec<&Path> = target.ancestors().skip(1).take_while(|a| *a != dir).collect();
        // A link on the way would lead out of the backup.
        if between.iter().all(|a| real_dir(a)) && real_file(&target) {
            let _ = std::fs::remove_file(&target);
        }
        folders.extend(between.into_iter().map(Path::to_path_buf));
    }
    if real_file(&dir.join(MANIFEST)) {
        let _ = std::fs::remove_file(dir.join(MANIFEST));
    }
    remove_empty(folders, dir)
}

/// The files a locked backup seals into `dir` removed, and `dir` noted in `folders`: its list,
/// and each file named by its place in it. Links, and anything else, are left.
fn remove_sealed(dir: &Path, folders: &mut BTreeSet<PathBuf>) {
    if !real_dir(dir) {
        return;
    }
    folders.insert(dir.to_path_buf());
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let name = entry.file_name();
        let sealed = name.to_str().is_some_and(|n| n == super::locked::LIST || (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
        if sealed && real_file(&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `folders` inside `dir`, deepest first, then `dir`, each removed when it's empty; whether
/// `dir` is gone.
fn remove_empty(folders: BTreeSet<PathBuf>, dir: &Path) -> bool {
    let mut folders: Vec<PathBuf> = folders.into_iter().collect();
    folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
    for folder in folders {
        if real_dir(&folder) {
            let _ = std::fs::remove_dir(&folder);
        }
    }
    let _ = std::fs::remove_dir(dir);
    std::fs::symlink_metadata(dir).is_err()
}

/// The folders in `parent` a backup of `set` began and never finished, removed once nothing is
/// making them (their mark isn't locked); those that hold something no backup made are left.
pub(super) fn clear_partials(parent: &Path, set: &str) -> Pruned {
    let mut done = Pruned::default();
    let Ok(read) = std::fs::read_dir(parent) else { return done };
    for entry in read.flatten() {
        let path = entry.path();
        if entry.file_name().to_str().and_then(partial_of).is_none() || !real_dir(&path) {
            continue;
        }
        match partial_state(&path, set) {
            Partial::Others | Partial::Busy => {}
            Partial::Unsure => done.left.push(path),
            Partial::Ours => {
                if remove_partial(&path) {
                    done.pruned.push(path);
                } else {
                    done.left.push(path);
                }
            }
        }
    }
    done
}

/// Whose a folder a backup began is, and whether it's being made still.
enum Partial {
    /// Another set's, or nothing says whose.
    Others,
    /// This set's, and being made: its mark is locked.
    Busy,
    /// This set's, but whether it's being made can't be told: its drive can't lock files, or
    /// it's finished but for its name.
    Unsure,
    /// This set's, and nothing is making it.
    Ours,
}

fn partial_state(dir: &Path, set: &str) -> Partial {
    let mark = dir.join(PARTIAL_MARK);
    if real_file(&mark) {
        let Ok(file) = File::open(&mark) else { return Partial::Others };
        let mut text = String::new();
        if (&file).take(MARK_MAX).read_to_string(&mut text).is_err() || text.trim() != set {
            return Partial::Others;
        }
        match file.try_lock() {
            // Its mark still there once locked: no backup is making it. One gone meanwhile was
            // removed by the backup making it, which then let go of it (`dated.rs`).
            Ok(()) if real_file(&mark) => return Partial::Ours,
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Partial::Busy,
            Err(TryLockError::Error(_)) => return Partial::Unsure,
        }
    }
    // Finished but for its name (its mark removed, `backup.json` written): either MailCraft
    // stopped just before it was renamed, or the backup making it is about to rename it. Nothing
    // tells which, so it's never removed, only said to be left.
    match real_file(&dir.join(MANIFEST)).then(|| read_manifest(dir).ok()).flatten() {
        Some(listed) if listed.set.as_deref() == Some(set) => Partial::Unsure,
        _ => Partial::Others,
    }
}

/// A folder a backup of this set began, removed: the files a backup copies into it (under
/// `settings/` and `files/`, never through a link), its mark, its `backup.json`, and the folders
/// that leaves empty; whether it's gone.
pub(super) fn remove_partial(dir: &Path) -> bool {
    let mut folders = BTreeSet::new();
    for tree in [SETTINGS, FILES, LOCKED] {
        remove_copied(&dir.join(tree), &mut folders);
    }
    for made in [PARTIAL_MARK, MANIFEST] {
        if real_file(&dir.join(made)) {
            let _ = std::fs::remove_file(dir.join(made));
        }
    }
    remove_empty(folders, dir)
}

/// The files under `dir` removed, and its folders noted in `folders`; links are left.
fn remove_copied(dir: &Path, folders: &mut BTreeSet<PathBuf>) {
    if !real_dir(dir) {
        return;
    }
    folders.insert(dir.to_path_buf());
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if real_dir(&path) {
            remove_copied(&path, folders);
        } else if real_file(&path) {
            let _ = std::fs::remove_file(&path);
        }
    }
}
