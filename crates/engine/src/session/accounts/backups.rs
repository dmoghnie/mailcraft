//! The session: dated backups of the data folder and its data files, made into a folder the
//! person chose (`backup.*`), by hand or on the schedule the data folder keeps in `backups.json`
//! (`mailcraft_store::location::backups`). The engine decides when one is made and keeps how it
//! goes; the store makes it, on the network layer's thread ([`Job::BackUp`]).
//!
//! A scheduled backup is asked for only by [`Session::data_files_idle`], which the window calls
//! while it has data files: `tick()` never starts one, so `mailcraft-cli`, the MCP server and the
//! phones, which tick but never say MailCraft is idle, never make one. It waits for MailCraft to
//! be left alone, unless a whole period has gone by since it was due; never in the first minutes
//! after MailCraft starts, beside an import or a compaction, nor within the hour after one
//! failed. A compaction isn't begun while a backup is made either (both copy data files), nor
//! an import (its writes, many at once, would outgrow what the backup notes of the files it
//! copies, and the backup would fail).
//!
//! Only a cache kept on disk with its data files' folder has backups: the browser's, a phone's
//! and one in memory have no schedule, and their `backup.*` commands are off.
//!
//! Backups can be locked with a password (`backup.lock`): the schedule says they are, and the
//! password goes to the system's keychain ([`Job::SaveBackupPassword`]), never to the
//! settings; the network layer's thread takes it from there as each backup begins.

use mailcraft_model::job::{BackupKey, BackupLock, BackupPhase, BackupReport, Work};

use super::*;

// A restore asked for from the window, done at the next start (native only).
#[cfg(not(target_arch = "wasm32"))]
mod restoring;
// What's read from and kept in the schedule (native only: a data folder on disk).
#[cfg(not(target_arch = "wasm32"))]
mod scheduled;

/// No scheduled backup sooner than this after MailCraft starts (seconds): starting is busy
/// enough.
pub const BACKUP_START_AFTER_S: i64 = 120;
/// After a scheduled backup failed, or one was stopped by hand, the next waits this long
/// (seconds).
pub const BACKUP_RETRY_AFTER_S: i64 = 3600;

/// Backups as this session has them: the one being made, and how the last one ended.
#[derive(Debug, Default)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub struct Backups {
    pub running: Option<BackingUp>,
    pub last: Option<BackupEnded>,
    /// When the session began (Unix seconds).
    started: i64,
    /// No scheduled backup before then: one was stopped by hand, or how one ended couldn't be
    /// kept in the schedule (so its wait after a failure would be lost).
    held_until: i64,
    /// Why a backup's password couldn't be kept in the keychain, or forgotten there, last time.
    pub password_error: Option<String>,
}

impl Backups {
    pub(crate) fn new(started: i64) -> Backups {
        Backups { started, ..Backups::default() }
    }
}

/// The backup being made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackingUp {
    pub phase: BackupPhase,
    pub work: Work,
    /// Made on the schedule (not asked for).
    pub scheduled: bool,
    /// The folder it goes in, and the name it was asked for.
    pub folder: String,
    pub name: String,
    /// Asked to stop: it says so as it ends.
    pub stopping: bool,
    /// Fills a new folder, as `mailcraft-cli backup FOLDER` asked.
    pub new_folder: bool,
    /// Asked for by another program (`mailcraft-cli backup`, through the window's socket): never
    /// the schedule's, which stays as it was however it ends, as when the command makes it with
    /// MailCraft quit.
    pub asked: bool,
}

/// How the last backup ended, and when (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupEnded {
    pub report: BackupReport,
    pub scheduled: bool,
    pub at: i64,
}

/// A change to the schedule (`backup.schedule`): each part left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupChange {
    /// "off", "day" or "week".
    pub every: Option<String>,
    pub keep: Option<u64>,
    /// An absolute path.
    pub folder: Option<String>,
}

impl Session {
    /// Whether this cache's data folder is backed up here: kept on disk with a data files'
    /// folder (never the browser's, a phone's, or one in memory).
    pub fn backs_up_folder(&self) -> bool {
        self.store.as_ref().is_some_and(|s| s.data_files_dir().is_some())
    }

    /// Stop the backup being made, if one is: nothing of it is left. One stopped so holds the
    /// schedule's next for [`BACKUP_RETRY_AFTER_S`].
    pub fn stop_backup(&mut self) -> CmdResult {
        if let Some(r) = self.backups.running.as_mut().filter(|r| !r.stopping) {
            r.stopping = true;
            self.jobs.push(Job::StopBackup);
        }
        Ok(self.backup_status())
    }

    /// Why a compaction can't begin now: a backup is being made (both copy data files).
    pub(crate) fn backup_holds_compaction(&self) -> Result<(), CmdError> {
        if self.backups.running.is_some() {
            return Err(CmdError::Failed("a backup is being made; compact once it's done".into()));
        }
        Ok(())
    }

    /// Why an import can't begin now: a backup is being made (its writes would outgrow what the
    /// backup notes of the files it copies).
    pub(crate) fn backup_holds_import(&self) -> Result<(), CmdError> {
        if self.backups.running.is_some() {
            return Err(CmdError::Failed("a backup is being made; import once it's done".into()));
        }
        Ok(())
    }

