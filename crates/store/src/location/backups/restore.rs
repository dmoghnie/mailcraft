//! A backup brought back from the window (gap 20): asked for while MailCraft runs
//! ([`ask_restore`]), which checks it as `mailcraft-cli restore` does and records it in a small
//! file beside the data folder (`<data folder's name> restore.json`); carried out as MailCraft
//! next starts, before anything opens the data folder, its data files or the agents' store
//! ([`apply_pending_restore`]), and only once no other program (`mailcraft-cli`, an agent's MCP
//! server) has them open: until then it waits for a later start. It can be called off until it's
//! carried out ([`cancel_restore`]).
//!
//! At the start, the backup is checked again and brought into new folders beside the data folder
//! and the data files' folder (`MailCraft restoring`, each marked as the restore's own until it's
//! done), with the same code as the command's restore ([`super::bring_in`]); only then are the
//! two folders in use renamed aside with the date (`MailCraft before restore 2026-12-14 1030`,
//! never removed by MailCraft unless the person deletes them: `restore/set_aside.rs`) and the
//! new ones renamed into their places. What a backup never
//! holds, being this computer's (where the data files were moved to, a move asked for, the backup
//! schedule, the computer it last started on), is carried over from the folder set aside. The file
//! beside the data folder says at each step what has been done, before it's done: a restore that
//! fails, or a start that stops part way (a crash, a power cut), has its folders put back as they
//! were at that start or the next, so MailCraft never starts without its data folder. Should one
//! not go back, the file stays, the next start tries again, and the window is told where they
//! are. Every path in the file is checked before anything is done with it: only folders beside
//! the data folder and the data files' folder, under the names a restore gives them, are ever
//! renamed, and only those holding the restore's mark are ever removed.
//!
//! A backup locked with a password is opened with it as it's asked for, and the file beside the
//! data folder says it's locked, never the password: the window keeps that in the system's
//! keychain until the start, which hands it to [`apply_pending_restore`].

use std::io::Read;
use std::path::{Path, PathBuf};

use mailcraft_model::dates::Civil;
use serde::{Deserialize, Serialize};

use super::manifest::{check_backup, copy_in};
use super::*;

mod set_aside;
pub use set_aside::{ASIDE_MARK, delete_set_aside, set_aside_folders};

/// What the file beside the data folder says it is.
const JOURNAL_FORMAT: &str = "mailcraft-restore-v1";
/// Added to the data folder's name for that file.
const JOURNAL_END: &str = " restore.json";
/// The most of it read: far more than a restore writes.
const JOURNAL_MAX: u64 = 64 << 10;
/// What's added to a folder's name for the new one a backup is brought into, and for the one set
/// aside.
const STAGED: &str = "restoring";
const ASIDE: &str = "before restore";
/// The highest number a name taken already is given another with.
const NUMBER_MAX: u32 = 99;
/// This computer's own files in the data folder, which a backup never holds: carried over from
/// the one set aside (where the data files were moved to, a move asked for, the schedule, and
/// the computer it last started on: without that, the start takes the restored folder for one
/// that came from another computer and turns its backup schedule off).
const CARRIED: [&str; 4] = [super::super::LOCATION, super::super::PENDING, SCHEDULE, super::super::computer::LAST_COMPUTER];
/// In each new folder a backup is brought into, from the moment it's made until the restore is
/// done: what says a folder is a restore's own, to remove when it's put back. A folder without
/// it (the one in use, never moved, or one a restore finished) is never removed.
pub(super) const MARK: &str = ".mailcraft-restoring";

/// How far a restore has come, as the file beside the data folder says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    /// Asked for: nothing done yet.
    #[default]
    Asked,
    /// Being brought into the new folders: those in use untouched.
    Copying,
    /// The folders being renamed: put back unless it's done.
    Swapping,
}

