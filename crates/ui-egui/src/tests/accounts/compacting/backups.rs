//! UI tests: dated backups of the data folder (fork issue 147). The Backups card in Options ›
//! Data files and the Backup card in Open & Export, where the cache is on disk and nowhere else;
//! the schedule turned on asking for a folder first; Back up now and Stop; the Activity row; one
//! notice as a backup started by hand ends; the needs-you item when the schedule's fail or are
//! overdue; the question as MailCraft quits; a scheduled backup begun with the window put away;
//! and a backup restored: asked for, waiting with Cancel, the question to quit, what the window
//! says at the start after, and the folders it set aside deleted when asked. Every state drawn in light, dark and every language by the
//! tour.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use mailcraft_engine::BackingUp;
use mailcraft_engine::model::Job;
use mailcraft_engine::model::job::{BackupFailure, BackupKey, BackupNote, BackupPhase, BackupReport, Secret, Work};

use super::*;
use crate::app::activity::Do;
use crate::app::folder_backups::{self, BackupAction};
use crate::backstage::{Backstage, Page, Section};
use crate::{Action, RestoredAtStart, UpdateState};

/// A window tall enough for the whole File page.
const TALL: egui::Vec2 = egui::vec2(1280.0, 2400.0);

/// The desktop: its clock, moved by the test, the folder its picker answers with, and the update
/// it has.
#[derive(Clone)]
struct Desk {
    now: Arc<AtomicI64>,
    folder: Shared<Option<PathBuf>>,
    update: Shared<UpdateState>,
    /// The backup's folder its picker answers with, and how a restore went at the start.
    restore_from: Shared<Option<PathBuf>>,
    restored: Shared<Option<RestoredAtStart>>,
}

impl crate::Services for Desk {
    stub_services!(pick_files, save_path, open_path);
    fn clock(&self) -> (i64, i32) {
        (self.now.load(Ordering::SeqCst), 0)
    }
    fn pick_backup_folder(&mut self) -> Option<PathBuf> {
        self.folder.borrow().clone()
    }
    fn update_state(&mut self) -> UpdateState {
        self.update.borrow().clone()
    }
    fn pick_backup_to_restore(&mut self) -> Option<PathBuf> {
        self.restore_from.borrow().clone()
    }
    fn take_restored(&mut self) -> Option<RestoredAtStart> {
        self.restored.borrow_mut().take()
    }
}

impl Desk {
    fn set(&self, now: i64) {
        self.now.store(now, Ordering::SeqCst);
    }
}

/// The window over a cache kept on disk with its data files' folder; its backend's jobs, its
/// desktop (the picker answering nothing yet) and a folder for backups.
fn with_data_folder(name: &str) -> (MailApp, Jobs, Desk, PathBuf) {
    let dir = scratch(&format!("backups-{name}"));
    let store = scratch_store(Store::open_packed(dir.join("app"), dir.join("MailCraft Files")).unwrap());
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    let backups = dir.join("Backups");
    std::fs::create_dir_all(&backups).unwrap();
    let desk = Desk {
        now: Arc::new(AtomicI64::new(NOW)),
        folder: Shared::new(None),
        update: Shared::new(UpdateState::None),
        restore_from: Shared::new(None),
        restored: Shared::new(None),
    };
    let jobs = Jobs::default();
    (MailApp::new(s, Box::new(jobs.clone()), Box::new(desk.clone())), jobs, desk, backups)
}

/// The File page at Options › Data files, or Open & Export.
fn show_options(a: &mut MailApp) {
    let mut b = Backstage::new(Page::Options);
    b.section = Section::DataFiles;
    a.ui.backstage = Some(b);
}

fn show_open(a: &mut MailApp) {
    a.ui.backstage = Some(Backstage::new(Page::Open));
}

/// The text a frame draws (after one more: what the first read is drawn by the second).
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    drawn_text(ctx, a, TALL);
    drawn_strings(ctx, a, TALL)
}

/// Back up now, by hand, into `folder` (the schedule's from then on): the backup's name.
fn back_up_by_hand(a: &mut MailApp, folder: &std::path::Path) -> String {
    a.run("backup.now", json!({ "folder": folder.to_string_lossy() }));
    a.session.backups.running.as_ref().map(|r| r.name.clone()).expect("a backup is being made")
}

/// The backup being made ended with `report`.
fn ended(a: &mut MailApp, report: BackupReport) {
    a.session.apply(MailEvent::BackedUp { report: Box::new(report) });
}

/// The schedule turned on, daily, into `folder`.
fn daily(a: &mut MailApp, folder: &std::path::Path) {
    a.run("backup.schedule", json!({ "every": "day", "folder": folder.to_string_lossy() }));
}

