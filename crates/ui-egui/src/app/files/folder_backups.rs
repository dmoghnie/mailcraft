//! Dated backups of the data folder as the window shows them (fork issue 147): what the
//! schedule says, read through `backup.status` and kept for the frames that draw it; the
//! window's buttons for it ([`BackupAction`]); the Activity panel's row while one is made and its
//! needs-you item when they fail or are overdue; one notice as a backup started by hand ends;
//! and the question as MailCraft quits while one started by hand is made. The cards are
//! `panes/backstage/options/backups.rs` and `panes/backstage/folder_backup.rs`; the words they
//! share are in `folder_backups/words.rs`.

use mailcraft_engine::model::job::progress;
use mailcraft_engine::{BackupEnded, Session};
use serde::Deserialize;

use crate::app::activity::{Do, Problem, Severity, Work};
use crate::*;

mod restoring;
mod words;
#[cfg(test)]
pub(crate) use restoring::WRONG_PASSWORD;
pub(crate) use restoring::tell_restored;
pub(crate) use words::{failed_words, failure_words, last_words, note_words, schedule_words};

/// What the schedule says is read again this often besides (seconds of the session's clock):
/// `mailcraft-cli run backup.schedule` may change it meanwhile, and what's due moves with time.
const READ_EVERY_S: i64 = 60;
/// While a backup is made the window looks at how it goes this often.
const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// What a button of the window asks of backups ([`Action::FolderBackup`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupAction {
    /// Back up now, into the schedule's folder (one asked for first when it has none).
    Now,
    Stop,
    /// The schedule turned on (a folder asked for first when it has none) or off.
    Scheduled(bool),
    /// How often: `"day"` or `"week"`.
    Every(&'static str),
    /// How many of them are kept.
    Keep(u32),
    /// Another folder for them.
    ChooseFolder,
    /// File › Options › Data files, where the schedule is set.
    Options,
    /// Quitting while a backup started by hand is made: it's stopped, and MailCraft quits.
    StopAndQuit,
    /// Restore a backup: its folder asked for, then left for the next start.
    Restore,
    /// The restore waiting for the next start called off.
    CancelRestore,
    /// Quit now, so the restore waiting is done as MailCraft is opened again (MailCraft closes
    /// as it does from Exit, asking what it asks).
    QuitToRestore,
    /// Backups locked with a password from now on (which is asked for), or made unlocked again.
    Lock(bool),
}

/// What `backup.status` says of the schedule, as the window uses it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Status {
    /// Backups of the data folder are made here: the cache is on disk with its data files.
    pub(crate) available: bool,
    pub(crate) schedule: Option<Schedule>,
    /// No backup made for three of its periods.
    pub(crate) overdue: bool,
    /// The restore waiting for the next start.
    pub(crate) restore: Option<restoring::Waiting>,
    /// The folders restores set aside (their full paths), which can be deleted.
    pub(crate) set_aside: Vec<String>,
    /// Why the password backups are locked with, or a backup restored is, couldn't be kept in
    /// the keychain.
    pub(crate) password_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Schedule {
    /// `"off"`, `"day"` or `"week"`.
    pub(crate) every: String,
    pub(crate) keep: u32,
    pub(crate) folder: Option<String>,
    pub(crate) last_ok: Option<LastOk>,
    /// When the last one failed, unless one was made since (Unix seconds).
    pub(crate) last_failure: Option<i64>,
    /// Backups are locked with the password kept in the keychain.
    pub(crate) locked: bool,
}

impl Schedule {
    pub(crate) fn on(&self) -> bool {
        matches!(self.every.as_str(), "day" | "week")
    }
}

/// The last backup made: when (Unix seconds), and how much is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct LastOk {
    pub(crate) at: i64,
    pub(crate) files: u64,
    pub(crate) bytes: u64,
}

impl Status {
    /// What the session says now (it reads the schedule from the data folder): none known when
    /// what it says can't be read.
    fn of(s: &Session) -> Status {
        serde_json::from_value(s.backup_status()).unwrap_or_default()
    }

    /// The schedule's folder, when it has one.
    pub(crate) fn folder(&self) -> Option<&str> {
        self.schedule.as_ref().and_then(|s| s.folder.as_deref()).filter(|f| !f.is_empty())
    }
}