    /// Ask for a backup into `folder`, named `name`, of the set `set`, keeping `keep` of it; or,
    /// with `new_folder`, one filling `folder`. Locked as `lock` says.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    #[allow(clippy::too_many_arguments)]
    fn start_backup(&mut self, folder: String, name: String, keep: u32, set: String, scheduled: bool, new_folder: bool, lock: BackupLock) {
        let (phase, work) = (BackupPhase::Measuring, Work::default());
        let running = BackingUp { phase, work, scheduled, folder: folder.clone(), name: name.clone(), stopping: false, new_folder, asked: false };
        self.backups.running = Some(running);
        self.jobs.push(Job::BackUp { folder, name, keep, set, scheduled, new_folder, lock });
    }

    /// A backup's password kept in the keychain, or forgotten ([`Event::BackupPasswordSaved`]).
    /// Not kept, backups are no longer locked (they'd fail for want of it) and a restore waiting
    /// for it is called off: said under the Backups card, as `backup.status`'s `passwordError`.
    pub(crate) fn backup_password_saved(&mut self, key: BackupKey, error: Option<String>) {
        let Some(e) = error else {
            self.backups.password_error = None;
            return;
        };
        log::warn!("a backup's password couldn't be kept: {e}");
        self.backups.password_error = Some(e);
        #[cfg(not(target_arch = "wasm32"))]
        self.password_not_kept(key);
        #[cfg(target_arch = "wasm32")]
        let _ = key;
    }

    /// How the backup being made is going ([`Event::BackingUp`]).
    pub(crate) fn backing_up(&mut self, phase: BackupPhase, work: Work) {
        if let Some(r) = self.backups.running.as_mut() {
            (r.phase, r.work) = (phase, work);
        }
    }

    /// The backup ended ([`Event::BackedUp`]): kept in the schedule, and as the last one.
    pub(crate) fn backed_up(&mut self, report: BackupReport) {
        let running = self.backups.running.take();
        let scheduled = running.as_ref().is_some_and(|r| r.scheduled);
        // One another program asked for isn't the schedule's: the schedule stays as it was.
        let asked = running.as_ref().is_some_and(|r| r.asked);
        let stopped_by_hand = report.cancelled && running.as_ref().is_some_and(|r| r.stopping) && !asked;
        let kept = asked || self.backup_kept(&report, running.as_ref().map(|r| r.name.as_str()));
        if stopped_by_hand || (report.error.is_some() && !kept) {
            self.backups.held_until = self.clock.now.saturating_add(BACKUP_RETRY_AFTER_S);
        }
        if let Some(e) = &report.error {
            log::warn!("a backup wasn't made: {e:?}");
        }
        self.backups.last = Some(BackupEnded { report, scheduled, at: self.clock.now });
    }

    /// What's known of backups, for the window, agents and the CLI: whether they're made here,
    /// the schedule and whether a backup is due or overdue, the one being made, and how the last
    /// ended.
    pub fn backup_status(&self) -> serde_json::Value {
        let running = self
            .backups
            .running
            .as_ref()
            .map(|r| serde_json::json!({"phase": r.phase, "work": r.work, "scheduled": r.scheduled, "folder": r.folder, "stopping": r.stopping}));
        let last = self.backups.last.as_ref().map(|l| serde_json::json!({"report": l.report, "scheduled": l.scheduled, "at": l.at}));
        let mut status = self.schedule_json();
        if let Some(o) = status.as_object_mut() {
            o.insert("available".into(), self.backs_up_folder().into());
            o.insert("running".into(), running.unwrap_or_default());
            o.insert("last".into(), last.unwrap_or_default());
            o.insert("restore".into(), self.restore_json());
            o.insert("setAside".into(), self.set_aside_json());
            o.insert("passwordError".into(), self.backups.password_error.clone().into());
        }
        status
    }
}

/// Where a data folder isn't kept on disk (the browser): no schedule, and no backup made.
#[cfg(target_arch = "wasm32")]
impl Session {
    pub fn back_up_now(&mut self, _folder: Option<&str>) -> CmdResult {
        Err(CmdError::Failed("backups of a data folder aren't made here".into()))
    }

    pub fn set_backup_schedule(&mut self, _change: BackupChange) -> CmdResult {
        Err(CmdError::Failed("backups of a data folder aren't made here".into()))
    }

    pub(crate) fn backups_due(&mut self, _idle_s: u64) {}

    fn schedule_json(&self) -> serde_json::Value {
        serde_json::json!({"schedule": null, "due": false, "overdue": false})
    }

    fn backup_kept(&mut self, _report: &BackupReport, _asked: Option<&str>) -> bool {
        false
    }

    pub fn lock_backups(&mut self, _password: Option<&str>) -> CmdResult {
        Err(CmdError::Failed("backups of a data folder aren't made here".into()))
    }

    pub fn backup_is_locked(&self, _folder: &str) -> bool {
        false
    }

    pub fn ask_restore(&mut self, _folder: &str, _password: Option<&str>) -> CmdResult {
        Err(CmdError::Failed("backups of a data folder aren't made here".into()))
    }

    pub fn cancel_restore(&mut self) -> CmdResult {
        Err(CmdError::Failed("backups of a data folder aren't made here".into()))
    }

    fn restore_json(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    pub fn delete_set_aside(&mut self, _folder: &str) -> CmdResult {
        Err(CmdError::Failed("backups of a data folder aren't made here".into()))
    }

    fn set_aside_json(&self) -> serde_json::Value {
        serde_json::Value::Array(Vec::new())
    }
}