/// A scheduled backup being made (as `dataFile.idle` begins one).
fn scheduled_running(folder: &std::path::Path) -> BackingUp {
    BackingUp {
        phase: BackupPhase::Copying,
        work: Work { done: 3, total: 9, bytes_done: 1 << 30, bytes_total: 4 << 30 },
        scheduled: true,
        folder: folder.to_string_lossy().into_owned(),
        name: "MailCraft backup 2026-10-14 0300".into(),
        stopping: false,
        new_folder: false,
        asked: false,
    }
}

#[test]
fn the_cards_show_where_the_data_folder_is_on_disk_and_nowhere_else() {
    let (mut a, _jobs, _desk, _) = with_data_folder("cards");
    let ctx = egui::Context::default();
    show_options(&mut a);
    let texts = drawn(&ctx, &mut a);
    for said in ["Backups", "Back up on a schedule", "How often", "Keep", "No folder chosen yet", "No backup made yet", "Back up now…"] {
        assert!(has(&texts, said), "{said}: {texts:?}");
    }
    assert!(has(&texts, "Passwords and keys aren't in it. Lock backups with a password"), "said once, on the card: {texts:?}");
    show_open(&mut a);
    let texts = drawn(&ctx, &mut a);
    for said in ["On a schedule", "Restore a backup…", "No backup made yet"] {
        assert!(has(&texts, said), "{said}: {texts:?}");
    }

    // The sample mailbox's cache keeps no data files' folder: neither card.
    let (mut a, _) = app("backups-cards-sample");
    assert!(!a.session.backs_up_folder());
    show_options(&mut a);
    let texts = drawn(&ctx, &mut a);
    assert!(!has(&texts, "Back up on a schedule"), "{texts:?}");
    show_open(&mut a);
    let texts = drawn(&ctx, &mut a);
    assert!(!has(&texts, "On a schedule"), "{texts:?}");
}

#[test]
fn turning_the_schedule_on_asks_for_a_folder_first() {
    let (mut a, jobs, desk, folder) = with_data_folder("turn-on");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    // Cancelled: nothing changes.
    a.act(Action::FolderBackup(BackupAction::Scheduled(true)));
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.backups.status.schedule.as_ref().is_some_and(|s| !s.on() && s.folder.is_none()), "{:?}", a.ui.backups.status);
    // A folder picked: on, daily, into it; the card says where.
    *desk.folder.borrow_mut() = Some(folder.clone());
    a.act(Action::FolderBackup(BackupAction::Scheduled(true)));
    frame(&ctx, &mut a, vec![]);
    let schedule = a.ui.backups.status.schedule.clone().unwrap_or_default();
    assert_eq!((schedule.every.as_str(), schedule.folder.as_deref()), ("day", Some(folder.to_string_lossy().as_ref())));
    a.act(Action::FolderBackup(BackupAction::Every("week")));
    a.act(Action::FolderBackup(BackupAction::Keep(3)));
    frame(&ctx, &mut a, vec![]);
    let schedule = a.ui.backups.status.schedule.clone().unwrap_or_default();
    assert_eq!((schedule.every.as_str(), schedule.keep), ("week", 3));
    show_options(&mut a);
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, &folder.to_string_lossy()) && has(&texts, "Back up now"), "{texts:?}");
    show_open(&mut a);
    assert!(has(&drawn(&ctx, &mut a), "Every week, keeping the newest 3"));
    // Off: the folder is kept for next time.
    a.act(Action::FolderBackup(BackupAction::Scheduled(false)));
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.backups.status.schedule.as_ref().is_some_and(|s| !s.on() && s.folder.is_some()));
    assert!(jobs.take().iter().all(|j| !matches!(j, Job::BackUp { .. })), "nothing backed up meanwhile");
}

