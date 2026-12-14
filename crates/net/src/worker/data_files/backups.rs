//! Dated backups of the data folder and its data files ([`Job::BackUp`]), made on a thread of
//! their own ("mail-backup"), one at a time, by the store (`location::backups::back_up_into`):
//! each data file the store has open is copied as it was at one moment while its account goes
//! on syncing. The pool only runs it, tells how it goes, and stops it. One `mailcraft-cli backup
//! FOLDER` asked the window for fills a new folder instead (`location::backups::back_up_with`),
//! the same way.
//!
//! Before anything is copied, the drive the backup goes to is asked for room: what's to be
//! copied and [`LOW_SPACE`] more, so the drive isn't left full. Too little fails the backup with
//! nothing of it written and every older backup kept (they're removed only once a new one is
//! made). Progress comes at most every [`PROGRESS_EVERY`], and at once as the phase changes.
//! Stopping ([`Job::StopBackup`], or MailCraft closing) is heard between files, every 8 MiB of a
//! file and before each batch of a data file; nothing of a stopped backup is left. Whatever way
//! the thread ends, [`Event::BackedUp`] is sent: the engine never waits on a backup that died.
//!
//! A backup locked with the password kept for backups ([`BackupLock::Kept`]) has it from the
//! keychain, on its own thread, as it begins; one asked for with its own password
//! (`mailcraft-cli backup --password-stdin`) brings it. Either is wiped as the backup ends.
//! [`Job::SaveBackupPassword`] keeps one in the keychain, or forgets it.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use mailcraft_model::job::{BackupFailure as Failure, BackupKey, BackupLock, BackupPhase, BackupReport, Secret};
use mailcraft_store::location::backups::{BackupFailure, Dated, Made, Password, Progress, back_up_into, back_up_with};

use super::*;
use crate::space::{LOW_SPACE, Space};

/// Progress is sent at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// How long closing MailCraft waits for a backup to stop and take away what it had made: a
/// stop is heard within a few MiB of copying, so this is only a drive that doesn't answer.
pub(crate) const BACKUP_STOP_WAIT: Duration = Duration::from_secs(5);

/// The backup being made, the drive asked for room, and the data folder's files a backup never
/// carries besides those the store knows.
pub(crate) struct Backups {
    running: Option<BackupCtl>,
    /// The drive asked for room: the computer's own (a test may give its own).
    pub(crate) space: Arc<dyn Space>,
    leave_out: Vec<String>,
    /// Tests: heard on the backup's thread once it has answered, before the thread ends.
    #[cfg(test)]
    pub(crate) answered: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for Backups {
    fn default() -> Self {
        Backups {
            running: None,
            space: Arc::new(crate::space::Drives),
            leave_out: Vec::new(),
            #[cfg(test)]
            answered: None,
        }
    }
}

/// A backup: how it's stopped, whether it's still being made, and its thread.
struct BackupCtl {
    stop: Arc<AtomicBool>,
    /// Cleared before [`Event::BackedUp`] is sent, never after: the thread is still ending once
    /// it has answered, and a backup asked for then (a retry) is begun, not let be unanswered.
    making: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// What [`Job::BackUp`] asks for.
pub(crate) struct Asked {
    pub(crate) folder: String,
    pub(crate) name: String,
    pub(crate) keep: u32,
    pub(crate) set: String,
    pub(crate) scheduled: bool,
    /// Fill `folder`, new or empty, instead of making a dated backup inside it.
    pub(crate) new_folder: bool,
    /// Locked with a password, or a plain copy.
    pub(crate) lock: BackupLock,
}

/// What a backup's thread works with.
struct Run {
    store: Store,
    sink: Sink,
    asked: Asked,
    stop: Arc<AtomicBool>,
    space: Arc<dyn Space>,
    leave_out: Vec<String>,
    /// Where the password kept for backups is.
    creds: Arc<dyn Credentials>,
}

impl Pool {
    /// The data folder's top-level files no backup carries, besides those the store leaves out
    /// on its own: the open window's connection for agents and its key, which only the app
    /// knows the names of.
    pub fn leave_out_of_backups(&mut self, names: &[&str]) {
        self.backups.leave_out = names.iter().map(|n| (*n).to_string()).collect();
    }