/// The file beside the data folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Journal {
    format: String,
    /// The backup's folder.
    from: PathBuf,
    /// The data folder and the data files' folder, as they were when it was asked for.
    root: PathBuf,
    files: PathBuf,
    /// When it was asked for (Unix seconds).
    asked: i64,
    #[serde(default)]
    step: Step,
    /// The new folders the backup is brought into (the data files' none when it's inside the data
    /// folder).
    #[serde(default)]
    staged_root: Option<PathBuf>,
    #[serde(default)]
    staged_files: Option<PathBuf>,
    /// Where the folders in use go: none for one that wasn't there.
    #[serde(default)]
    aside_root: Option<PathBuf>,
    #[serde(default)]
    aside_files: Option<PathBuf>,
    /// The backup is locked with a password.
    #[serde(default)]
    locked: bool,
}

/// A restore asked for, waiting for the next start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRestore {
    /// The backup's folder.
    pub from: PathBuf,
    /// When it was asked for (Unix seconds).
    pub asked: i64,
    /// The backup is locked with a password: the start needs it.
    pub locked: bool,
}

/// A restore done at this start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub from: PathBuf,
    /// How many files it brought.
    pub files: usize,
    /// The folders set aside: the data folder's, and the data files' when it was apart.
    pub aside: Vec<PathBuf>,
    /// The data files the backup left out as they were kept outside the data files' folder.
    pub outside: Vec<String>,
}

/// A restore that wasn't done at this start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRestored {
    /// The backup's folder (empty when the file beside the data folder couldn't be read).
    pub from: PathBuf,
    /// Why, in English.
    pub why: String,
    /// The folders set aside that couldn't be put back: none when everything is as it was.
    pub stuck: Vec<PathBuf>,
}

/// What a restore's start came to: none when none was asked for.
pub type RestoreOutcome = Option<std::result::Result<Restored, NotRestored>>;

/// Where a restore would stop, for the tests: they stop it there as a crash would, or have the
/// step fail as a full disk would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Point {
    /// The file says it's being copied.
    Copying,
    /// The backup is in the new folders.
    Copied,
    /// The file says the folders are being renamed.
    Swapping,
    RootAside,
    FilesAside,
    RootIn,
    FilesIn,
    /// This computer's own files carried over.
    Carried,
}

/// What happens at a [`Point`]: going on, stopping there for good (a crash), or the step failing.
/// Only the tests stop or fail one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) enum Then {
    Go,
    Crash,
    Fail,
}

/// `path` made absolute (a data folder named from where MailCraft was started, `--data mail`):
/// the file beside it and the folders a restore makes are named from it.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The file beside the data folder `root`: none when it has no parent or its name isn't text.
pub fn restore_file(root: &Path) -> Option<PathBuf> {
    let root = absolute(root);
    let name = root.file_name()?.to_str()?;
    Some(root.parent()?.join(format!("{name}{JOURNAL_END}")))
}

/// Ask for the backup in `from` to be brought back into `root` and `files` at the next start:
/// it's checked as `mailcraft-cli restore` checks it (a locked one opened with `password`), and
/// never one inside either folder (they go aside). One asked for before is replaced. Asked at
/// `now` (Unix seconds).
pub fn ask_restore(from: &Path, root: &Path, files: &Path, now: i64, password: Option<&Password>) -> Result<PendingRestore, BackupFailure> {
    let (root, files) = (&absolute(root), &absolute(files));
    if !from.is_absolute() || from.to_str().is_none() {
        return Err(BackupFailure::NotABackup { folder: from.to_path_buf(), error: std::io::ErrorKind::InvalidInput.into() });
    }
    if !root.is_dir() {
        return Err(BackupFailure::NotDataFolder(root.to_path_buf()));
    }
    if within(from, root) || within(from, files) {
        return Err(BackupFailure::RestoreFromInside);
    }
    let locked = check_backup(from, password)?.locked();
    let journal_path = restore_file(root).filter(|_| root.to_str().is_some() && files.to_str().is_some() && files.file_name().is_some());
    let journal_path = journal_path.ok_or_else(|| BackupFailure::NotDataFolder(root.to_path_buf()))?;
    let journal = Journal {
        format: JOURNAL_FORMAT.into(),
        from: from.to_path_buf(),
        root: root.to_path_buf(),
        files: files.to_path_buf(),
        asked: now,
        step: Step::Asked,
        staged_root: None,
        staged_files: None,
        aside_root: None,
        aside_files: None,
        locked,
    };
    save(&journal_path, &journal)?;
    Ok(PendingRestore { from: journal.from, asked: now, locked })
}