#[test]
fn a_backup_by_hand_shows_in_activity_stops_and_ends_in_one_notice() {
    let (mut a, jobs, desk, folder) = with_data_folder("by-hand");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    // No folder yet: Back up now asks for one, and backs up into it.
    *desk.folder.borrow_mut() = Some(folder.clone());
    a.act(Action::FolderBackup(BackupAction::Now));
    frame(&ctx, &mut a, vec![]);
    assert!(jobs.take().iter().any(|j| matches!(j, Job::BackUp { scheduled: false, .. })));
    a.session
        .apply(MailEvent::BackingUp { phase: BackupPhase::Copying, work: Work { done: 1, total: 4, bytes_done: 1 << 30, bytes_total: 4 << 30 } });
    a.ui.activity.open = true;
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Backing up") && has(&texts, "1.0 GB of 4.0 GB") && has(&texts, "Stop"), "shown at once: {texts:?}");
    a.act(Do::StopBackup.action());
    frame(&ctx, &mut a, vec![]);
    assert!(jobs.take().iter().any(|j| matches!(j, Job::StopBackup)));
    assert!(has(&drawn(&ctx, &mut a), "Stopping…"));
    // Stopped: nothing to say.
    let before = a.session.notices.len();
    ended(&mut a, BackupReport { cancelled: true, ..BackupReport::default() });
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.notices.len(), before, "{:?}", a.session.notices.last().map(|n| &n.text));

    // Made: said once, where it is; the card has it as the last.
    let name = back_up_by_hand(&mut a, &folder);
    let path = folder.join(&name).to_string_lossy().into_owned();
    ended(
        &mut a,
        BackupReport { path: Some(path.clone()), files: 12, bytes: 3 << 30, notes: vec![BackupNote::StoreAsFiles], ..BackupReport::default() },
    );
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let said: Vec<&str> = a.session.notices[before..].iter().map(|n| n.text.as_str()).collect();
    assert_eq!(said, [format!("Backed up to {path}")], "once");
    a.ui.activity.open = false;
    show_options(&mut a);
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "3.0 GB in 12 files") && has(&texts, "as its database files"), "{texts:?}");
    // One file in it: said as one.
    let name = back_up_by_hand(&mut a, &folder);
    let one = folder.join(&name).to_string_lossy().into_owned();
    ended(&mut a, BackupReport { path: Some(one), files: 1, bytes: 3 << 20, ..BackupReport::default() });
    frame(&ctx, &mut a, vec![]);
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t.ends_with("3.0 MB in 1 file")), "{texts:?}");

    // Failed: said as an error, and under the card's row; no needs-you item for one by hand.
    back_up_by_hand(&mut a, &folder);
    ended(&mut a, BackupReport { error: Some(BackupFailure::FolderMissing { folder: path }), ..BackupReport::default() });
    frame(&ctx, &mut a, vec![]);
    let last = a.session.notices.last().unwrap();
    assert!(last.error && last.text.contains("Is its drive connected?"), "{}", last.text);
    assert!(has(&drawn(&ctx, &mut a), "Is its drive connected?"));
    assert!(folder_backups::problem(&a.session, &a.ui.backups).is_none(), "the schedule is off");
}

#[test]
fn a_scheduled_backup_that_fails_needs_you_once_for_each_kind_of_failure() {
    let (mut a, _jobs, _desk, folder) = with_data_folder("failed");
    let ctx = egui::Context::default();
    daily(&mut a, &folder);
    let notices = a.session.notices.len();
    let mut details = Vec::new();
    for free in [1u64 << 30, 2 << 30] {
        a.session.backups.running = Some(scheduled_running(&folder));
        frame(&ctx, &mut a, vec![]);
        ended(&mut a, BackupReport { error: Some(BackupFailure::NoRoom { needs: 5 << 30, free }), ..BackupReport::default() });
        frame(&ctx, &mut a, vec![]);
        let p = folder_backups::problem(&a.session, &a.ui.backups).expect("it needs you");
        assert_eq!(
            (p.title.as_str(), p.action.as_ref().map(|(w, d)| (*w, d.clone()))),
            ("The last backup wasn't made", Some(("Options", Do::BackupOptions)))
        );
        details.push(p.detail);
    }
    assert_eq!(details[0], details[1], "the same each time, so put away it stays away");
    assert_eq!(a.session.notices.len(), notices, "no notice for a scheduled one");
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "The last backup wasn't made") && has(&texts, "There isn't room for it on the backup drive"), "the bar: {texts:?}");
    // The card says it whole, with its numbers.
    show_options(&mut a);
    assert!(has(&drawn(&ctx, &mut a), "it needs 5.0 GB, and 2.0 GB is free"));
    // Options opens where backups are set.
    a.act(Do::BackupOptions.action());
    assert!(a.ui.backstage.as_ref().is_some_and(|b| b.page == Page::Options && b.section == Section::DataFiles));
}

