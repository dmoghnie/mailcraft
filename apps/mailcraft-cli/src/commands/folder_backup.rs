//! `backup FOLDER`, `backup --into PARENT` and `restore FOLDER` (issue 128, fork issue 147):
//! what the CLI prints, and what only the CLI knows. The copying and restoring is the store's
//! (`location::backups`), which says what's copied and what never is.

use std::path::{Path, PathBuf};

use mailcraft_engine::model::dates::civil;
use mailcraft_engine::store::location::backups::{
    BackupFailure, Dated, KEEP_MAX, Made, back_up, back_up_into, backup_name, bring_back, kept_set, read_schedule,
};
use mailcraft_engine::store::location::computer::this_computers_id;

use super::*;

/// The open window's files for agents (its connection and its key), which a backup never
/// carries: the core is told them, so it needs nothing of craft_control's.
const LEAVE_OUT: [&str; 2] = [craft_control::agents::CONNECTION_FILE, craft_control::agents::TOKEN_FILE];

fn absolute(path: &str) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{path}: {e}"))
}

/// `backup FOLDER`: a new backup of `root` and `files` in FOLDER, which has to be new or empty;
/// `backup --into PARENT`: a dated one inside PARENT ([`backup_into`]).
pub(crate) fn backup(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    backup_on(root, files, args, &this_computers_id)
}

/// [`backup`] on the computer whose id `here` gives (asked only for `--into`).
fn backup_on(root: &Path, files: &Path, args: &Args, here: &dyn Fn() -> Option<String>) -> Result<(), String> {
    if let Some(parent) = args.opt("--into") {
        if args.positional(1).is_some() {
            return Err("backup: give either a new FOLDER or --into PARENT, not both".into());
        }
        let here = here().ok_or("backup --into: this computer's id couldn't be kept, so its backups can't be told from another computer's")?;
        return backup_into(root, files, &absolute(&parent)?, args, &here);
    }
    if args.opt("--keep").is_some() {
        return Err("backup: --keep goes with --into PARENT".into());
    }
    let to = absolute(&args.positional(1).ok_or("backup FOLDER: say which new folder to put the backup in")?)?;
    let backed = back_up(root, files, &to, &LEAVE_OUT).map_err(|e| e.to_string())?;
    for path in &backed.skipped {
        errln!("left out, as its name isn't Unicode: {}", path.display());
    }
    outln!("backed up {} files ({} MB) to {}", backed.entries.len(), backed.bytes.div_ceil(1 << 20), to.display());
    for note in &backed.notes {
        outln!("{note}");
    }
    outln!("passwords and model keys aren't in it: MailCraft asks for them again on another computer");
    Ok(())
}

/// `backup --into PARENT [--keep N]`: a dated backup made inside PARENT, which has to be there
/// already, as one of this data folder's set on this computer (`here`: the one its backup
/// schedule keeps), the same set MailCraft's own backups there are of; then the newest N of the
/// set there are kept (the schedule's number when none is given). Only backups of the set are
/// ever removed: a folder copied from another computer, which the window hasn't started on here,
/// starts a set of this computer's. The data files are copied a file at a time: this process
/// doesn't have them open.
fn backup_into(root: &Path, files: &Path, parent: &Path, args: &Args, here: &str) -> Result<(), String> {
    // Before anything is written into it: `kept_set` keeps a new set there.
    if !root.is_dir() {
        return Err(BackupFailure::NotDataFolder(root.to_path_buf()).to_string());
    }
    let set = kept_set(root, here).map_err(|e| e.to_string())?;
    let keep_default = read_schedule(root).map_err(|e| e.to_string())?.keep;
    let keep = args.number("--keep", u64::from(keep_default))?;
    if !(1..=u64::from(KEEP_MAX)).contains(&keep) {
        return Err(format!("--keep takes a number from 1 to {KEEP_MAX}"));
    }
    let c = clock();
    let name = backup_name(&civil(c.now, &c));
    let dated =
        Dated { root, files, parent, name: &name, keep: usize::try_from(keep).unwrap_or(1), set: &set, scheduled: false, leave_out: &LEAVE_OUT };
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
    outln!("passwords and model keys aren't in it: MailCraft asks for them again on another computer");
    Ok(())
}

/// `restore FOLDER`: the backup in FOLDER brought into `root` and `files`, which have to have
/// nothing in them yet.
pub(crate) fn restore(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    let from = absolute(&args.positional(1).ok_or("restore FOLDER: say which backup folder to restore")?)?;
    let brought = bring_back(&from, root, files).map_err(|e| e.to_string())?;
    outln!("restored {} files into {} and {}", brought.files, root.display(), files.display());
    for name in &brought.outside {
        outln!("{name} wasn't in the backup: it was kept outside the data files' folder; open it again if it isn't where it was");
    }
    outln!("start MailCraft: it makes the agents' store again from its backup, and asks for each password and model key");
    Ok(())
}

#[cfg(test)]
mod tests;
