//! The schedule the data folder keeps (`backups.json`): read as backups are decided on, written
//! as one begins (when it was tried, and the set kept) and as it ends (made, or failed). When a
//! scheduled backup is due, when it's made without MailCraft being left alone, and when it's
//! overdue enough for the window to say so.

use std::path::Path;

use mailcraft_model::dates;
use mailcraft_model::job::{BackupAsk, BackupKey, BackupLock, Secret};
use mailcraft_store::location::backups::{BackupName, Every, KEEP_MAX, LastBackup, Schedule, backup_name, usable_folder};

use super::*;

const DAY_S: i64 = 86_400;
/// A schedule this many periods without a backup made is overdue: the window says so.
const OVERDUE_PERIODS: i64 = 3;

/// How long between backups, in seconds: none when they're off.
fn period_s(every: Every) -> Option<i64> {
    match every {
        Every::Off => None,
        Every::Day => Some(DAY_S),
        Every::Week => Some(7 * DAY_S),
    }
}

/// How long before `now` the last backup was made: none when none was. One dated after `now`
/// (the clock was wrong then, or is now) is taken as made long ago, so it never holds the
/// schedule off.
fn since_made(s: &Schedule, now: i64) -> Option<i64> {
    s.last_ok.as_ref().map(|l| if l.at > now { i64::MAX } else { now.saturating_sub(l.at) })
}

/// Whether the schedule's backup is due at `now`: it's on, has a folder, and a period has gone
/// by since the last was made (or none was).
fn due(s: &Schedule, now: i64) -> bool {
    let Some(period) = period_s(s.every).filter(|_| s.folder.is_some()) else { return false };
    since_made(s, now).is_none_or(|since| since >= period)
}

/// Whether it's due and made without waiting for MailCraft to be left alone: none was ever made
/// (the person has just turned it on), or it's been due a whole period already.
fn made_anyway(s: &Schedule, now: i64) -> bool {
    let Some(period) = period_s(s.every) else { return false };
    due(s, now) && since_made(s, now).is_none_or(|since| since >= period.saturating_mul(2))
}

/// Whether no backup has been made for [`OVERDUE_PERIODS`] periods.
fn overdue(s: &Schedule, now: i64) -> bool {
    let Some(period) = period_s(s.every).filter(|_| s.folder.is_some()) else { return false };
    since_made(s, now).is_some_and(|since| since >= period.saturating_mul(OVERDUE_PERIODS))
}

/// Whether the last backup's failure still holds the next off at `now`.
fn waiting_after_failure(s: &Schedule, now: i64) -> bool {
    s.last_failure.is_some_and(|failed| (0..BACKUP_RETRY_AFTER_S).contains(&now.saturating_sub(failed)))
}

/// `folder` as a backup's folder: an absolute path.
fn checked_folder(folder: &str) -> Result<String, CmdError> {
    if usable_folder(folder) { Ok(folder.to_string()) } else { Err(CmdError::Params("`folder` must be the full path of a folder".into())) }
}

impl Session {
    /// The data folder's schedule: none where there are no backups, or when it can't be read
    /// now (said in the log).
    fn kept_schedule(&self) -> Option<Schedule> {
        let store = self.store.as_ref().filter(|_| self.backs_up_folder())?;
        store.backup_schedule().unwrap_or_else(|e| {
            log::warn!("the backup schedule couldn't be read: {e}");
            None
        })
    }

    /// The schedule, for [`Session::set_backup_schedule`] and [`Session::back_up_now`]: an error
    /// when there are no backups here or it can't be read (nothing is written over then).
    fn schedule_to_change(&self) -> Result<Schedule, CmdError> {
        let unsupported = || CmdError::Failed("backups of a data folder aren't made here".into());
        let store = self.store.as_ref().filter(|_| self.backs_up_folder()).ok_or_else(unsupported)?;
        store.backup_schedule()?.ok_or_else(unsupported)
    }

    /// Back up now, into `folder` or the schedule's: the folder becomes the schedule's when it
    /// has none. Refused while a backup is made, a data file compacted, or one imported (an
    /// import's writes would outgrow what the backup notes of the files it copies).
    pub fn back_up_now(&mut self, folder: Option<&str>) -> CmdResult {
        let mut schedule = self.schedule_to_change()?;
        self.backup_may_begin()?;
        let folder = match folder {
            Some(f) => checked_folder(f)?,
            None => schedule.folder.clone().ok_or_else(|| CmdError::Params("choose the folder to back up to (`folder`)".into()))?,
        };
        if schedule.folder.is_none() {
            schedule.folder = Some(folder.clone());
        }
        let keep = schedule.keep;
        self.begin_backup(schedule, folder, keep, false)?;
        Ok(self.backup_status())
    }