/// A scheduled backup that failed, put away, stays away as the schedule tries it again and it
/// fails the same way: while the next try is made, and after, though each try's folder differs.
#[test]
fn a_failed_backup_put_away_stays_away_as_it_is_tried_again() {
    let (mut a, _jobs, _desk, folder) = with_data_folder("failed-away");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    daily(&mut a, &folder);
    let missing = || BackupFailure::FolderMissing { folder: folder.to_string_lossy().into_owned() };
    let disk = |at: &str| {
        let path = folder.join(format!("MailCraft backup 2026-10-14 {at}")).join("app").join("cache.db");
        BackupFailure::Disk { path: path.to_string_lossy().into_owned(), error: "Input/output error (os error 5)".into() }
    };
    for (first, again, words) in [(missing(), missing(), "Is its drive connected?"), (disk("0300"), disk("0400"), "Input/output error")] {
        a.session.backups.running = Some(scheduled_running(&folder));
        frame(&ctx, &mut a, vec![]);
        ended(&mut a, BackupReport { error: Some(first), ..BackupReport::default() });
        let texts = drawn(&ctx, &mut a);
        assert!(has(&texts, "The last backup wasn't made") && has(&texts, words), "the bar: {texts:?}");
        click_named(&ctx, &mut a, "Dismiss");
        assert!(!has(&drawn(&ctx, &mut a), "The last backup wasn't made"), "put away");
        // Tried again an hour on, the bar drawn while it's made, and it fails the same way.
        a.session.backups.running = Some(scheduled_running(&folder));
        let texts = drawn(&ctx, &mut a);
        assert!(!has(&texts, "The last backup wasn't made"), "away while it's tried again: {texts:?}");
        ended(&mut a, BackupReport { error: Some(again), ..BackupReport::default() });
        let texts = drawn(&ctx, &mut a);
        assert!(!has(&texts, "The last backup wasn't made"), "away once it failed the same way again: {texts:?}");
    }
}

#[test]
fn backups_overdue_need_you() {
    let (mut a, jobs, desk, folder) = with_data_folder("overdue");
    // MailCraft not told it's left alone: the scheduled backup a whole period late would begin
    // isn't, as when one can't be (it waits for an import to end).
    a.ui.has_files = false;
    let ctx = egui::Context::default();
    daily(&mut a, &folder);
    let name = back_up_by_hand(&mut a, &folder);
    ended(&mut a, BackupReport { path: Some(folder.join(&name).to_string_lossy().into_owned()), files: 2, bytes: 9, ..BackupReport::default() });
    frame(&ctx, &mut a, vec![]);
    assert!(folder_backups::problem(&a.session, &a.ui.backups).is_none(), "just made");
    // Three days on (the window never left alone meanwhile).
    desk.set(NOW + 3 * 86_400 + 60);
    frame(&ctx, &mut a, vec![]);
    let p = folder_backups::problem(&a.session, &a.ui.backups).expect("overdue");
    assert_eq!(p.title, "No backup made lately");
    assert!(p.detail.starts_with("The last backup was made "), "{}", p.detail);
    jobs.take();
    a.act(p.action.map(|(_, d)| d.action()).unwrap());
    frame(&ctx, &mut a, vec![]);
    assert!(jobs.take().iter().any(|j| matches!(j, Job::BackUp { scheduled: false, .. })), "Back up now, into the schedule's folder");
}

#[test]
fn quitting_asks_about_a_backup_started_by_hand_and_never_one_on_the_schedule() {
    let (mut a, jobs, _desk, folder) = with_data_folder("quit");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    back_up_by_hand(&mut a, &folder);
    jobs.take();
    close(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::BackupOnClose)) && !a.ui.closing_anyway, "{:?}", a.ui.dialog);
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Stop the backup?") && has(&texts, "Keep MailCraft open"), "{texts:?}");
    click_named(&ctx, &mut a, "Stop the backup and exit");
    assert!(jobs.take().iter().any(|j| matches!(j, Job::StopBackup)), "stopped");
    assert!(a.ui.closing_anyway && a.ui.close_now, "and closed");

    // One on the schedule is stopped quietly as MailCraft goes.
    let (mut a, _jobs, _desk, folder) = with_data_folder("quit-scheduled");
    frame(&ctx, &mut a, vec![]);
    a.session.backups.running = Some(scheduled_running(&folder));
    close(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && !a.ui.close_asked, "{:?}", a.ui.dialog);
}

/// Stop the backup and exit, then Cancel at the question that follows (the update): MailCraft
/// stays open, and quitting while a later backup started by hand is made asks again.
#[test]
fn a_cancelled_close_asks_about_the_next_backup_again() {
    let (mut a, jobs, desk, folder) = with_data_folder("quit-cancelled");
    *desk.update.borrow_mut() = UpdateState::Ready { version: "0.25.0-test.24".into(), asks: crate::InstallAsks::Nothing };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    back_up_by_hand(&mut a, &folder);
    close(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::BackupOnClose)), "{:?}", a.ui.dialog);
    drawn(&ctx, &mut a);
    click_named(&ctx, &mut a, "Stop the backup and exit");
    assert!(matches!(a.ui.dialog, Some(Dialog::UpdateOnClose(_))) && !a.ui.close_now, "the update said next: {:?}", a.ui.dialog);
    // Cancel: MailCraft stays open, and the stopped backup ends.
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(!a.ui.closing_anyway && !a.ui.close_now, "cancelled, nothing is closing");
    ended(&mut a, BackupReport { cancelled: true, ..BackupReport::default() });
    frame(&ctx, &mut a, vec![]);
    back_up_by_hand(&mut a, &folder);
    jobs.take();
    close(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::BackupOnClose)), "asked again: {:?}", a.ui.dialog);
    assert!(jobs.take().iter().all(|j| !matches!(j, Job::StopBackup)), "not stopped unasked");
}

