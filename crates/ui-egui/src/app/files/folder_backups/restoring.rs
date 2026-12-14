//! A backup restored from the window (gap 20): its folder asked for, then `backup.restore`,
//! which checks it and leaves it for the next start (the window never restores one itself);
//! then the question to quit now, so it's done when MailCraft is opened again. While it waits,
//! the Backups card says so, with Cancel. How it went at the start is said once, as the window
//! opens ([`tell_restored`]).

use serde::Deserialize;

use super::*;
use crate::RestoredAtStart;

/// The restore waiting for the next start, as `backup.status` says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Waiting {
    /// The backup's folder.
    pub(crate) from: String,
    /// When it was asked for (Unix seconds).
    pub(crate) asked: i64,
}

impl MailApp {
    /// Restore a backup: its folder asked for, then checked and left for the next start; asked
    /// whether to quit now once it's waiting. Nothing is done when the folder isn't chosen; why
    /// one is refused is said as a command's failure is.
    pub(super) fn ask_restore(&mut self) {
        let Some(folder) = self.services.pick_backup_to_restore() else { return };
        if self.answer("backup.restore", json!({ "folder": folder.to_string_lossy() })).is_some() {
            self.ui.dialog = Some(Dialog::RestoreAsked);
            self.ui.dialog_for = None;
        }
    }
}

/// How the restore at this start went, said once as the window opens: done (where what was there
/// before is kept, and the data files the backup didn't hold), or not, and why.
pub(crate) fn tell_restored(session: &mut Session, restored: &RestoredAtStart) {
    match restored {
        RestoredAtStart::Done { from, aside, outside } => {
            let said = tf!(
                "The backup from {folder} is restored. What MailCraft kept before is set aside in {aside}.",
                folder = from,
                aside = aside.join(", ")
            );
            session.notice(said, false);
            if !outside.is_empty() {
                let said = tf!(
                    "Not in the backup, as they were kept outside the data files' folder: {files}. Open them again if they aren't where they were.",
                    files = outside.join(", ")
                );
                session.notice(said, true);
            }
        }
        RestoredAtStart::NotDone { from, why } if from.is_empty() => {
            session.notice(tf!("A restore wasn't done, and everything is as it was: {error}", error = i18n::error(why)), true);
        }
        RestoredAtStart::NotDone { from, why } => {
            let said = tf!("The backup from {folder} wasn't restored, and everything is as it was: {error}", folder = from, error = i18n::error(why));
            session.notice(said, true);
        }
    }
}
