//! `backup FOLDER`, `backup --into PARENT` and `restore FOLDER` (issue 128, fork issue 147):
//! what the CLI prints, and what only the CLI knows. The copying and restoring is the store's
//! (`location::backups`), which says what's copied and what never is.
//!
//! While MailCraft's window has the data folder open, `backup` asks it to make the backup
//! (`mailcraft_net::instance::backup`, through the window's socket): only the process that has
//! the data files open copies each as it was at one moment while it goes on writing them. Here,
//! a data file written all the while is copied again each time it changes, and after eight tries
//! the backup fails. With no window, or one that didn't take the ask (nothing begun there), the
//! files are copied here as before; never once the window began it.
//!
//! `--password-stdin` locks the backup with the password on the first line of stdin (the window
//! is handed it with the request; a MailCraft older than this one doesn't take such a request,
//! and the files are copied here, locked). Without it while backups are locked, the window locks
//! the backup with the password it keeps, and none is made here (only the window reads the
//! keychain). `restore` asks for a locked backup's password at the terminal, showing nothing as
//! it's typed, or takes it from stdin the same way.

use std::io::BufRead;
use std::path::{Path, PathBuf};

use mailcraft_engine::model::dates::civil;
use mailcraft_engine::model::job::{BackupAsk, BackupFailure as Failed, BackupReport, Secret};
use mailcraft_engine::store::location::backups::{
    BackupFailure, Dated, KEEP_MAX, Made, Password, back_up, back_up_into, backup_locked, backup_name, bring_back_holding, kept_set, read_schedule,
};
use mailcraft_engine::store::location::computer::this_computers_id;
use mailcraft_net::instance::backup::{Asked, ask_window};

use super::*;

/// The open window's files for agents (its connection and its key), which a backup never
/// carries: the core is told them, so it needs nothing of craft_control's.
const LEAVE_OUT: [&str; 2] = [craft_control::agents::CONNECTION_FILE, craft_control::agents::TOKEN_FILE];

fn absolute(path: &str) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{path}: {e}"))
}

/// `backup FOLDER`: a new backup of `root` and `files` in FOLDER, which has to be new or empty;
/// `backup --into PARENT`: a dated one inside PARENT ([`backup_into`]). Made by MailCraft's
/// window when it has the data folder open.
pub(crate) fn backup(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    let password = if args.flag("--password-stdin") { Some(password_from(&mut std::io::stdin().lock())?) } else { None };
    let mut window = |ask: &BackupAsk| {
        ask_window(root, ask, &mut || errln!("MailCraft is open: its window is making the backup, each data file as it was at one moment"))
    };
    backup_on(root, files, args, password.as_ref(), &this_computers_id, &mut window)
}

/// A backup's password: the first line `input` gives (`--password-stdin`). An empty one is
/// refused.
fn password_from(input: &mut dyn BufRead) -> Result<Password, String> {
    let mut line = String::new();
    input.read_line(&mut line).map_err(|e| format!("the password couldn't be read: {e}"))?;
    // Cut where it is, then moved: the password is wiped as it's dropped.
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    password_given(line)
}

/// `text` as a backup's password, wiped as it's dropped: refused when empty.
fn password_given(text: String) -> Result<Password, String> {
    let password = Password::new(text);
    if password.is_empty() { Err("no password given".into()) } else { Ok(password) }
}

/// What `restore` says as it asks for a locked backup's password at the terminal.
const ASK_PASSWORD: &str = "The backup is locked: its password, then Enter: ";

/// A locked backup's password for `restore`: read from `stdin` with `--password-stdin`, else
/// asked for at the terminal through `terminal`, which shows nothing as it's typed (never read
/// from stdin as typed, which the terminal shows and keeps in its scrollback).
fn asked_password(from_stdin: bool, stdin: &mut dyn BufRead, terminal: &mut dyn FnMut(&str) -> std::io::Result<String>) -> Result<Password, String> {
    if from_stdin {
        return password_from(stdin);
    }
    let typed = terminal(ASK_PASSWORD)
        .map_err(|e| format!("the backup is locked, and its password couldn't be asked for at a terminal ({e}): give it with --password-stdin"))?;
    password_given(typed)
}