/// A pass of `logic` alone, the window minimized (as eframe runs it while the window is put away).
fn logic_alone(ctx: &egui::Context, a: &mut MailApp, t: f64) {
    let mut input = RawInput { time: Some(t), ..Default::default() };
    input.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(true);
    let _ = ctx.run_logic(&input, |ctx| a.logic(ctx));
}

/// Kept in the notification area, the window draws no frame: MailCraft left alone is still told
/// so, and the schedule's backup is made (it waited for frames that never came).
#[test]
fn a_scheduled_backup_is_made_with_the_window_put_away() {
    let (mut a, jobs, desk, folder) = with_data_folder("away");
    a.ui.has_files = true;
    daily(&mut a, &folder);
    jobs.take();
    let ctx = egui::Context::default();
    // Too soon after MailCraft started: nothing yet.
    desk.set(NOW + 60);
    logic_alone(&ctx, &mut a, 1.0);
    assert!(jobs.take().iter().all(|j| !matches!(j, Job::BackUp { .. })));
    desk.set(NOW + 300);
    logic_alone(&ctx, &mut a, 1.0);
    assert!(jobs.take().iter().any(|j| matches!(j, Job::BackUp { scheduled: true, .. })), "made from a pass that draws nothing");
}

/// The cards, the Activity row and the question at quitting in each state, for the tour (light
/// and dark, every language).
pub(crate) fn tour(ctx: &egui::Context, dark: Option<bool>, language: &str) {
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (mut a, _jobs, desk, folder) = with_data_folder(&format!("tour-{n}"));
    a.ui.dark = dark;
    a.ui.language = language.to_string();
    let draw = |a: &mut MailApp| {
        for show in [show_options, show_open] {
            show(a);
            frame(ctx, a, vec![]);
        }
    };
    draw(&mut a);
    daily(&mut a, &folder);
    let name = back_up_by_hand(&mut a, &folder);
    a.ui.activity.open = true;
    for phase in [BackupPhase::Measuring, BackupPhase::Copying, BackupPhase::Finishing, BackupPhase::Pruning] {
        a.session.apply(MailEvent::BackingUp { phase, work: Work { done: 1, total: 4, bytes_done: 1 << 30, bytes_total: 4 << 30 } });
        draw(&mut a);
    }
    a.ui.dialog = Some(Dialog::BackupOnClose);
    frame(ctx, &mut a, vec![]);
    a.ui.dialog = Some(Dialog::RestoreAsked);
    frame(ctx, &mut a, vec![]);
    a.ui.dialog = None;
    // A restore waiting for the next start, on both cards.
    let backup = a_backup_of(&a, &folder);
    a.run("backup.restore", json!({ "folder": backup.to_string_lossy() }));
    a.ui.backups.stale = true;
    draw(&mut a);
    a.run("backup.cancelRestore", json!({}));
    a.ui.backups.stale = true;
    a.act(Action::FolderBackup(BackupAction::Stop));
    draw(&mut a);
    let notes = vec![
        BackupNote::UnmarkedStore,
        BackupNote::StoreAsFiles,
        BackupNote::StoreBackupBehind,
        BackupNote::StoreBackupNotYet,
        BackupNote::DamagedCopiedWhole("a1.mailcraft".into()),
        BackupNote::AccountGone("a2.mailcraft".into()),
        BackupNote::KeptElsewhere("archive.mailcraft".into()),
    ];
    for restored in [
        RestoredAtStart::Done { from: "/Volumes/Backups/b".into(), aside: vec!["/a".into(), "/b".into()], outside: vec!["archive.mailcraft".into()] },
        RestoredAtStart::NotDone { from: "/Volumes/Backups/b".into(), why: "it isn't there".into() },
        RestoredAtStart::NotDone { from: String::new(), why: "a restore's record is damaged".into() },
    ] {
        folder_backups::tell_restored(&mut a.session, &restored);
    }
    let path = folder.join(&name).to_string_lossy().into_owned();
    ended(&mut a, BackupReport { path: Some(path), files: 12, bytes: 3 << 30, notes, ..BackupReport::default() });
    draw(&mut a);
    let failures = [
        BackupFailure::FolderMissing { folder: "/Volumes/Backups".into() },
        BackupFailure::InsideDataFolder,
        BackupFailure::NoRoom { needs: 46 << 30, free: 12 << 30 },
        BackupFailure::NotPermitted { path: "/Volumes/Backups".into() },
        BackupFailure::KeptChanging { path: "settings/accounts.json".into() },
        BackupFailure::Disk { path: "/Volumes/Backups".into(), error: "read-only file system".into() },
        BackupFailure::Unsupported,
        BackupFailure::Other { error: "not a backup's name".into() },
    ];
    for error in failures {
        a.session.backups.running = Some(scheduled_running(&folder));
        ended(&mut a, BackupReport { error: Some(error), ..BackupReport::default() });
        draw(&mut a);
    }
    // Overdue, and the needs-you item from before MailCraft started.
    a.session.backups.last = None;
    desk.set(NOW + 4 * 86_400);
    draw(&mut a);
    a.ui.backstage = None;
    frame(ctx, &mut a, vec![]);
}