/// The restore asked for, waiting for the next start of `root`'s MailCraft: none when there's
/// none (or its file can't be read).
pub fn pending_restore(root: &Path) -> Option<PendingRestore> {
    let root = absolute(root);
    let journal = read_journal(&restore_file(&root)?, &root).ok()??;
    (journal.step == Step::Asked).then_some(PendingRestore { from: journal.from, asked: journal.asked, locked: journal.locked })
}

/// Call off the restore asked for: whether one was waiting. One begun (only ever at a start) is
/// left for that start to finish or put back.
pub fn cancel_restore(root: &Path) -> Result<bool, BackupFailure> {
    let root = absolute(root);
    let Some(path) = restore_file(&root) else { return Ok(false) };
    match read_journal(&path, &root) {
        Ok(Some(j)) if j.step == Step::Asked => {}
        _ => return Ok(false),
    }
    std::fs::remove_file(&path).map_err(io(&path))?;
    Ok(true)
}

/// Carry out the restore asked for, as MailCraft starts on `root` (at local time `at`), before
/// anything opens it, its data files or the agents' store: what it came to, none when none was
/// asked for. One a start before stopped part way is put back. A locked backup is opened with
/// `password` (the one kept as it was asked for): without it, or with another, it isn't
/// restored, and everything stays as it is.
pub fn apply_pending_restore(root: &Path, at: &Civil, password: Option<&Password>) -> RestoreOutcome {
    apply_with(root, at, password, &mut |_| Then::Go)
}