/// The backup the arguments ask for: inside PARENT, keeping the number given (the schedule's
/// when none is), or filling a new FOLDER.
fn asked_for(args: &Args) -> Result<BackupAsk, String> {
    if let Some(parent) = args.opt("--into") {
        if args.positional(1).is_some() {
            return Err("backup: give either a new FOLDER or --into PARENT, not both".into());
        }
        let keep = match args.opt("--keep") {
            None => None,
            Some(_) => {
                let keep = u32::try_from(args.number("--keep", 0)?).ok().filter(|k| (1..=KEEP_MAX).contains(k));
                Some(keep.ok_or_else(|| format!("--keep takes a number from 1 to {KEEP_MAX}"))?)
            }
        };
        return Ok(BackupAsk::Into { folder: text(&absolute(&parent)?)?, keep });
    }
    if args.opt("--keep").is_some() {
        return Err("backup: --keep goes with --into PARENT".into());
    }
    let to = absolute(&args.positional(1).ok_or("backup FOLDER: say which new folder to put the backup in")?)?;
    Ok(BackupAsk::NewFolder { folder: text(&to)? })
}

/// A folder's path as the window is told it: Unicode, or it can't be.
fn text(path: &Path) -> Result<String, String> {
    path.to_str().map(str::to_string).ok_or_else(|| format!("{}: a folder's name has to be Unicode", path.display()))
}

/// What `backup` says when backups are locked and no password is given to lock this one with.
const LOCKED_WITHOUT_PASSWORD: &str = "backups of this data folder are locked with a password (File › Options › Data files › Backups): \
     give it with --password-stdin, so this one is locked too";

/// [`backup`] on the computer whose id `here` gives (asked only for `--into`), the window asked
/// through `window`; locked with `password` when one is given. With none while backups are
/// locked, the window locks it with the password it keeps; made here, it isn't made.
fn backup_on(
    root: &Path,
    files: &Path,
    args: &Args,
    password: Option<&Password>,
    here: &dyn Fn() -> Option<String>,
    window: &mut dyn FnMut(&BackupAsk) -> Asked,
) -> Result<(), String> {
    let plain = asked_for(args)?;
    let ask = match password {
        Some(p) => BackupAsk::Locked { backup: Box::new(plain.clone()), password: Secret(p.text().to_string()) },
        None => plain.clone(),
    };
    match window(&ask) {
        Asked::NotRunning => {}
        Asked::NotTaken(why) => errln!("MailCraft is open, but {why}: the data files are copied here instead, a file at a time"),
        Asked::Refused(why) => return Err(format!("MailCraft's window didn't make the backup: {why}")),
        Asked::Lost(why) => return Err(format!("MailCraft's window began the backup, but {why}: it says there how the backup ended")),
        Asked::Ended(report) => return made_by_window(&report, password.is_some()),
    }
    drop(ask);
    // The keychain holding the password backups are locked with is the window's to read.
    if password.is_none() && read_schedule(root).map_err(|e| e.to_string())?.locked {
        return Err(LOCKED_WITHOUT_PASSWORD.into());
    }
    match plain {
        BackupAsk::Into { folder, keep } => {
            let here = here().ok_or("backup --into: this computer's id couldn't be kept, so its backups can't be told from another computer's")?;
            backup_into(root, files, Path::new(&folder), keep, &here, password)
        }
        BackupAsk::NewFolder { folder } => backup_to(root, files, Path::new(&folder), password),
        BackupAsk::Locked { .. } => Err("backup: a locked backup can't be locked again".into()),
    }
}