    /// Make a dated backup on a thread of its own. One asked for while another is made is let
    /// be: the one being made answers, and the engine asks for one at a time.
    pub(crate) fn back_up(&mut self, asked: Asked) {
        if self.backups.running.as_ref().is_some_and(|c| c.making.load(Ordering::Acquire)) {
            log::info!("a backup is being made already: another isn't begun beside it");
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let making = Arc::new(AtomicBool::new(true));
        let ended = making.clone();
        #[cfg(test)]
        let answered = self.backups.answered.clone();
        let run = Run {
            store: self.store.clone(),
            sink: self.sink.clone(),
            asked,
            stop: stop.clone(),
            space: self.backups.space.clone(),
            leave_out: self.backups.leave_out.clone(),
            creds: self.creds.clone(),
        };
        let spawned = std::thread::Builder::new().name("mail-backup".into()).spawn(move || {
            // A panic is logged by where it happened, as on every thread; what's left of the
            // backup is a folder the next one of its set takes away.
            let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run.run()))
                .unwrap_or_else(|_| failed(Failure::Other { error: "the backup stopped unexpectedly; nothing of it was kept".into() }));
            ended.store(false, Ordering::Release);
            run.sink.emit(Event::BackedUp { report: Box::new(report) });
            #[cfg(test)]
            if let Some(answered) = answered {
                answered();
            }
        });
        match spawned {
            Ok(thread) => self.backups.running = Some(BackupCtl { stop, making, thread }),
            Err(e) => {
                log::warn!("backup: {e}");
                let report = failed(Failure::Other { error: format!("the backup couldn't be begun: {e}") });
                self.sink.emit(Event::BackedUp { report: Box::new(report) });
            }
        }
    }

    /// Keep a backup's password in the keychain as `key` says, or forget it: answered by
    /// [`Event::BackupPasswordSaved`].
    pub(crate) fn save_backup_password(&mut self, key: BackupKey, password: Option<Secret>) {
        let password = password.map(|p| Password::new(p.0)).filter(|p| !p.is_empty());
        let error = match password {
            Some(p) => self.creds.set_key(key.name(), p.text()).err(),
            None => {
                self.creds.delete_key(key.name());
                None
            }
        };
        if let Some(e) = &error {
            log::warn!("a backup's password couldn't be kept in the keychain: {e}");
        }
        self.sink.emit(Event::BackupPasswordSaved { key, error });
    }