/// [`apply_pending_restore`], `hook` saying what happens at each [`Point`].
pub(super) fn apply_with(root: &Path, at: &Civil, password: Option<&Password>, hook: &mut dyn FnMut(Point) -> Then) -> RestoreOutcome {
    let root = absolute(root);
    let path = restore_file(&root)?;
    let journal = match read_journal(&path, &root) {
        Ok(None) => return None,
        Ok(Some(j)) => j,
        Err(why) => {
            // Nothing in it is acted on: it's set aside, so a damaged one isn't read at every start.
            let _ = std::fs::rename(&path, path.with_extension("json.damaged"));
            log::warn!("{}: {why}; set aside", path.display());
            return Some(Err(NotRestored { from: PathBuf::new(), why, stuck: Vec::new() }));
        }
    };
    Some(match journal.step {
        Step::Asked => restore(&path, journal, at, password, hook),
        // Finished, but for its record (and perhaps a mark): nothing to undo or say.
        Step::Swapping if finished(&journal) => {
            log::warn!("{}: a restore finished at an earlier start left its record; removed", path.display());
            unmark(&journal.root, &journal.files);
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Step::Copying | Step::Swapping => {
            log::warn!("a restore from {} stopped part way at the last start: put back", journal.from.display());
            Err(put_back(&path, &journal, "MailCraft stopped while it was restoring the backup".into()))
        }
    })
}

/// The restore `journal` asks for, done: checked, copied into new folders, and those swapped
/// with the ones in use. Put back on any failure.
fn restore(
    path: &Path,
    mut journal: Journal,
    at: &Civil,
    password: Option<&Password>,
    hook: &mut dyn FnMut(Point) -> Then,
) -> std::result::Result<Restored, NotRestored> {
    let not = |journal: &Journal, why: String| NotRestored { from: journal.from.clone(), why, stuck: Vec::new() };
    // Checked again: the drive may have gone, or the backup changed, since it was asked for.
    let checked = match check_backup(&journal.from, password) {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(path);
            return Err(not(&journal, e.to_string()));
        }
    };
    let (root, files) = (journal.root.clone(), journal.files.clone());
    // Set aside under another program that has them open, its writes would go on into the folder
    // set aside, and those it makes by name into the restored one: left for the next start.
    if let Some(open) = open_elsewhere(&root, &files) {
        log::warn!("{}: open in another program; the restore waits for the next start", open.display());
        return Err(not(
            &journal,
            format!(
                "{} is open in another program (mailcraft-cli, or an agent's): close it, and the backup is restored the next time MailCraft starts",
                open.display()
            ),
        ));
    }
    let inside = files.starts_with(&root);
    journal.staged_root = free_sibling(&root, STAGED);
    journal.staged_files = if inside { None } else { free_sibling(&files, STAGED) };
    let Some(staged_root) = journal.staged_root.clone().filter(|_| inside || journal.staged_files.is_some()) else {
        let _ = std::fs::remove_file(path);
        return Err(not(&journal, "no free name for the folder to restore into".into()));
    };
    let staged_files = match (&journal.staged_files, files.strip_prefix(&root)) {
        (Some(f), _) => f.clone(),
        (None, Ok(rel)) => staged_root.join(rel),
        (None, Err(_)) => staged_root.clone(),
    };
    journal.step = Step::Copying;
    if let Err(e) = save(path, &journal) {
        let _ = std::fs::remove_file(path);
        return Err(not(&journal, e.to_string()));
    }
    let failed = |journal: &Journal, why: String| Err(put_back(path, journal, why));
    match step(hook, Point::Copying, Ok::<(), String>(())) {
        Some(Ok(())) => {}
        Some(Err(why)) => return failed(&journal, why),
        None => return Err(not(&journal, crashed())),
    }
    let copied = marked_new(&staged_root)
        .and_then(|()| if inside { Ok(()) } else { marked_new(&staged_files) })
        .and_then(|()| copy_in(&checked, &staged_root, &staged_files).map(|_| ()).map_err(|e| e.to_string()));
    match step(hook, Point::Copied, copied) {
        Some(Ok(())) => {}
        Some(Err(why)) => return failed(&journal, why),
        None => return Err(not(&journal, crashed())),
    }
    let stamp = stamp(at);
    let aside_name = format!("{ASIDE} {stamp}");
    journal.aside_root = root.exists().then(|| free_sibling(&root, &aside_name)).flatten();
    journal.aside_files = if inside { None } else { files.exists().then(|| free_sibling(&files, &aside_name)).flatten() };
    if (root.exists() && journal.aside_root.is_none()) || (!inside && files.exists() && journal.aside_files.is_none()) {
        return failed(&journal, "no free name to set MailCraft's folders aside under".into());
    }
    journal.step = Step::Swapping;
    if let Err(e) = save(path, &journal) {
        return failed(&journal, e.to_string());
    }
    if step(hook, Point::Swapping, Ok::<(), String>(())).is_none() {
        return Err(not(&journal, crashed()));
    }
    let mut moves: Vec<(Point, PathBuf, PathBuf)> = Vec::new();
    if let Some(aside) = &journal.aside_root {
        moves.push((Point::RootAside, root.clone(), aside.clone()));
    }
    if let Some(aside) = &journal.aside_files {
        moves.push((Point::FilesAside, files.clone(), aside.clone()));
    }
    moves.push((Point::RootIn, staged_root.clone(), root.clone()));
    if let Some(staged) = &journal.staged_files {
        moves.push((Point::FilesIn, staged.clone(), files.clone()));
    }
    for (point, from, to) in moves {
        let renamed = std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()));
        match step(hook, point, renamed) {
            Some(Ok(())) => {}
            Some(Err(why)) => return failed(&journal, why),
            None => return Err(not(&journal, crashed())),
        }
    }
    match step(hook, Point::Carried, carry_over(journal.aside_root.as_deref(), &root)) {
        Some(Ok(())) => {}
        Some(Err(why)) => return failed(&journal, why),
        None => return Err(not(&journal, crashed())),
    }
    // Done: the new folders are no longer the restore's to remove, and the renames are on the
    // disk before the record that they're to be undone goes.
    unmark(&root, &files);
    // The folders set aside are now MailCraft's to delete, when the person asks.
    for aside in journal.aside_root.iter().chain(journal.aside_files.iter()) {
        set_aside::mark(aside);
    }
    for parent in [root.parent(), files.parent()].into_iter().flatten() {
        super::durable::flush_folder(parent);
    }
    if let Err(e) = std::fs::remove_file(path) {
        // Done all the same: at the next start it's put back, and nothing is lost.
        log::warn!("{}: not removed: {e}", path.display());
    }
    let aside: Vec<PathBuf> = journal.aside_root.iter().chain(journal.aside_files.iter()).cloned().collect();
    log::info!("restored {} files from {}; the folders before are set aside", checked.files(), journal.from.display());
    Ok(Restored { from: journal.from.clone(), files: checked.files(), aside, outside: checked.outside().to_vec() })
}