    /// Back up as another program on this computer asked (`mailcraft-cli backup`, through the
    /// window's socket): a dated backup inside a folder, of the schedule's set and keeping the
    /// number asked for (the schedule's when none is); or one filling a new folder. The schedule
    /// never hears of either, as when the command makes it with MailCraft quit: a backup into
    /// another folder isn't the schedule's, and holds none of its backups off. Locked with the
    /// password handed over, or, with none, as every backup is while backups are locked: with
    /// the one kept. Refused when [`Session::back_up_now`] is, so two backups are never made at
    /// once.
    pub fn back_up_asked(&mut self, ask: &BackupAsk) -> CmdResult {
        let schedule = self.schedule_to_change()?;
        self.backup_may_begin()?;
        let (ask, password) = ask.unlocked().ok_or_else(|| CmdError::Params("a locked backup can't be locked again".into()))?;
        let lock = match password {
            Some(p) if p.0.is_empty() => return Err(CmdError::Params("a backup can't be locked with an empty password".into())),
            Some(p) => BackupLock::Given(p.clone()),
            None if schedule.locked => BackupLock::Kept,
            None => BackupLock::Open,
        };
        match ask {
            BackupAsk::Into { folder, keep } => {
                let folder = checked_folder(folder)?;
                let keep = match keep {
                    None => schedule.keep,
                    Some(k) if (1..=KEEP_MAX).contains(k) => *k,
                    Some(k) => return Err(CmdError::Params(format!("`keep` is a number from 1 to {KEEP_MAX}, not {k}"))),
                };
                let name = backup_name(&dates::civil(self.clock.now, &self.clock));
                self.start_backup(folder, name, keep, schedule.set, false, false, lock);
            }
            BackupAsk::NewFolder { folder } => {
                let folder = checked_folder(folder)?;
                self.start_backup(folder, String::new(), 1, schedule.set, false, true, lock);
            }
            BackupAsk::Locked { .. } => return Err(CmdError::Params("a locked backup can't be locked again".into())),
        }
        if let Some(r) = self.backups.running.as_mut() {
            r.asked = true;
        }
        Ok(self.backup_status())
    }

    /// Why a backup can't begin now: one is being made, a data file compacted, or one imported
    /// (an import's writes would outgrow what the backup notes of the files it copies).
    fn backup_may_begin(&self) -> Result<(), CmdError> {
        if self.backups.running.is_some() {
            return Err(CmdError::Failed("a backup is being made already".into()));
        }
        if !self.compaction.running.is_empty() {
            return Err(CmdError::Failed("a data file is being compacted; back up once that's done".into()));
        }
        if self.import_running() {
            return Err(CmdError::Failed("a data file is being imported; back up once that's done".into()));
        }
        Ok(())
    }

    /// Lock this computer's backups with `password` (kept in the system's keychain, never in a
    /// file), or, with none, stop locking them (the one kept is forgotten). Backups made before
    /// stay as they were made. What `backup.status` says then.
    pub fn lock_backups(&mut self, password: Option<&str>) -> CmdResult {
        let mut schedule = self.schedule_to_change()?;
        let password = match password {
            Some("") => return Err(CmdError::Params("`password` can't be empty".into())),
            other => other.map(|p| Secret(p.to_string())),
        };
        schedule.locked = password.is_some();
        if let Some(store) = self.store.as_ref() {
            store.save_backup_schedule(&schedule)?;
        }
        self.backups.password_error = None;
        self.jobs.push(Job::SaveBackupPassword { key: BackupKey::Backups, password });
        Ok(self.backup_status())
    }

    /// The password `key` names couldn't be kept: backups aren't locked any more (each would
    /// fail for want of it), or the restore waiting for it is called off.
    pub(in crate::session) fn password_not_kept(&mut self, key: BackupKey) {
        let Some(store) = self.store.as_ref().filter(|_| self.backs_up_folder()) else { return };
        match key {
            BackupKey::Backups => {
                if let Ok(Some(mut schedule)) = store.backup_schedule()
                    && schedule.locked
                {
                    schedule.locked = false;
                    if let Err(e) = store.save_backup_schedule(&schedule) {
                        log::warn!("backups couldn't be turned unlocked: {e}");
                    }
                }
            }
            BackupKey::Restore => {
                if let Err(e) = store.cancel_restore() {
                    log::warn!("the restore waiting for its password couldn't be called off: {e}");
                }
            }
        }
    }

