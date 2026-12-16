//! A backup restored from the window (`backup.restore`): checked now, as `mailcraft-cli restore`
//! checks it, and brought back the next time MailCraft starts, before anything opens, over the
//! data folder and data files' folder in use, which are set aside beside them
//! (`mailcraft_store::location::backups::restore`). Until then it can be called off
//! (`backup.cancelRestore`), and `backup.status` says it's waiting. Once it's done,
//! `backup.status` lists the folders restores set aside, and `backup.deleteSetAside` deletes one
//! (gap 20): only one MailCraft set aside itself.
//!
//! A backup locked with a password is opened with it now; the password is kept in the system's
//! keychain until the start that restores it ([`Job::SaveBackupPassword`], as
//! [`BackupKey::Restore`]), and forgotten when the restore is called off.

use std::path::Path;

use mailcraft_model::job::Secret;
use mailcraft_store::location::backups::Password;

use super::*;

impl Session {
    /// Ask for the backup in `folder` (an absolute path) to be brought back at the next start,
    /// a locked one opened with `password`: refused where there are no backups, when it isn't a
    /// backup MailCraft can restore, or when a locked one's password isn't given or isn't its
    /// own. One asked for before is replaced. What `backup.status` says then.
    pub fn ask_restore(&mut self, folder: &str, password: Option<&str>) -> CmdResult {
        let store = self.store.as_ref().filter(|_| self.backs_up_folder());
        let store = store.ok_or_else(|| CmdError::Failed("backups of a data folder aren't made here".into()))?;
        let from = Path::new(folder);
        if !from.is_absolute() {
            return Err(CmdError::Params("`folder` must be the full path of a backup's folder".into()));
        }
        let given = password.map(Password::new);
        let pending = store.ask_restore(from, self.clock.now, given.as_ref()).map_err(|e| CmdError::Failed(e.to_string()))?;
        // Kept for the start (or a password kept for one asked before, forgotten).
        let kept = given.filter(|_| pending.locked).map(|p| Secret(p.text().to_string()));
        self.jobs.push(Job::SaveBackupPassword { key: BackupKey::Restore, password: kept });
        log::info!("a restore from a backup is asked for at the next start");
        Ok(self.backup_status())
    }

    /// Whether the backup in `folder` is locked with a password: the window asks for it before
    /// [`Session::ask_restore`].
    pub fn backup_is_locked(&self, folder: &str) -> bool {
        mailcraft_store::location::backups::backup_locked(Path::new(folder))
    }

    /// Call off the restore asked for, if one is waiting. What `backup.status` says then.
    pub fn cancel_restore(&mut self) -> CmdResult {
        let store = self.store.as_ref().filter(|_| self.backs_up_folder());
        let store = store.ok_or_else(|| CmdError::Failed("backups of a data folder aren't made here".into()))?;
        if store.cancel_restore().map_err(|e| CmdError::Failed(e.to_string()))? {
            self.jobs.push(Job::SaveBackupPassword { key: BackupKey::Restore, password: None });
        }
        Ok(self.backup_status())
    }

    /// Delete `folder` (an absolute path), one a restore set aside beside the data folder or the
    /// data files' folder: refused for any other. What `backup.status` says then.
    pub fn delete_set_aside(&mut self, folder: &str) -> CmdResult {
        let store = self.store.as_ref().filter(|_| self.backs_up_folder());
        let store = store.ok_or_else(|| CmdError::Failed("backups of a data folder aren't made here".into()))?;
        let folder = Path::new(folder);
        if !folder.is_absolute() {
            return Err(CmdError::Params("`folder` must be the full path of a folder a restore set aside".into()));
        }
        store.delete_set_aside(folder).map_err(|e| CmdError::Failed(e.to_string()))?;
        Ok(self.backup_status())
    }

    /// The folders restores set aside, for [`Session::backup_status`]: their full paths.
    pub(super) fn set_aside_json(&self) -> serde_json::Value {
        let store = self.store.as_ref().filter(|_| self.backs_up_folder());
        let folders = store.map(mailcraft_store::Store::set_aside_folders).unwrap_or_default();
        folders.iter().map(|f| serde_json::Value::from(f.to_string_lossy())).collect()
    }

    /// The restore waiting for the next start, for [`Session::backup_status`]: its backup's folder
    /// and when it was asked for; null when none is.
    pub(super) fn restore_json(&self) -> serde_json::Value {
        let pending = self.store.as_ref().filter(|_| self.backs_up_folder()).and_then(mailcraft_store::Store::pending_restore);
        match pending {
            Some(p) => serde_json::json!({ "from": p.from.to_string_lossy(), "asked": p.asked }),
            None => serde_json::Value::Null,
        }
    }
}