    /// Stop the backup being made, if one is: it says so as it ends.
    pub(crate) fn stop_backup(&mut self) {
        if let Some(c) = &self.backups.running {
            c.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Stop the backup being made (MailCraft closing) and, with `wait`, wait up to that long for
    /// it to take away what it had made. One still going after it is let go: what it leaves, the
    /// next backup of its set takes away.
    pub(crate) fn stop_backup_closing(&mut self, wait: Option<Duration>) {
        self.stop_backup();
        let (Some(c), Some(wait)) = (&self.backups.running, wait) else { return };
        let end = Instant::now() + wait;
        while !c.thread.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !c.thread.is_finished() {
            log::warn!("closing: the backup didn't stop in time; left to end on its own");
        }
    }
}

/// A report of a backup that wasn't made, for `error`.
fn failed(error: Failure) -> BackupReport {
    BackupReport { error: Some(error), ..BackupReport::default() }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// What the window is told of why the store didn't make a backup: `room` is what it needed and
/// what was free, for a drive that filled up while it was made.
fn failure(e: BackupFailure, room: impl FnOnce() -> (u64, u64)) -> Failure {
    match e {
        BackupFailure::InsideDataFolder => Failure::InsideDataFolder,
        BackupFailure::FolderMissing(folder) => Failure::FolderMissing { folder: text(&folder) },
        BackupFailure::Busy(file) => Failure::Busy { file },
        BackupFailure::TooMuchWritten(file) => Failure::TooMuchWritten { file },
        BackupFailure::KeptChanging(path) => Failure::KeptChanging { path: text(&path) },
        BackupFailure::NoPassword => Failure::NoPassword,
        BackupFailure::Io { path, error } => match error.kind() {
            std::io::ErrorKind::PermissionDenied => Failure::NotPermitted { path: text(&path) },
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => {
                let (needs, free) = room();
                Failure::NoRoom { needs, free }
            }
            _ => Failure::Disk { path: text(&path), error: error.to_string() },
        },
        other => Failure::Other { error: other.to_string() },
    }
}

impl Run {
    /// The backup, start to end: what it came to.
    fn run(&self) -> BackupReport {
        // A store whose data files aren't kept in files (the browser's, a test's in memory).
        let Some(files) = self.store.data_files_dir() else { return failed(Failure::Unsupported) };
        let password = match &self.asked.lock {
            BackupLock::Open => None,
            BackupLock::Kept => match self.creds.get_key(BackupKey::Backups.name()).map(Password::new) {
                Some(p) if !p.is_empty() => Some(p),
                _ => return failed(Failure::NoPassword),
            },
            BackupLock::Given(p) => Some(Password::new(p.0.clone())),
        };
        let root = self.store.root().to_path_buf();
        let parent = PathBuf::from(&self.asked.folder);
        let leave_out: Vec<&str> = self.leave_out.iter().map(String::as_str).collect();
        let dated = Dated {
            root: &root,
            files: &files,
            parent: &parent,
            name: &self.asked.name,
            keep: usize::try_from(self.asked.keep).unwrap_or(usize::MAX).max(1),
            set: &self.asked.set,
            scheduled: self.asked.scheduled,
            leave_out: &leave_out,
            password: password.as_ref(),
        };
        // A new folder isn't there yet: its drive is asked through the nearest folder that is.
        let on_drive = parent.ancestors().find(|p| p.is_dir()).unwrap_or(&parent).to_path_buf();
        let mut room = Room::default();
        let mut told: Option<(Instant, BackupPhase)> = None;
        let mut go_on = |p: Progress| {
            if self.stop.load(Ordering::Relaxed) {
                return false;
            }
            if p.phase == BackupPhase::Copying && !room.asked {
                room.ask(self.space.as_ref(), &on_drive, p.work.bytes_total);
                if room.short {
                    return false;
                }
            }
            if told.is_none_or(|(at, phase)| phase != p.phase || at.elapsed() >= PROGRESS_EVERY) {
                told = Some((Instant::now(), p.phase));
                self.sink.emit(Event::BackingUp { phase: p.phase, work: p.work });
            }
            true
        };
        let made = if self.asked.new_folder {
            back_up_with(&root, &files, &parent, &leave_out, Some(&self.store), password.as_ref(), &mut go_on).map(|backed| Made {
                path: parent.clone(),
                backed,
                pruned: Vec::new(),
                left: Vec::new(),
            })
        } else {
            back_up_into(&dated, Some(&self.store), &mut go_on)
        };
        match made {
            Ok(made) => report(made),
            Err(BackupFailure::Stopped) if room.short => failed(Failure::NoRoom { needs: room.needs, free: room.free }),
            Err(BackupFailure::Stopped) => BackupReport { cancelled: true, ..BackupReport::default() },
            Err(e) => failed(failure(e, || (room.needs, self.space.free(&on_drive).unwrap_or(0)))),
        }
    }
}

/// The room asked of the drive a backup goes to, once, as copying begins.
#[derive(Default)]
struct Room {
    asked: bool,
    /// What the backup needs, and what was free.
    needs: u64,
    free: u64,
    /// Too little: the backup is given up before anything is copied.
    short: bool,
}

impl Room {
    /// Asked of the drive that holds `parent`, for a backup of `bytes`: they and [`LOW_SPACE`]
    /// more, as the drive is kept usable. A drive that can't say is taken to have room.
    fn ask(&mut self, space: &dyn Space, parent: &Path, bytes: u64) {
        self.asked = true;
        self.needs = bytes.saturating_add(LOW_SPACE);
        if let Some(free) = space.free(parent) {
            self.free = free;
            self.short = free < self.needs;
        }
    }
}

/// What a backup that was made came to.
fn report(made: Made) -> BackupReport {
    let Made { path, backed, pruned, left } = made;
    BackupReport {
        path: Some(text(&path)),
        files: u64::try_from(backed.entries.len()).unwrap_or(u64::MAX),
        bytes: backed.bytes,
        notes: backed.notes,
        skipped: u64::try_from(backed.skipped.len()).unwrap_or(u64::MAX),
        pruned: pruned.iter().map(|p| text(p)).collect(),
        left: left.iter().map(|p| text(p)).collect(),
        cancelled: false,
        error: None,
    }
}

#[cfg(test)]
mod tests;