/// What another program has open in the folders a restore would set aside, the data folder
/// `root` and the data files' folder `files`: the folder layout's folders (a store on it holds
/// their lease), or a data file. The first found; none when nothing is. The window's own start
/// has opened none of them yet.
fn open_elsewhere(root: &Path, files: &Path) -> Option<PathBuf> {
    if crate::leases::folders_held(root) {
        return Some(root.to_path_buf());
    }
    crate::packed::data_file_in_use(files)
}

/// What `hook` makes of `point`, after `done`: `None` for a crash there, else how it went (a
/// failure `hook` asks for in place of one that didn't happen).
fn step<E: std::fmt::Display>(
    hook: &mut dyn FnMut(Point) -> Then,
    point: Point,
    done: std::result::Result<(), E>,
) -> Option<std::result::Result<(), String>> {
    let done = done.map_err(|e| e.to_string());
    match hook(point) {
        Then::Go => Some(done),
        Then::Crash => None,
        Then::Fail => Some(done.and(Err(format!("{point:?} failed")))),
    }
}

fn crashed() -> String {
    "stopped part way".into()
}

/// This computer's own files carried from the data folder set aside (`aside`) into the restored
/// one, `root`: those it has.
fn carry_over(aside: Option<&Path>, root: &Path) -> std::result::Result<(), String> {
    let Some(aside) = aside else { return Ok(()) };
    for name in CARRIED {
        let from = aside.join(name);
        if !from.is_file() {
            continue;
        }
        let to = root.join(name);
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(())
}

/// The restore's marks removed from the folders it brought in, now `root` and `files`: no
/// longer its own to remove.
fn unmark(root: &Path, files: &Path) {
    for folder in [root, files] {
        let mark = folder.join(MARK);
        if let Err(e) = std::fs::remove_file(&mark)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("{}: not removed: {e}", mark.display());
        }
    }
}

/// A new folder at `dir` for a backup to be brought into, marked as the restore's own.
fn marked_new(dir: &Path) -> std::result::Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir(dir).map_err(failed)?;
    let mark = dir.join(MARK);
    std::fs::File::create(&mark).and_then(|f| f.sync_all()).map_err(failed)
}

/// Whether `dir` is a folder a restore made (it holds [`MARK`]), or one it made that's still
/// empty.
fn restores_own(dir: &Path) -> bool {
    dir.join(MARK).is_file() || std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
}

/// Whether the restore `journal` records was finished, only its record left: the new folders
/// are in place of the ones in use (none left where they were made), the folders set aside are
/// there, and the restore had begun to remove its marks. Those go only once everything else is
/// done, one folder at a time: a start that stopped between the two left one folder marked and
/// the other not, and putting that back would leave the unmarked one where it is and the folder
/// set aside beside it, at every start.
fn finished(journal: &Journal) -> bool {
    let staged_gone = journal.staged_root.iter().chain(journal.staged_files.iter()).all(|s| !s.exists());
    let aside_there = journal.aside_root.iter().chain(journal.aside_files.iter()).all(|a| a.exists());
    // The folders a restore marks: the data files' only when it's apart from the data folder.
    let marked: &[&PathBuf] = if journal.staged_files.is_some() { &[&journal.root, &journal.files] } else { &[&journal.root] };
    journal.step == Step::Swapping
        && staged_gone
        && aside_there
        && [&journal.root, &journal.files].iter().all(|c| c.exists())
        && marked.iter().any(|c| !c.join(MARK).exists())
}