/// A backup folder on disk, made of the window's own data folder: what Restore a backup… is given.
fn a_backup_of(a: &MailApp, folder: &std::path::Path) -> PathBuf {
    let store = a.session.store.clone().unwrap();
    let to = folder.join("MailCraft backup 2026-10-01 0300");
    mailcraft_engine::store::location::backups::back_up(store.root(), &store.data_files_dir().unwrap(), &to, &[], None).unwrap();
    to
}

#[test]
fn a_backup_restored_is_asked_for_waits_for_the_next_start_and_can_be_called_off() {
    let (mut a, jobs, desk, folder) = with_data_folder("restore");
    let ctx = egui::Context::default();
    show_options(&mut a);
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Restore a backup…") && has(&texts, "set aside beside it until you delete it"), "{texts:?}");
    // The picker cancelled: nothing.
    a.act(Action::FolderBackup(BackupAction::Restore));
    assert!(a.ui.dialog.is_none() && a.session.backup_status()["restore"].is_null());
    // A folder that isn't a backup: said why, nothing asked for, no question.
    *desk.restore_from.borrow_mut() = Some(folder.clone());
    a.act(Action::FolderBackup(BackupAction::Restore));
    let last = a.session.notices.last().unwrap();
    assert!(last.error && last.text.contains("isn't a MailCraft backup"), "{}", last.text);
    assert!(a.ui.dialog.is_none() && a.session.backup_status()["restore"].is_null());

    // A backup: checked, left for the next start, and the question to quit now.
    let backup = a_backup_of(&a, &folder);
    *desk.restore_from.borrow_mut() = Some(backup.clone());
    a.act(Action::FolderBackup(BackupAction::Restore));
    assert!(matches!(a.ui.dialog, Some(Dialog::RestoreAsked)));
    assert!(jobs.take().is_empty(), "nothing is done until the next start");
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Quit to restore the backup?") && has(&texts, "Later") && has(&texts, "Quit MailCraft"), "{texts:?}");
    // Later: it waits, said on the card with Cancel; on Open & Export's card too.
    a.ui.dialog = None;
    let waiting = format!("The backup in {} is restored the next time MailCraft starts.", backup.display());
    assert!(has(&drawn(&ctx, &mut a), &waiting));
    show_open(&mut a);
    assert!(has(&drawn(&ctx, &mut a), &waiting));
    a.act(Action::FolderBackup(BackupAction::CancelRestore));
    assert!(!has(&drawn(&ctx, &mut a), &waiting), "called off");
    assert!(a.session.backup_status()["restore"].is_null());

    // Asked again, and Quit MailCraft: MailCraft closes as Exit closes it.
    a.act(Action::FolderBackup(BackupAction::Restore));
    a.act(Action::FolderBackup(BackupAction::QuitToRestore));
    assert!(a.ui.dialog.is_none());
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.quit_wanted, "the window's close ends MailCraft");
    assert!(!a.session.backup_status()["restore"].is_null(), "still waiting for the start");
}

