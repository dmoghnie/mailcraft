//! `backup FOLDER` and `restore FOLDER` (issue 128): what the CLI prints, and what only the CLI
//! knows. The copying and restoring is the store's (`location::backups`), which says what's
//! copied and what never is.

use std::path::{Path, PathBuf};

use mailcraft_engine::store::location::backups::{back_up, bring_back};

use super::*;

/// The open window's files for agents (its connection and its key), which a backup never
/// carries: the core is told them, so it needs nothing of craft_control's.
const LEAVE_OUT: [&str; 2] = [craft_control::agents::CONNECTION_FILE, craft_control::agents::TOKEN_FILE];

fn absolute(path: &str) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{path}: {e}"))
}

/// `backup FOLDER`: a new backup of `root` and `files` in FOLDER, which has to be new or empty.
pub(crate) fn backup(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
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

/// `restore FOLDER`: the backup in FOLDER brought into `root` and `files`, which have to have
/// nothing in them yet.
pub(crate) fn restore(root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    let from = absolute(&args.positional(1).ok_or("restore FOLDER: say which backup folder to restore")?)?;
    let n = bring_back(&from, root, files).map_err(|e| e.to_string())?;
    outln!("restored {n} files into {} and {}", root.display(), files.display());
    outln!("start MailCraft: it makes the agents' store again from its backup, and asks for each password and model key");
    Ok(())
}

#[cfg(test)]
mod tests;