/// What the window keeps of backups.
#[derive(Debug, Default)]
pub(crate) struct BackupsUi {
    /// What `backup.status` said when last read.
    pub(crate) status: Status,
    /// When it was read (the session's clock), and whether a backup was being made then: read
    /// again when that changes, or one ends.
    read_at: Option<i64>,
    read_running: bool,
    /// Changed from here since it was read.
    pub(crate) stale: bool,
    /// How the last backup ended, as the window has seen it: one started by hand that ended
    /// since is told in a notice, once.
    seen: Option<BackupEnded>,
    /// Quitting while one started by hand is made was answered: it isn't asked again.
    pub(crate) answered: bool,
}

impl MailApp {
    /// Every frame: what the schedule says read again when a backup begins or ends, it changed
    /// here, a backup's password couldn't be kept (which unlocks them), or a while has gone by; a backup started by hand that ended said in a notice; and
    /// the window drawn again while one is made, as it goes on.
    pub(crate) fn follow_backups(&mut self, ctx: &egui::Context) {
        let now = self.session.clock.now;
        let running = self.session.backups.running.is_some();
        let b = &mut self.ui.backups;
        let ended = self.session.backups.last != b.seen;
        let due = b.read_at.is_none_or(|at| !(0..READ_EVERY_S).contains(&now.saturating_sub(at)));
        let not_kept = self.session.backups.password_error != b.status.password_error;
        if b.stale || due || ended || not_kept || b.read_running != running {
            b.status = Status::of(&self.session);
            (b.read_at, b.read_running, b.stale) = (Some(now), running, false);
        }
        if ended {
            b.seen.clone_from(&self.session.backups.last);
            if let Some(ended) = b.seen.as_ref().filter(|l| !l.scheduled) {
                let r = &ended.report;
                match (&r.error, &r.path) {
                    (Some(e), _) => self.session.notice(failure_words(e), true),
                    (None, Some(path)) if !r.cancelled => self.session.notice(tf!("Backed up to {folder}", folder = path), false),
                    _ => {}
                }
            }
        }
        if self.session.backups.running.is_some() {
            ctx.request_repaint_after(FOLLOW_EVERY);
        }
    }

    /// What a button of the window asks of backups. A folder is asked for where one is needed
    /// and there's none (nothing is done when that's cancelled).
    pub(crate) fn backup_action(&mut self, what: BackupAction) {
        let folder = self.ui.backups.status.folder().map(str::to_string);
        match what {
            BackupAction::Now => {
                let params = match folder {
                    Some(_) => json!({}),
                    None => match self.pick_backup_folder() {
                        Some(f) => json!({ "folder": f }),
                        None => return,
                    },
                };
                self.run("backup.now", params);
            }
            BackupAction::Stop => self.run("backup.stop", json!({})),
            BackupAction::Scheduled(false) => self.run("backup.schedule", json!({ "every": "off" })),
            BackupAction::Scheduled(true) => {
                let params = match folder {
                    Some(_) => json!({ "every": "day" }),
                    None => match self.pick_backup_folder() {
                        Some(f) => json!({ "every": "day", "folder": f }),
                        None => return,
                    },
                };
                self.run("backup.schedule", params);
            }
            BackupAction::Every(every) => self.run("backup.schedule", json!({ "every": every })),
            BackupAction::Keep(keep) => self.run("backup.schedule", json!({ "keep": keep })),
            BackupAction::ChooseFolder => {
                let Some(f) = self.pick_backup_folder() else { return };
                self.run("backup.schedule", json!({ "folder": f }));
            }
            BackupAction::Options => {
                let mut page = backstage::Backstage::new(backstage::Page::Options);
                page.section = backstage::Section::DataFiles;
                self.ui.backstage = Some(page);
            }
            BackupAction::StopAndQuit => {
                self.ui.backups.answered = true;
                self.ui.dialog = None;
                // (It may have ended while the question was on screen: nothing to stop then.)
                if self.session.backups.running.is_some() {
                    self.run("backup.stop", json!({}));
                }
                self.act(Action::CloseAnyway);
            }
            BackupAction::Restore => self.ask_restore(),
            BackupAction::Lock(true) => {
                self.ui.dialog = Some(Dialog::LockBackups(crate::dialogs::LockForm::default()));
                self.ui.dialog_for = None;
            }
            BackupAction::Lock(false) => self.run("backup.lock", json!({})),
            BackupAction::CancelRestore => self.run("backup.cancelRestore", json!({})),
            BackupAction::QuitToRestore => {
                self.ui.dialog = None;
                // Closed as Exit closes it: what's being written is asked about first.
                self.ui.exit_wanted = true;
            }
        }
        self.ui.backups.stale = true;
    }