/// Gap 20: a folder a restore set aside is on the Backups card, with Open folder and Delete…,
/// which asks first and deletes it; one MailCraft didn't set aside isn't offered.
#[test]
fn a_folder_a_restore_set_aside_is_deleted_when_asked() {
    let (mut a, _, _, _) = with_data_folder("set-aside");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let root = a.session.store.clone().unwrap().root().to_path_buf();
    let aside = root.with_file_name("app before restore 2026-12-14 1030");
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(aside.join(mailcraft_engine::store::location::backups::ASIDE_MARK), b"").unwrap();
    let by_hand = root.with_file_name("app before restore 2020-01-01 0000");
    std::fs::create_dir_all(&by_hand).unwrap();
    // The data files' folder set aside by the same restore, beside its own.
    let files = a.session.store.clone().unwrap().data_files_dir().unwrap();
    let files_aside = files.with_file_name("MailCraft Files before restore 2026-12-14 1030");
    std::fs::create_dir_all(&files_aside).unwrap();
    std::fs::write(files_aside.join(mailcraft_engine::store::location::backups::ASIDE_MARK), b"").unwrap();
    show_options(&mut a);
    a.ui.backups.stale = true;
    let texts = drawn(&ctx, &mut a);
    let folder = aside.display().to_string();
    assert!(has(&texts, "Set aside by a restore") && has(&texts, &folder) && has(&texts, "Delete…"), "{texts:?}");
    assert!(!has(&texts, &by_hand.display().to_string()), "not MailCraft's: {texts:?}");
    // Each folder's buttons are told apart by a screen reader, by the folder's name.
    let names: Vec<String> = named(&ctx, &mut a, egui::vec2(1280.0, 800.0)).iter().filter_map(|n| n.label.clone()).collect();
    for name in ["app before restore 2026-12-14 1030", "MailCraft Files before restore 2026-12-14 1030"] {
        for button in ["Open folder", "Delete…"] {
            assert!(names.iter().any(|n| *n == format!("{name}: {button}")), "{name}: {button} in {names:?}");
        }
    }
    a.act(Action::Dialog(Dialog::DeleteSetAside { folder: files_aside.display().to_string() }));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Delete folder");
    frame(&ctx, &mut a, vec![]);
    assert!(!files_aside.exists());

    a.act(Action::Dialog(Dialog::DeleteSetAside { folder: folder.clone() }));
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Delete the folder set aside?") && has(&texts, "This can't be undone."), "{texts:?}");
    assert!(aside.is_dir(), "nothing deleted before it's asked");
    click_named(&ctx, &mut a, "Delete folder");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    assert!(!aside.exists() && by_hand.is_dir());
    assert_eq!(a.session.notices.last().map(|n| n.text.as_str()), Some("The folder set aside is deleted"));
    assert!(!has(&drawn(&ctx, &mut a), "Set aside by a restore"), "no longer offered");
}

#[test]
fn the_window_says_how_a_restore_at_the_start_went() {
    let dir = scratch("backups-restored");
    let said = |restored: RestoredAtStart| {
        let store = scratch_store(Store::open_packed(dir.join("app"), dir.join("MailCraft Files")).unwrap());
        let desk = Desk {
            now: Arc::new(AtomicI64::new(NOW)),
            folder: Shared::new(None),
            update: Shared::new(UpdateState::None),
            restore_from: Shared::new(None),
            restored: Shared::new(Some(restored)),
        };
        let a = MailApp::new(Session::open(Some(store), Clock::new(NOW, 0)), Box::new(Jobs::default()), Box::new(desk));
        a.session.notices.iter().map(|n| (n.text.clone(), n.error)).collect::<Vec<_>>()
    };
    let done = said(RestoredAtStart::Done {
        from: "/Volumes/Backups/b".into(),
        aside: vec!["/data/MailCraft before restore 2026-12-14 1030".into()],
        outside: vec!["archive.mailcraft".into()],
    });
    assert_eq!(
        done,
        [
            (
                "The backup from /Volumes/Backups/b is restored. What MailCraft kept before is set aside in /data/MailCraft before restore 2026-12-14 1030.".to_string(),
                false
            ),
            (
                "Not in the backup, as they were kept outside the data files' folder: archive.mailcraft. Open them again if they aren't where they were.".to_string(),
                true
            ),
        ]
    );
    let not_done = said(RestoredAtStart::NotDone { from: "/Volumes/Backups/b".into(), why: "it isn't there".into() });
    assert_eq!(not_done, [("The backup from /Volumes/Backups/b wasn't restored, and everything is as it was: it isn't there".to_string(), true)]);
    let damaged = said(RestoredAtStart::NotDone { from: String::new(), why: "a restore's record is damaged".into() });
    assert_eq!(damaged, [("A restore wasn't done, and everything is as it was: a restore's record is damaged".to_string(), true)]);
}

/// The backup password the window handed on to be kept or forgotten since, as the next frame
/// hands its jobs to the backend.
fn password_handed_on(ctx: &egui::Context, a: &mut MailApp, jobs: &Jobs) -> Option<(BackupKey, Option<Secret>)> {
    frame(ctx, a, vec![]);
    jobs.take().into_iter().find_map(|j| if let Job::SaveBackupPassword { key, password } = j { Some((key, password)) } else { None })
}