/// What to say of a backup made here: whether it's locked.
fn said_locked(password: Option<&Password>) {
    match password {
        Some(_) => outln!("it's locked with the password given: without it, it can't be restored"),
        None => outln!("it isn't locked: --password-stdin locks one with a password"),
    }
}

/// `backup FOLDER` made here, a file at a time.
fn backup_to(root: &Path, files: &Path, to: &Path, password: Option<&Password>) -> Result<(), String> {
    let backed = back_up(root, files, to, &LEAVE_OUT, password).map_err(|e| e.to_string())?;
    for path in &backed.skipped {
        errln!("left out, as its name isn't Unicode: {}", path.display());
    }
    outln!("backed up {} files ({} MB) to {}", backed.entries.len(), backed.bytes.div_ceil(1 << 20), to.display());
    for note in &backed.notes {
        outln!("{note}");
    }
    said_locked(password);
    outln!("passwords and model keys aren't in it: MailCraft asks for them again on another computer");
    Ok(())
}

/// `backup --into PARENT [--keep N]`: a dated backup made inside PARENT, which has to be there
/// already, as one of this data folder's set on this computer (`here`: the one its backup
/// schedule keeps), the same set MailCraft's own backups there are of; then the newest `keep`
/// of the set there are kept (the schedule's number when none is given). Only backups of the
/// set are ever removed: a folder copied from another computer, which the window hasn't started
/// on here, starts a set of this computer's. The data files are copied a file at a time: this
/// process doesn't have them open.
fn backup_into(root: &Path, files: &Path, parent: &Path, keep: Option<u32>, here: &str, password: Option<&Password>) -> Result<(), String> {
    // Before anything is written into it: `kept_set` keeps a new set there.
    if !root.is_dir() {
        return Err(BackupFailure::NotDataFolder(root.to_path_buf()).to_string());
    }
    let set = kept_set(root, here).map_err(|e| e.to_string())?;
    let keep = match keep {
        Some(keep) => keep,
        None => read_schedule(root).map_err(|e| e.to_string())?.keep,
    };
    let c = clock();
    let name = backup_name(&civil(c.now, &c));
    let dated = Dated {
        root,
        files,
        parent,
        name: &name,
        keep: usize::try_from(keep).unwrap_or(1).max(1),
        set: &set,
        scheduled: false,
        leave_out: &LEAVE_OUT,
        password,
    };
    let Made { path, backed, pruned, left } = back_up_into(&dated, None, &mut |_| true).map_err(|e| e.to_string())?;
    for path in &backed.skipped {
        errln!("left out, as its name isn't Unicode: {}", path.display());
    }
    outln!("backed up {} files ({} MB) to {}", backed.entries.len(), backed.bytes.div_ceil(1 << 20), path.display());
    for note in &backed.notes {
        outln!("{note}");
    }
    for old in &pruned {
        outln!("removed an older backup: {}", old.display());
    }
    for old in &left {
        outln!("left an older backup, as it holds files no backup made or may still be being made: {}", old.display());
    }
    said_locked(password);
    outln!("passwords and model keys aren't in it: MailCraft asks for them again on another computer");
    Ok(())
}