    /// Backups locked with `password` from now on, kept in the keychain (said on the card when
    /// it can't be).
    pub(crate) fn lock_backups(&mut self, password: &str) {
        self.run("backup.lock", json!({ "password": password }));
        self.ui.backups.stale = true;
    }

    /// The folder backups go in, asked for: its full path.
    fn pick_backup_folder(&mut self) -> Option<String> {
        self.services.pick_backup_folder().map(|p| p.to_string_lossy().into_owned())
    }

    /// Quitting while a backup started by hand is made: asked first, once (one made on the
    /// schedule is stopped quietly, and made again when MailCraft is next left alone). Whether
    /// it asked.
    pub(crate) fn ask_backup_on_close(&mut self) -> bool {
        let by_hand = self.session.backups.running.as_ref().is_some_and(|r| !r.scheduled && !r.stopping);
        if !by_hand || self.ui.backups.answered {
            return false;
        }
        self.ui.dialog = Some(Dialog::BackupOnClose);
        self.ui.dialog_for = None;
        self.ui.close_asked = true;
        true
    }
}

/// The Activity panel's row for the backup being made: what it's doing, how far, and Stop. One
/// made on the schedule goes on by itself, so it shows once it has lasted.
pub(crate) fn work(s: &Session) -> Option<Work> {
    let r = s.backups.running.as_ref()?;
    let permille = progress::permille(r.work.bytes_done, r.work.bytes_total).filter(|_| !r.stopping);
    let action = (!r.stopping).then_some(("Stop", Do::StopBackup));
    Some(Work {
        key: "backup".into(),
        icon: Icon::Save,
        title: tl!("Backing up").into(),
        detail: words::progress_words(r),
        permille,
        action,
        quiet: r.scheduled,
    })
}

/// What needs you about backups: the last one on the schedule failed (said once for each kind
/// of failure, not again as it's tried again), or none was made for three of its periods.
pub(crate) fn problem(s: &Session, b: &BackupsUi) -> Option<Problem> {
    let schedule = b.status.schedule.as_ref().filter(|sc| sc.on())?;
    let running = s.backups.running.as_ref();
    // One started by hand says how it ends itself. One on the schedule tried again leaves what
    // was said as it was: an item put away and said no more is forgotten (`note_activity`), so
    // gone while each try is made, it came back after every one that failed the same way.
    if running.is_some_and(|r| !r.scheduled) {
        return None;
    }
    let failed = match &s.backups.last {
        Some(l) if l.scheduled => l.report.error.as_ref().map(words::failure_short),
        // Started by hand: its notice said how it ended.
        Some(_) => None,
        None => schedule.last_failure.map(|_| tl!("It's tried again later").to_string()),
    };
    if let Some(detail) = failed {
        return Some(Problem {
            key: "backup-failed".into(),
            icon: Icon::Warning,
            title: tl!("The last backup wasn't made").into(),
            detail,
            severity: Severity::Warning,
            action: Some(("Options", Do::BackupOptions)),
        });
    }
    let last = schedule.last_ok.as_ref().filter(|_| b.status.overdue)?;
    let when = i18n::date(&mailcraft_engine::model::dates::when_text(last.at, &s.clock));
    Some(Problem {
        key: "backup-overdue".into(),
        icon: Icon::Warning,
        title: tl!("No backup made lately").into(),
        detail: tf!("The last backup was made {when}.", when = when),
        severity: Severity::Warning,
        // (Not while one is made: it would only be refused.)
        action: running.is_none().then_some(("Back up now", Do::BackupNow)),
    })
}