/// Everything a restore did undone, as `journal` says it got: the folders it made removed (only
/// those holding its [`MARK`]), the ones set aside renamed back where nothing is in their place.
/// The file is removed once they're back; kept, with the folders that didn't go back, when one
/// couldn't, so the next start tries again. `why`: why it's put back.
fn put_back(path: &Path, journal: &Journal, why: String) -> NotRestored {
    let mut stuck = Vec::new();
    let inside = journal.files.starts_with(&journal.root);
    if journal.step == Step::Swapping {
        let pairs = [(&journal.root, &journal.aside_root), (&journal.files, &journal.aside_files)];
        for (current, aside) in pairs.into_iter().take(if inside { 1 } else { 2 }) {
            // In its place, the folder the backup was brought into: removed.
            if current.exists()
                && current.join(MARK).is_file()
                && let Err(e) = std::fs::remove_dir_all(current)
            {
                log::warn!("{}: the restored folder couldn't be removed: {e}", current.display());
            }
            let Some(aside) = aside.as_ref().filter(|a| a.exists()) else { continue };
            if current.exists() {
                // Never moved, or the restore's couldn't go: the one set aside stays where it is.
                log::warn!("{}: left set aside, as {} is there", aside.display(), current.display());
                stuck.push(aside.clone());
            } else if let Err(e) = std::fs::rename(aside, current) {
                log::warn!("{}: couldn't be put back: {e}", aside.display());
                stuck.push(aside.clone());
            } else {
                // In use again: never one to delete.
                set_aside::unmark(current);
            }
        }
    }
    for staged in journal.staged_root.iter().chain(journal.staged_files.iter()) {
        if staged.exists()
            && restores_own(staged)
            && let Err(e) = std::fs::remove_dir_all(staged)
        {
            log::warn!("{}: the folder the backup was brought into couldn't be removed: {e}", staged.display());
        }
    }
    if stuck.is_empty() {
        let _ = std::fs::remove_file(path);
    }
    NotRestored { from: journal.from.clone(), why, stuck }
}

/// `at` as a folder's name has it: `2026-12-14 1030`.
fn stamp(at: &Civil) -> String {
    format!("{:04}-{:02}-{:02} {:02}{:02}", at.year.clamp(0, 9999), at.month, at.day, at.hour, at.minute)
}