/// Lock backups with a password: turned on, the password is asked for, typed twice, then kept
/// in the keychain (the job the window hands on) and the card says backups are locked; one the
/// keychain couldn't keep is said there, and they're unlocked again; turned off, it's forgotten.
#[test]
fn backups_are_locked_with_a_password_asked_for_as_the_switch_is_turned_on() {
    let (mut a, jobs, _, folder) = with_data_folder("lock");
    let ctx = egui::Context::default();
    daily(&mut a, &folder);
    show_options(&mut a);
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Lock backups with a password") && has(&texts, "Anyone with the drive can read"), "{texts:?}");
    a.act(Action::FolderBackup(BackupAction::Lock(true)));
    assert!(matches!(a.ui.dialog, Some(Dialog::LockBackups(_))));
    assert!(has(&drawn(&ctx, &mut a), "the names of its files too"));
    a.ui.dialog = None;
    a.act(Action::LockBackups { password: "studio pass".into() });
    let saved = password_handed_on(&ctx, &mut a, &jobs);
    assert_eq!(saved, Some((BackupKey::Backups, Some(Secret("studio pass".into())))));
    assert!(has(&drawn(&ctx, &mut a), "Backups made from now on are encrypted"));

    // The keychain couldn't keep it: said, and unlocked again.
    a.session.apply(MailEvent::BackupPasswordSaved { key: BackupKey::Backups, error: Some("the keychain is locked".into()) });
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "couldn't be kept in this computer's keychain: the keychain is locked"), "{texts:?}");
    assert!(has(&texts, "Anyone with the drive can read"), "{texts:?}");

    a.act(Action::LockBackups { password: "studio pass".into() });
    password_handed_on(&ctx, &mut a, &jobs);
    a.act(Action::FolderBackup(BackupAction::Lock(false)));
    let saved = password_handed_on(&ctx, &mut a, &jobs);
    assert_eq!(saved, Some((BackupKey::Backups, None)));
    assert!(a.ui.dialog.is_none());
}

/// A locked backup picked to restore asks for its password first: a wrong one is said under it
/// and nothing is asked for; the right one leaves it for the next start (its password handed on
/// to be kept in the keychain), and the question to quit follows.
#[test]
fn a_locked_backup_restored_from_the_window_asks_for_its_password() {
    let (mut a, jobs, desk, folder) = with_data_folder("restore-locked");
    let ctx = egui::Context::default();
    let store = a.session.store.clone().unwrap();
    let backup = folder.join("Locked");
    let password = mailcraft_engine::store::location::backups::Password::new("studio pass");
    mailcraft_engine::store::location::backups::back_up(store.root(), &store.data_files_dir().unwrap(), &backup, &[], Some(&password)).unwrap();
    // The store's words for a wrong one are the ones the window translates.
    assert_eq!(mailcraft_engine::store::location::backups::BackupFailure::WrongPassword.to_string(), crate::app::folder_backups::WRONG_PASSWORD);
    show_options(&mut a);
    *desk.restore_from.borrow_mut() = Some(backup.clone());
    a.act(Action::FolderBackup(BackupAction::Restore));
    assert!(matches!(&a.ui.dialog, Some(Dialog::RestoreLocked(f)) if f.folder == backup.to_string_lossy()));
    assert!(a.session.backup_status()["restore"].is_null());
    let texts = drawn(&ctx, &mut a);
    assert!(has(&texts, "Restore a locked backup") && has(&texts, "The backup's password"), "{texts:?}");

    let from = backup.to_string_lossy().into_owned();
    a.act(Action::RestoreLocked { folder: from.clone(), password: "studio".into() });
    assert!(matches!(&a.ui.dialog, Some(Dialog::RestoreLocked(f)) if f.error.as_deref() == Some("That isn't the backup's password.")));
    assert!(has(&drawn(&ctx, &mut a), "That isn't the backup's password."));
    assert!(a.session.backup_status()["restore"].is_null());
    password_handed_on(&ctx, &mut a, &jobs);

    a.act(Action::RestoreLocked { folder: from.clone(), password: "studio pass".into() });
    assert!(matches!(a.ui.dialog, Some(Dialog::RestoreAsked)));
    assert_eq!(a.session.backup_status()["restore"]["from"], from.as_str());
    let kept = password_handed_on(&ctx, &mut a, &jobs);
    assert_eq!(kept, Some((BackupKey::Restore, Some(Secret("studio pass".into())))));
}
