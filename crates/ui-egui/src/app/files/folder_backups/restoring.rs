//! A backup restored from the window (gap 20): its folder asked for, then `backup.restore`,
//! which checks it and leaves it for the next start (the window never restores one itself);
//! then the question to quit now, so it's done when MailCraft is opened again. While it waits,
//! the Backups card says so, with Cancel. How it went at the start is said once, as the window
//! opens ([`tell_restored`]).

use mailcraft_engine::CmdError;
use serde::Deserialize;

use super::*;
use crate::RestoredAtStart;
use crate::dialogs::RestoreLockedForm;

/// What the engine says of a locked backup's password that isn't its own (the store's words,
/// `BackupFailure::WrongPassword`): said in the window's language.
pub(crate) const WRONG_PASSWORD: &str = "that isn't the backup's password";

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
    /// A locked backup's password is asked for first.
    pub(super) fn ask_restore(&mut self) {
        let Some(folder) = self.services.pick_backup_to_restore() else { return };
        let folder = folder.to_string_lossy().into_owned();
        if self.session.backup_is_locked(&folder) {
            self.ui.dialog = Some(Dialog::RestoreLocked(RestoreLockedForm { folder, ..Default::default() }));
            self.ui.dialog_for = None;
            return;
        }
        if self.answer("backup.restore", json!({ "folder": folder })).is_some() {
            self.asked_to_restore();
        }
    }

    /// The locked backup in `folder` left for the next start, opened with `password`: a wrong
    /// one (or why else it can't be) is said under the password, and the dialog stays.
    pub(crate) fn restore_locked(&mut self, folder: &str, password: &str) {
        match self.session.run("backup.restore", &json!({ "folder": folder, "password": password })) {
            Ok(_) => self.asked_to_restore(),
            Err(e) => {
                let said = match &e {
                    CmdError::Failed(m) if m == WRONG_PASSWORD => tl!("That isn't the backup's password.").to_string(),
                    CmdError::Params(m) | CmdError::Failed(m) | CmdError::Disabled(m) => m.clone(),
                    other => other.to_string(),
                };
                if let Some(Dialog::RestoreLocked(f)) = &mut self.ui.dialog {
                    f.error = Some(said);
                    f.password.clear();
                }
            }
        }
        self.ui.backups.stale = true;
    }

    /// A restore is waiting: whether to quit now is asked.
    fn asked_to_restore(&mut self) {
        self.ui.dialog = Some(Dialog::RestoreAsked);
        self.ui.dialog_for = None;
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