/// The first of `<name> <end>`, `<name> <end> (2)` … beside `path` that nothing has.
fn free_sibling(path: &Path, end: &str) -> Option<PathBuf> {
    let (parent, name) = (path.parent()?, path.file_name()?.to_str()?);
    let base = format!("{name} {end}");
    let names = std::iter::once(base.clone()).chain((2..=NUMBER_MAX).map(|n| format!("{base} ({n})")));
    names.map(|n| parent.join(n)).find(|p| std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
}

/// Whether `named` is a folder a restore names beside `of`: in its folder, called `<of's name>
/// <end>` and perhaps a number or a date after it.
fn restores_name(named: &Path, of: &Path, end: &str) -> bool {
    let (Some(of_name), Some(name)) = (of.file_name().and_then(|n| n.to_str()), named.file_name().and_then(|n| n.to_str())) else { return false };
    named.parent() == of.parent() && named.parent().is_some() && name.starts_with(&format!("{of_name} {end}")) && !name.contains(['/', '\\'])
}

/// The file at `path`, beside the data folder `root`: none when there's none, an error when it
/// isn't one a restore writes for `root`.
fn read_journal(path: &Path, root: &Path) -> std::result::Result<Option<Journal>, String> {
    let mut text = String::new();
    match std::fs::File::open(path) {
        Ok(f) => f.take(JOURNAL_MAX).read_to_string(&mut text).map_err(|e| format!("a restore's record can't be read ({e})"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("a restore's record can't be read ({e})")),
    };
    let journal: Journal = serde_json::from_str(&text).map_err(|_| "a restore's record is damaged".to_string())?;
    checked_journal(journal, root).map(Some)
}

/// `journal` as read, when everything in it is what a restore writes for the data folder
/// `root`: its own folders, the backup's an absolute path, and the new and set-aside folders
/// beside them under the names a restore gives them.
fn checked_journal(journal: Journal, root: &Path) -> std::result::Result<Journal, String> {
    let damaged = || "a restore's record is damaged".to_string();
    if journal.format != JOURNAL_FORMAT {
        return Err("a restore's record is of another kind".into());
    }
    if journal.root != root || !journal.from.is_absolute() || !journal.files.is_absolute() || journal.files.file_name().is_none() {
        return Err(damaged());
    }
    let inside = journal.files.starts_with(&journal.root);
    let named = |p: &Option<PathBuf>, of: &Path, end: &str| p.as_deref().is_none_or(|p| restores_name(p, of, end));
    let ok = named(&journal.staged_root, &journal.root, STAGED)
        && named(&journal.staged_files, &journal.files, STAGED)
        && named(&journal.aside_root, &journal.root, ASIDE)
        && named(&journal.aside_files, &journal.files, ASIDE)
        && !(inside && (journal.staged_files.is_some() || journal.aside_files.is_some()));
    if ok { Ok(journal) } else { Err(damaged()) }
}

/// `journal` written whole at `path`, in one step.
fn save(path: &Path, journal: &Journal) -> Result<(), BackupFailure> {
    let text = serde_json::to_vec_pretty(journal).map_err(|e| BackupFailure::Io { path: path.to_path_buf(), error: std::io::Error::other(e) })?;
    crate::write_atomic(path, &text).map_err(|e| BackupFailure::Io { path: path.to_path_buf(), error: std::io::Error::other(e.to_string()) })
}

/// For the fuzz target (`fuzz/fuzz_targets/store/backup_manifest.rs`): `input` read as the file
/// beside a data folder. Whatever is taken from it names only the data folder it's beside, and
/// folders beside its two under the names a restore gives them.
#[doc(hidden)]
pub fn fuzz_restore_record(input: &[u8]) -> bool {
    let root = Path::new("/data/MailCraft");
    let Ok(text) = std::str::from_utf8(input) else { return true };
    let Ok(journal) = serde_json::from_str::<Journal>(text) else { return true };
    let Ok(j) = checked_journal(journal, root) else { return true };
    let beside = |p: &Option<PathBuf>, of: &Path| p.as_deref().is_none_or(|p| p.parent() == of.parent() && p != of);
    j.root == root
        && beside(&j.staged_root, &j.root)
        && beside(&j.aside_root, &j.root)
        && beside(&j.staged_files, &j.files)
        && beside(&j.aside_files, &j.files)
}

impl crate::Store {
    /// Ask for the backup in `from` to be brought back over this data folder and its data files
    /// at the next start ([`ask_restore`]), a locked one opened with `password`; refused for a
    /// cache with no data files' folder.
    pub fn ask_restore(&self, from: &Path, now: i64, password: Option<&Password>) -> Result<PendingRestore, BackupFailure> {
        let files = self.data_files_dir().ok_or_else(|| BackupFailure::NotDataFolder(self.root().to_path_buf()))?;
        ask_restore(from, self.root(), &files, now, password)
    }

    /// The restore asked for, waiting for the next start ([`pending_restore`]).
    pub fn pending_restore(&self) -> Option<PendingRestore> {
        self.data_files_dir().and_then(|_| pending_restore(self.root()))
    }

    /// Call off the restore asked for ([`cancel_restore`]).
    pub fn cancel_restore(&self) -> Result<bool, BackupFailure> {
        cancel_restore(self.root())
    }

    /// The folders restores set aside beside this data folder and its data files' folder
    /// ([`set_aside_folders`]): none for a cache with no data files' folder.
    pub fn set_aside_folders(&self) -> Vec<PathBuf> {
        self.data_files_dir().map(|files| set_aside_folders(self.root(), &files)).unwrap_or_default()
    }

    /// Delete `folder`, one a restore set aside ([`delete_set_aside`]).
    pub fn delete_set_aside(&self, folder: &Path) -> Result<(), BackupFailure> {
        let files = self.data_files_dir().ok_or_else(|| BackupFailure::NotSetAside(folder.to_path_buf()))?;
        delete_set_aside(self.root(), &files, folder)
    }
}