/// What MailCraft's window said of the backup it made: as a backup made here is said, or why it
/// wasn't made, and whether it's locked. One asked to be `locked` (a password given) that isn't
/// is said to be plain, never passed off as locked.
fn made_by_window(report: &BackupReport, locked: bool) -> Result<(), String> {
    if let Some(failure) = &report.error {
        return Err(format!("MailCraft's window didn't make the backup: {}", failed(failure)));
    }
    if report.cancelled {
        return Err("the backup was stopped in MailCraft's window: nothing of it was kept".into());
    }
    if locked && report.path.as_deref().is_some_and(|p| !backup_locked(Path::new(p))) {
        let at = report.path.as_deref().unwrap_or_default();
        return Err(format!("MailCraft's window made the backup in {at} without locking it: delete it, quit MailCraft and back up again"));
    }
    if report.skipped > 0 {
        errln!("left out {} files, as their names aren't Unicode", report.skipped);
    }
    let to = report.path.as_deref().unwrap_or("the folder asked for");
    outln!("backed up {} files ({} MB) to {to}", report.files, report.bytes.div_ceil(1 << 20));
    for note in &report.notes {
        outln!("{note}");
    }
    for old in &report.pruned {
        outln!("removed an older backup: {old}");
    }
    for old in &report.left {
        outln!("left an older backup, as it holds files no backup made or may still be being made: {old}");
    }
    if locked {
        outln!("it's locked with the password given: without it, it can't be restored");
    } else if report.path.as_deref().is_some_and(|p| backup_locked(Path::new(p))) {
        outln!("it's locked with the password backups are locked with in MailCraft: without it, it can't be restored");
    } else {
        outln!("it isn't locked: --password-stdin locks one with a password");
    }
    outln!("passwords and model keys aren't in it: MailCraft asks for them again on another computer");
    Ok(())
}

/// Why the window didn't make a backup, in words.
fn failed(failure: &Failed) -> String {
    match failure {
        Failed::FolderMissing { folder } => format!("{folder} isn't there: plug in its drive, or choose another folder"),
        Failed::InsideDataFolder => "choose a folder outside MailCraft's data folders for the backup".into(),
        Failed::NoRoom { needs, free } => {
            format!("its drive hasn't room: it needs {} MB, and {} MB are free", needs.div_ceil(1 << 20), free / (1 << 20))
        }
        Failed::NotPermitted { path } => format!("the system didn't let MailCraft write to {path}"),
        Failed::KeptChanging { path } => format!("{path} kept changing while it was copied: try again"),
        Failed::TooMuchWritten { file } => format!("so much was written to {file} while it was copied that the backup was given up: try again later"),
        Failed::Busy { file } => format!("{file} is being made smaller: try again once that's done"),
        Failed::Disk { path, error } => format!("{path}: {error}"),
        Failed::Unsupported => "backups of a data folder aren't made there".into(),
        Failed::NoPassword => {
            "the password backups are locked with isn't in this computer's keychain: set it again in File › Options › Data files".into()
        }
        Failed::Other { error } => error.clone(),
    }
}

/// `restore FOLDER`: the backup in FOLDER brought into `root` and `files`, which have to have
/// nothing in them yet but `held`, the lock this process holds on `root` while it restores. A
/// locked one's password is asked for, or read from stdin with `--password-stdin`.
pub(crate) fn restore(root: &Path, files: &Path, held: Option<&Path>, args: &Args) -> Result<(), String> {
    let from = absolute(&args.positional(1).ok_or("restore FOLDER: say which backup folder to restore")?)?;
    let from_stdin = args.flag("--password-stdin");
    let mut password = || asked_password(from_stdin, &mut std::io::stdin().lock(), &mut |prompt| rpassword::prompt_password(prompt));
    restore_from(&from, root, files, held, &mut password)
}

/// [`restore`] of the backup in `from`, a locked one's password from `password` (asked only
/// for a locked one).
fn restore_from(
    from: &Path,
    root: &Path,
    files: &Path,
    held: Option<&Path>,
    password: &mut dyn FnMut() -> Result<Password, String>,
) -> Result<(), String> {
    let password = if backup_locked(from) { Some(password()?) } else { None };
    let brought = bring_back_holding(from, root, files, password.as_ref(), held).map_err(|e| e.to_string())?;
    outln!("restored {} files into {} and {}", brought.files, root.display(), files.display());
    for name in &brought.outside {
        outln!("{name} wasn't in the backup: it was kept outside the data files' folder; open it again if it isn't where it was");
    }
    outln!("start MailCraft: it makes the agents' store again from its backup, and asks for each password and model key");
    Ok(())
}

#[cfg(test)]
mod tests;