    /// Change the schedule: how often, how many are kept, the folder. Turned on, it needs a
    /// folder.
    pub fn set_backup_schedule(&mut self, change: BackupChange) -> CmdResult {
        let every = match change.every.as_deref() {
            None => None,
            Some("off") => Some(Every::Off),
            Some("day") => Some(Every::Day),
            Some("week") => Some(Every::Week),
            Some(e) => return Err(CmdError::Params(format!("`every` is \"off\", \"day\" or \"week\", not `{e}`"))),
        };
        let keep = match change.keep {
            None => None,
            Some(k) => Some(
                u32::try_from(k)
                    .ok()
                    .filter(|k| (1..=KEEP_MAX).contains(k))
                    .ok_or_else(|| CmdError::Params(format!("`keep` is a number from 1 to {KEEP_MAX}, not {k}")))?,
            ),
        };
        let folder = change.folder.as_deref().map(checked_folder).transpose()?;
        let mut schedule = self.schedule_to_change()?;
        schedule.every = every.unwrap_or(schedule.every);
        schedule.keep = keep.unwrap_or(schedule.keep);
        schedule.folder = folder.or(schedule.folder);
        if schedule.every != Every::Off && schedule.folder.is_none() {
            return Err(CmdError::Params("choose the folder backups go in first (`folder`)".into()));
        }
        if let Some(store) = self.store.as_ref() {
            store.save_backup_schedule(&schedule)?;
        }
        Ok(self.backup_status())
    }

    /// The idle policy's part for backups ([`Session::data_files_idle`]): the schedule's backup
    /// begun when it's due, MailCraft is left alone for `idle_s` seconds (or it's been due a
    /// whole period), it started a while ago, and nothing else copies or fills data files.
    pub(crate) fn backups_due(&mut self, idle_s: u64) {
        let now = self.clock.now;
        if self.backups.running.is_some() || !self.backs_up_folder() || now < self.backups.held_until {
            return;
        }
        if !(BACKUP_START_AFTER_S..).contains(&now.saturating_sub(self.backups.started)) {
            return;
        }
        if self.import_running() || !self.compaction.running.is_empty() {
            return;
        }
        let Some(schedule) = self.kept_schedule() else { return };
        let Some(folder) = schedule.folder.clone().filter(|_| due(&schedule, now)) else { return };
        if waiting_after_failure(&schedule, now) || (idle_s < IDLE_AFTER_S && !made_anyway(&schedule, now)) {
            return;
        }
        let keep = schedule.keep;
        if let Err(e) = self.begin_backup(schedule, folder, keep, true) {
            log::warn!("the scheduled backup couldn't be begun: {e}");
            self.backups.held_until = now.saturating_add(BACKUP_RETRY_AFTER_S);
        }
    }

    /// Begin a backup of `schedule`'s set into `folder`, keeping `keep` of it: the schedule is
    /// kept first, with when it was tried (and its set, when it was new), then the backup is
    /// asked for, named for now.
    fn begin_backup(&mut self, mut schedule: Schedule, folder: String, keep: u32, scheduled: bool) -> Result<(), CmdError> {
        let store = self.store.as_ref().ok_or_else(|| CmdError::Failed("backups of a data folder aren't made here".into()))?;
        schedule.last_try = Some(self.clock.now);
        store.save_backup_schedule(&schedule)?;
        let name = backup_name(&dates::civil(self.clock.now, &self.clock));
        let lock = if schedule.locked { BackupLock::Kept } else { BackupLock::Open };
        self.start_backup(folder, name, keep, schedule.set, scheduled, false, lock);
        Ok(())
    }

    /// How a backup ended, kept in the schedule: made (`last_ok`, and no failure since) or
    /// failed (`last_failure`); a stopped one changes nothing. `asked`: the name it was asked
    /// for, kept when the folder it was given has another. Whether it's kept.
    pub(super) fn backup_kept(&mut self, report: &BackupReport, asked: Option<&str>) -> bool {
        if report.cancelled && report.error.is_none() {
            return true;
        }
        let Some(mut schedule) = self.kept_schedule() else { return false };
        let now = self.clock.now;
        if report.error.is_some() {
            schedule.last_failure = Some(now);
        } else {
            let made = report.path.as_deref().and_then(|p| Path::new(p).file_name()).and_then(|n| n.to_str());
            // A name the schedule wouldn't read back would leave it due again at once.
            let Some(name) = made.into_iter().chain(asked).find(|n| BackupName::parse(n).is_some()) else {
                log::warn!("a backup was made under a name that isn't a dated backup's");
                return false;
            };
            schedule.last_ok = Some(LastBackup { at: now, name: name.to_string(), files: report.files, bytes: report.bytes });
            schedule.last_failure = None;
        }
        let Some(store) = self.store.as_ref() else { return false };
        match store.save_backup_schedule(&schedule) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("how the backup went couldn't be kept: {e}");
                false
            }
        }
    }

    /// The schedule and whether its backup is due or overdue, for [`Session::backup_status`].
    pub(super) fn schedule_json(&self) -> serde_json::Value {
        let now = self.clock.now;
        let Some(s) = self.kept_schedule() else { return serde_json::json!({"schedule": null, "due": false, "overdue": false}) };
        serde_json::json!({
            "schedule": {
                "every": s.every,
                "keep": s.keep,
                "folder": s.folder,
                "lastOk": s.last_ok,
                "lastTry": s.last_try,
                "lastFailure": s.last_failure,
                "locked": s.locked,
            },
            "due": due(&s, now),
            "overdue": overdue(&s, now),
        })
    }
}
