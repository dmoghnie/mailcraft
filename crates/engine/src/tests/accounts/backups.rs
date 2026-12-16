//! Engine tests: the data folder backed up on its schedule, when MailCraft is left alone (or a
//! whole period late), never from `tick()` alone, never beside an import or a compaction, never
//! where there's no data folder; and by hand, which only the person does.

use mailcraft_model::job::{BackupFailure, BackupKey, BackupLock, BackupPhase, BackupReport, CompactReport, DataFileHealth, Secret, Work};

use super::*;
use crate::{BACKUP_RETRY_AFTER_S, BACKUP_START_AFTER_S, CmdResult, IDLE_AFTER_S};

const DAY: i64 = 86_400;

/// A session over a store of data files, with one account kept in one, and the folder its
/// backups go in (named only: the engine never writes there).
fn with_data_file(name: &str) -> (Session, String, String) {
    let dir = scratch(&format!("backups-{name}"));
    let store = Store::open_packed(dir.join("app"), dir.join("MailCraft Files")).unwrap();
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox = mailcraft_model::Folder { account: id.clone(), path: "INBOX".into(), selectable: true, ..Default::default() };
    s.store.as_ref().unwrap().save_folders(&id, &[inbox]).unwrap();
    assert!(s.backs_up_folder());
    s.take_jobs();
    let folder = dir.join("Backups").display().to_string();
    (s, id, folder)
}

fn idle(s: &mut Session, seconds: u64) {
    s.run("dataFile.idle", &json!({ "seconds": seconds })).unwrap();
}

/// The backup asked for by the jobs queued since: its folder, name, how many kept, and whether
/// it's the schedule's. Other jobs are let go.
fn asked(s: &mut Session) -> Option<(String, String, u32, bool)> {
    s.take_jobs().into_iter().find_map(|j| match j {
        Job::BackUp { folder, name, keep, scheduled, .. } => Some((folder, name, keep, scheduled)),
        _ => None,
    })
}

/// The backup being made, made into `folder` as `name`.
fn made(s: &mut Session, folder: &str, name: &str) {
    let report = BackupReport { path: Some(format!("{folder}/{name}")), files: 4, bytes: 5 << 20, ..BackupReport::default() };
    s.apply(Event::BackedUp { report: Box::new(report) });
}

fn failed(s: &mut Session, error: BackupFailure) {
    s.apply(Event::BackedUp { report: Box::new(BackupReport { error: Some(error), ..BackupReport::default() }) });
}

fn at(s: &mut Session, t: i64) {
    s.set_clock(t, 0);
}

#[test]
fn a_daily_backup_waits_for_mailcraft_to_be_left_alone_and_a_late_one_doesnt() {
    let (mut s, _, folder) = with_data_file("daily");
    s.run("backup.schedule", &json!({"every": "day", "folder": folder, "keep": 5})).unwrap();
    // Not in MailCraft's first minutes, left alone or not.
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "just started");
    // Then the first, at once: none was ever made (it has just been turned on).
    at(&mut s, NOW + BACKUP_START_AFTER_S);
    idle(&mut s, 0);
    let (to, name, keep, scheduled) = asked(&mut s).expect("the first backup");
    assert_eq!((to.as_str(), keep, scheduled), (folder.as_str(), 5, true));
    assert!(name.starts_with("MailCraft backup ") && !name.contains(':'), "{name}");
    assert!(s.backups.running.as_ref().is_some_and(|r| r.scheduled && r.phase == BackupPhase::Measuring));
    // While it's made: another isn't asked for, and it's followed.
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "one at a time");
    let work = Work { done: 2, total: 4, bytes_done: 1 << 20, bytes_total: 5 << 20 };
    s.apply(Event::BackingUp { phase: BackupPhase::Copying, work });
    assert_eq!(s.backups.running.as_ref().map(|r| (r.phase, r.work)), Some((BackupPhase::Copying, work)));
    made(&mut s, &folder, &name);
    assert!(s.backups.running.is_none());
    let status = s.run("backup.status", &json!({})).unwrap();
    assert_eq!(status["schedule"]["lastOk"]["name"], name.as_str(), "{status}");
    assert_eq!((status["due"].as_bool(), status["overdue"].as_bool(), status["available"].as_bool()), (Some(false), Some(false), Some(true)));
    assert_eq!(status["last"]["scheduled"], true);

    // Not again the same day, however long MailCraft is left alone.
    let first = NOW + BACKUP_START_AFTER_S;
    at(&mut s, first + DAY - 1);
    idle(&mut s, 10 * IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "not a day yet");
    // A day on: due, but only made once MailCraft is left alone.
    at(&mut s, first + DAY);
    idle(&mut s, IDLE_AFTER_S - 1);
    assert_eq!(asked(&mut s), None, "the person is working");
    assert_eq!(s.run("backup.status", &json!({})).unwrap()["due"], true);
    idle(&mut s, IDLE_AFTER_S);
    let (_, name, _, _) = asked(&mut s).expect("left alone");
    made(&mut s, &folder, &name);

    // Never left alone for a whole day after it was due: made all the same.
    let second = first + DAY;
    at(&mut s, second + 2 * DAY - 1);
    idle(&mut s, 0);
    assert_eq!(asked(&mut s), None, "due less than a day");
    at(&mut s, second + 2 * DAY);
    idle(&mut s, 0);
    assert!(asked(&mut s).is_some_and(|(_, _, _, scheduled)| scheduled), "a whole day late");
}

#[test]
fn a_weekly_backup_comes_a_week_after_the_last() {
    let (mut s, _, folder) = with_data_file("weekly");
    s.run("backup.schedule", &json!({"every": "week", "folder": folder})).unwrap();
    at(&mut s, NOW + BACKUP_START_AFTER_S);
    idle(&mut s, IDLE_AFTER_S);
    let (_, name, keep, _) = asked(&mut s).unwrap();
    assert_eq!(keep, 7, "the default");
    made(&mut s, &folder, &name);
    let made_at = NOW + BACKUP_START_AFTER_S;
    for day in 1..7 {
        at(&mut s, made_at + day * DAY);
        idle(&mut s, IDLE_AFTER_S);
        assert_eq!(asked(&mut s), None, "day {day}");
    }
    at(&mut s, made_at + 7 * DAY);
    idle(&mut s, IDLE_AFTER_S);
    assert!(asked(&mut s).is_some());
    // Overdue once no backup has been made for three weeks.
    s.apply(Event::BackedUp { report: Box::new(BackupReport { cancelled: true, ..BackupReport::default() }) });
    at(&mut s, made_at + 21 * DAY - 1);
    assert_eq!(s.backup_status()["overdue"], false);
    at(&mut s, made_at + 21 * DAY);
    assert_eq!(s.backup_status()["overdue"], true);
    // Turned off: never due.
    s.run("backup.schedule", &json!({"every": "off"})).unwrap();
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None);
    assert_eq!(s.backup_status()["overdue"], false);
}

#[test]
fn ticking_alone_never_backs_up() {
    // `mailcraft-cli`, the MCP server and the phones tick, but never say MailCraft is idle.
    let (mut s, _, folder) = with_data_file("ticks");
    s.run("backup.schedule", &json!({"every": "day", "folder": folder})).unwrap();
    for day in 0..10 {
        at(&mut s, NOW + BACKUP_START_AFTER_S + day * DAY);
        for _ in 0..3 {
            s.tick();
        }
        assert_eq!(asked(&mut s), None, "day {day}");
    }
    assert!(s.backups.running.is_none());
}

#[test]
fn a_failure_waits_an_hour_and_a_backup_stopped_by_hand_too() {
    let (mut s, _, folder) = with_data_file("retry");
    s.run("backup.schedule", &json!({"every": "day", "folder": folder})).unwrap();
    let start = NOW + BACKUP_START_AFTER_S;
    at(&mut s, start);
    idle(&mut s, IDLE_AFTER_S);
    assert!(asked(&mut s).is_some());
    failed(&mut s, BackupFailure::FolderMissing { folder: folder.clone() });
    let status = s.backup_status();
    assert_eq!(status["schedule"]["lastFailure"], start, "{status}");
    assert!(status["last"]["report"]["error"].is_object(), "{status}");
    at(&mut s, start + BACKUP_RETRY_AFTER_S - 1);
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "within the hour");
    // The hour's wait is the schedule's: a MailCraft started again keeps it.
    let store = s.store.clone().unwrap();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(start + 60, 0));
    at(&mut again, start + 60 + BACKUP_START_AFTER_S);
    idle(&mut again, IDLE_AFTER_S);
    assert_eq!(asked(&mut again), None, "within the hour, after a start");
    drop(again);
    at(&mut s, start + BACKUP_RETRY_AFTER_S);
    idle(&mut s, IDLE_AFTER_S);
    let (_, name, _, _) = asked(&mut s).expect("an hour on");
    made(&mut s, &folder, &name);
    assert!(s.backup_status()["schedule"]["lastFailure"].is_null(), "made: the failure is behind it");

    // Stopped by the person: not begun again at the next idle, but an hour on.
    let next = start + BACKUP_RETRY_AFTER_S + DAY;
    at(&mut s, next);
    idle(&mut s, IDLE_AFTER_S);
    assert!(asked(&mut s).is_some());
    s.run("backup.stop", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::StopBackup]));
    assert!(s.run("backup.stop", &json!({})).is_ok() && s.take_jobs().is_empty(), "asked once");
    s.apply(Event::BackedUp { report: Box::new(BackupReport { cancelled: true, ..BackupReport::default() }) });
    assert_eq!(s.run("backup.stop", &json!({})), Err(CmdError::Disabled("no backup is being made".into())));
    at(&mut s, next + 60);
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "stopped by hand");
    at(&mut s, next + BACKUP_RETRY_AFTER_S);
    idle(&mut s, IDLE_AFTER_S);
    assert!(asked(&mut s).is_some(), "an hour on");
}

#[test]
fn a_backup_and_an_import_or_a_compaction_never_run_side_by_side() {
    let (mut s, id, folder) = with_data_file("beside");
    s.run("backup.schedule", &json!({"every": "day", "folder": folder})).unwrap();
    at(&mut s, NOW + BACKUP_START_AFTER_S);

    // A compaction running: no backup, on the schedule or by hand.
    s.run("dataFile.compact", &json!({"account": id})).unwrap();
    s.take_jobs();
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "compacting");
    assert!(matches!(s.run("backup.now", &json!({})), Err(CmdError::Failed(e)) if e.contains("compacted")));
    s.apply(Event::Compacted { account: id.clone(), report: Box::new(CompactReport::default()) });
    s.take_jobs();

    // An import running: none on the schedule.
    let imported = s.run("account.importPst", &json!({"path": "/Mail/Archive.pst"})).unwrap()["account"].as_str().unwrap().to_string();
    assert!(s.import_state(&imported).is_some_and(|st| st.live));
    s.take_jobs();
    idle(&mut s, IDLE_AFTER_S);
    assert_eq!(asked(&mut s), None, "importing");
    let report = mailcraft_model::job::ImportReport { runs: 1, ..Default::default() };
    s.apply(Event::Imported { account: imported, messages: 0, skipped: 0, done: true, error: None, report: Some(Box::new(report)) });
    assert!(!s.import_running());
    s.take_jobs();

    // Nothing else: begun. While it's made, no compaction begins: by hand, at idle, or as
    // MailCraft closes, and a data file measured as needing it waits.
    idle(&mut s, IDLE_AFTER_S);
    assert!(asked(&mut s).is_some());
    assert!(matches!(s.run("dataFile.compact", &json!({"account": id})), Err(CmdError::Failed(e)) if e.contains("backup")));
    at(&mut s, NOW + 2 * DAY);
    s.run("dataFile.idle", &json!({"seconds": IDLE_AFTER_S})).unwrap();
    assert!(s.take_jobs().is_empty(), "nothing measured while a backup is made");
    s.run("dataFile.health", &json!({"account": id})).unwrap();
    let bloated = DataFileHealth { file_bytes: 5 << 30, live_bytes: 4 << 30, reclaimable: 1 << 30, recompressed: true, ..DataFileHealth::default() };
    s.apply(Event::DataFileHealth { account: id.clone(), health: Some(Box::new(bloated)), error: None });
    assert!(s.compaction.running.is_empty(), "measured as needing it: waits");
    s.run("dataFile.compactOnClose", &json!({"on": true})).unwrap();
    assert!(s.close_compactions().is_empty(), "not as MailCraft closes");
    // Made: compacting can begin again.
    let name = s.backups.running.as_ref().unwrap().name.clone();
    made(&mut s, &folder, &name);
    assert!(!s.close_compactions().is_empty());
    s.run("dataFile.compact", &json!({"account": id})).unwrap();
    // While a compaction has a file to itself, the status is still there: it touches no
    // account.
    s.apply(Event::Compacting {
        account: id.clone(),
        phase: mailcraft_model::job::CompactPhase::Exclusive,
        work: Work::default(),
        exclusive_s: None,
    });
    assert!(s.run("backup.status", &json!({})).is_ok());
}

#[test]
fn no_import_begins_while_a_backup_is_made_nor_one_by_hand_while_an_import_runs() {
    let (mut s, _, folder) = with_data_file("imports");
    // An import running: no backup by hand either (its writes would outgrow what the backup
    // notes of the files it copies).
    let imported = s.run("account.importPst", &json!({"path": "/Mail/Archive.pst"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let refused = s.run("backup.now", &json!({"folder": folder}));
    assert!(matches!(&refused, Err(CmdError::Failed(e)) if e.contains("imported")), "{refused:?}");
    assert!(s.backups.running.is_none() && asked(&mut s).is_none());
    // Stopped, it waits on the person: it writes nothing, so a backup can be made.
    s.run("account.stopImport", &json!({"account": imported})).unwrap();
    let report = mailcraft_model::job::ImportReport { stopped: Some(mailcraft_model::job::StopHow::Cancel), runs: 1, ..Default::default() };
    s.apply(Event::Imported { account: imported.clone(), messages: 0, skipped: 0, done: true, error: None, report: Some(Box::new(report)) });
    assert!(!s.import_running());
    s.take_jobs();
    s.run("backup.now", &json!({"folder": folder})).unwrap();
    assert!(asked(&mut s).is_some());

    // While it's made, no import begins: a new one, one gone on with or started again, nor a
    // new account's data file (and the account isn't added without it).
    let held = |r: CmdResult| matches!(&r, Err(CmdError::Failed(e)) if e.contains("backup"));
    let accounts = s.accounts.len();
    assert!(held(s.run("account.importPst", &json!({"path": "/Mail/Other.pst"}))));
    assert!(held(s.run("account.resumeImport", &json!({"account": imported}))));
    assert!(held(s.run("account.restartImport", &json!({"account": imported}))));
    let pop = json!({"email": "ana@example.org", "password": "pw", "pop": true, "pst": "/Mail/old.pst"});
    assert!(held(s.run("account.add", &pop)));
    assert_eq!(s.accounts.len(), accounts, "nothing added");
    assert!(!s.import_running() && !s.take_jobs().iter().any(|j| matches!(j, Job::ImportPst { .. })));
    // Made: an import can begin again.
    let name = s.backups.running.as_ref().unwrap().name.clone();
    made(&mut s, &folder, &name);
    s.run("account.resumeImport", &json!({"account": imported})).unwrap();
    assert!(s.import_running());
}

#[test]
fn there_are_no_backups_without_a_data_folder_on_disk() {
    // A cache in memory (the browser's, a phone's) and one on disk without data files.
    for store in [Store::memory(), temp("backups-no-files")] {
        let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
        assert!(!s.backs_up_folder());
        let disabled = |r: CmdResult| matches!(r, Err(CmdError::Disabled(e)) if e.contains("aren't made here"));
        assert!(disabled(s.run("backup.schedule", &json!({"every": "day", "folder": "/Volumes/Backups"}))));
        assert!(disabled(s.run("backup.now", &json!({"folder": "/Volumes/Backups"}))));
        let status = s.run("backup.status", &json!({})).unwrap();
        assert_eq!((status["available"].as_bool(), status["schedule"].is_null()), (Some(false), true), "{status}");
        at(&mut s, NOW + 30 * DAY);
        idle(&mut s, IDLE_AFTER_S);
        s.tick();
        assert_eq!(asked(&mut s), None);
    }
}

#[test]
fn a_backup_by_hand_goes_where_asked_and_keeps_that_folder_when_there_was_none() {
    let (mut s, _, folder) = with_data_file("by-hand");
    // No folder yet: one has to be named.
    assert!(matches!(s.run("backup.now", &json!({})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("backup.now", &json!({"folder": "relative/folder"})), Err(CmdError::Params(_))));
    // At once, in MailCraft's first minutes and with the person working.
    let status = s.run("backup.now", &json!({"folder": folder})).unwrap();
    assert_eq!(status["running"]["scheduled"], false, "{status}");
    let (to, name, keep, scheduled) = asked(&mut s).unwrap();
    assert_eq!((to.as_str(), keep, scheduled), (folder.as_str(), 7, false));
    assert_eq!(s.run("backup.now", &json!({})), Err(CmdError::Disabled("a backup is being made already".into())));
    made(&mut s, &folder, &name);
    let status = s.backup_status();
    assert_eq!(status["schedule"]["folder"], folder.as_str(), "{status}");
    assert_eq!(status["schedule"]["every"], "off", "made by hand: the schedule stays off");
    assert_eq!(status["last"]["scheduled"], false);
    // Once more, to the schedule's folder; another named goes there this once.
    s.run("backup.now", &json!({})).unwrap();
    assert_eq!(asked(&mut s).map(|a| a.0), Some(folder.clone()));
    failed(&mut s, BackupFailure::NoRoom { needs: 9, free: 1 });
    let usb = format!("{folder}-usb");
    s.run("backup.now", &json!({"folder": usb})).unwrap();
    assert_eq!(asked(&mut s).map(|a| a.0), Some(usb));
    assert_eq!(s.backup_status()["schedule"]["folder"], folder.as_str());
}

#[test]
fn the_schedule_is_checked_before_it_is_kept() {
    let (mut s, _, folder) = with_data_file("schedule-params");
    let params = |r: CmdResult| matches!(r, Err(CmdError::Params(_)));
    assert!(params(s.run("backup.schedule", &json!({"every": "day"}))), "on with no folder");
    assert!(params(s.run("backup.schedule", &json!({"every": "hourly", "folder": folder}))));
    assert!(params(s.run("backup.schedule", &json!({"keep": 0}))));
    assert!(params(s.run("backup.schedule", &json!({"keep": 31}))));
    assert!(params(s.run("backup.schedule", &json!({"keep": "five"}))));
    assert!(params(s.run("backup.schedule", &json!({"folder": "Backups"}))));
    assert!(params(s.run("backup.schedule", &json!({"folder": 5}))));
    assert_eq!(s.backup_status()["schedule"]["every"], "off", "nothing kept");
    s.run("backup.schedule", &json!({"folder": folder, "keep": 30})).unwrap();
    s.run("backup.schedule", &json!({"every": "week"})).unwrap();
    let schedule = s.backup_status()["schedule"].clone();
    assert_eq!((schedule["every"].as_str(), schedule["keep"].as_u64(), schedule["folder"].as_str()), (Some("week"), Some(30), Some(folder.as_str())));
    // Kept in the data folder, set and all: what a backup is asked for is of one set.
    let kept = s.store.as_ref().unwrap().backup_schedule().unwrap().unwrap();
    at(&mut s, NOW + BACKUP_START_AFTER_S);
    idle(&mut s, IDLE_AFTER_S);
    let set = s.take_jobs().into_iter().find_map(|j| if let Job::BackUp { set, .. } = j { Some(set) } else { None });
    assert_eq!(set, Some(kept.set));
}

#[test]
fn agents_never_back_up_but_can_see_how_backups_go() {
    let (mut s, _, _) = with_data_file("agents");
    s.prefs.agents_run = true;
    for id in ["backup.now", "backup.stop", "backup.schedule", "backup.lock", "backup.restore", "backup.cancelRestore", "backup.deleteSetAside"] {
        let refused = s.agent_may_run(id, &json!({})).unwrap_err();
        assert!(refused.contains("backs up its data folder"), "{id}: {refused}");
    }
    // Nor say MailCraft is left alone, which begins the schedule's backup: only the window does.
    let refused = s.agent_may_run("dataFile.idle", &json!({"seconds": 1_000_000})).unwrap_err();
    assert!(refused.contains("left it alone"), "{refused}");
    assert!(s.run("options.agentsAlways", &json!({"allow": "dataFile.idle"})).is_err(), "nor let run unasked");
    assert_eq!(s.agent_may_run("backup.status", &json!({})), Ok("Backup status"));
    // The MCP servers' are refused as they were.
    assert!(s.agent_command("mcpServer.save").unwrap_err().contains("MCP server"));
}

#[test]
fn the_backup_commands_survive_junk_params_where_backups_are_made() {
    // `every_command_survives_junk_params` runs them where they're off (no data files).
    let (mut s, _, folder) = with_data_file("junk");
    let junk = [
        json!(null),
        json!({}),
        json!({"folder": [], "every": {"a": 1}, "keep": -5}),
        json!({"folder": "", "every": "", "keep": 1e300}),
        json!({"folder": "\u{0}/x", "every": 7, "keep": "7"}),
        json!({"folder": "x".repeat(10_000), "keep": 2.5}),
    ];
    for id in [
        "backup.schedule",
        "backup.now",
        "backup.status",
        "backup.stop",
        "backup.lock",
        "backup.restore",
        "backup.cancelRestore",
        "backup.deleteSetAside",
    ] {
        for p in &junk {
            let _ = s.run(id, p);
        }
    }
    let schedule = s.backup_status()["schedule"].clone();
    assert!(schedule["folder"].is_null() && schedule["every"] == "off", "nothing junk kept: {schedule}");
    assert!(s.backup_status()["restore"].is_null(), "no restore asked for from junk");
    s.run("backup.schedule", &json!({"every": "day", "folder": folder})).unwrap();
}

/// A restore from the window: the backup checked as it's asked for (never one that isn't, nor a
/// relative path), waiting for the next start as `backup.status` says, and called off; nothing
/// of the data folder changes meanwhile. Where there are no backups, there's no restore.
#[test]
fn a_restore_is_asked_for_checked_and_called_off_and_waits_for_the_next_start() {
    let (mut s, _, folder) = with_data_file("restore");
    let store = s.store.clone().unwrap();
    let (root, files) = (store.root().to_path_buf(), store.data_files_dir().unwrap());
    let backup = std::path::Path::new(&folder).join("MailCraft backup 2026-12-01 0300");
    mailcraft_store::location::backups::back_up(&root, &files, &backup, &[], None).unwrap();
    assert!(s.backup_status()["restore"].is_null());
    assert!(matches!(s.run("backup.restore", &json!({})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("backup.restore", &json!({"folder": "Backups/b"})), Err(CmdError::Params(_))));
    let not_one = s.run("backup.restore", &json!({"folder": folder}));
    assert!(matches!(&not_one, Err(CmdError::Failed(e)) if e.contains("isn't a MailCraft backup")), "{not_one:?}");
    let inside = s.run("backup.restore", &json!({"folder": files.display().to_string()}));
    assert!(matches!(&inside, Err(CmdError::Failed(e)) if e.contains("inside MailCraft's data folders")), "{inside:?}");
    assert!(s.backup_status()["restore"].is_null(), "nothing asked for");

    let status = s.run("backup.restore", &json!({"folder": backup.display().to_string()})).unwrap();
    assert_eq!(status["restore"]["from"], backup.display().to_string(), "{status}");
    assert_eq!(status["restore"]["asked"], NOW);
    // Nothing is done until the next start (a password kept for one asked before is forgotten).
    let jobs = s.take_jobs();
    assert!(matches!(&jobs[..], [Job::SaveBackupPassword { key: BackupKey::Restore, password: None }]), "{jobs:?}");
    assert!(store.load_folders(&s.accounts[0].config.id).is_ok(), "the data folder goes on as it was");
    let status = s.run("backup.cancelRestore", &json!({})).unwrap();
    assert!(status["restore"].is_null(), "{status}");
    assert!(s.run("backup.cancelRestore", &json!({})).is_ok(), "none waiting: nothing to call off");

    // A cache with no data files' folder has none.
    let mut s = Session::open(Some(Store::memory()), mailcraft_model::dates::Clock::new(NOW, 0));
    let disabled = |r: CmdResult| matches!(r, Err(CmdError::Disabled(e)) if e.contains("aren't made here"));
    assert!(disabled(s.run("backup.restore", &json!({"folder": backup.display().to_string()}))));
    assert!(disabled(s.run("backup.cancelRestore", &json!({}))));
}

/// Gap 20: the folders restores set aside are listed by `backup.status`, and
/// `backup.deleteSetAside` deletes one; never a folder MailCraft didn't set aside, nor the data
/// folder or the data files' folder in use.
#[test]
fn a_folder_a_restore_set_aside_is_listed_and_deleted_when_asked() {
    let (mut s, _, _) = with_data_file("set-aside");
    let store = s.store.clone().unwrap();
    let (root, files) = (store.root().to_path_buf(), store.data_files_dir().unwrap());
    assert_eq!(s.backup_status()["setAside"], json!([]));
    // As a restore that's done leaves it, and one named so by hand.
    let aside = root.with_file_name("app before restore 2026-12-14 1030");
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(aside.join(mailcraft_store::location::backups::ASIDE_MARK), b"").unwrap();
    std::fs::write(aside.join("accounts.json"), b"[]").unwrap();
    let by_hand = root.with_file_name("app before restore 2020-01-01 0000");
    std::fs::create_dir_all(&by_hand).unwrap();
    let aside_text = aside.display().to_string();
    assert_eq!(s.backup_status()["setAside"], json!([aside_text]));

    assert!(matches!(s.run("backup.deleteSetAside", &json!({})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("backup.deleteSetAside", &json!({"folder": "app before restore 2026-12-14 1030"})), Err(CmdError::Params(_))));
    for not_one in [&root, &files, &by_hand] {
        let r = s.run("backup.deleteSetAside", &json!({"folder": not_one.display().to_string()}));
        assert!(matches!(&r, Err(CmdError::Failed(e)) if e.contains("isn't a folder a restore set aside")), "{r:?}");
        assert!(not_one.is_dir());
    }
    let status = s.run("backup.deleteSetAside", &json!({"folder": aside_text})).unwrap();
    assert_eq!(status["setAside"], json!([]), "{status}");
    assert!(!aside.exists() && by_hand.is_dir());
    assert!(store.load_folders(&s.accounts[0].config.id).is_ok(), "the data folder goes on as it was");
}

/// `mailcraft-cli backup` asking the open window: a dated backup keeps the number asked for; it
/// and one filling a new folder are followed like any other but never kept in the schedule;
/// either is refused while a backup is made, so two never run.
#[test]
fn a_backup_another_program_asks_for_is_made_one_at_a_time() {
    use mailcraft_model::job::BackupAsk;
    let (mut s, _, folder) = with_data_file("asked");
    let ask = BackupAsk::Into { folder: folder.clone(), keep: Some(3) };
    s.back_up_asked(&ask).unwrap();
    let (to, name, keep, scheduled) = asked(&mut s).expect("a dated backup");
    assert_eq!((to.as_str(), keep, scheduled), (folder.as_str(), 3, false));
    assert!(s.back_up_asked(&ask).is_err() && s.back_up_now(Some(&folder)).is_err(), "one at a time");
    made(&mut s, &folder, &name);
    let status = s.run("backup.status", &json!({})).unwrap();
    assert_eq!(status["schedule"]["lastOk"], Value::Null, "{status}");
    assert_eq!(status["schedule"]["folder"], Value::Null, "the schedule's folder isn't chosen for it");
    assert_eq!(status["last"]["report"]["path"], format!("{folder}/{name}"), "said as the last backup: {status}");
    assert!(s.back_up_asked(&BackupAsk::Into { folder: folder.clone(), keep: Some(0) }).is_err(), "kept: 1 or more");
    assert!(s.back_up_asked(&BackupAsk::Into { folder: "Backups".into(), keep: None }).is_err(), "a full path");
    assert_eq!(asked(&mut s), None);

    let new = format!("{folder}/today");
    s.back_up_asked(&BackupAsk::NewFolder { folder: new.clone() }).unwrap();
    let job = s.take_jobs().into_iter().find(|j| matches!(j, Job::BackUp { .. }));
    assert!(matches!(&job, Some(Job::BackUp { folder, new_folder: true, scheduled: false, .. }) if *folder == new), "{job:?}");
    assert!(s.backups.running.as_ref().is_some_and(|r| r.new_folder && r.folder == new));
    assert!(s.back_up_asked(&ask).is_err(), "one at a time");
    failed(&mut s, BackupFailure::Other { error: "the folder has files in it".into() });
    let status = s.run("backup.status", &json!({})).unwrap();
    assert_eq!(status["schedule"]["lastOk"], Value::Null, "{status}");
    assert_eq!(status["schedule"]["lastFailure"], Value::Null, "{status}");
    assert!(status["last"]["report"]["error"].is_object(), "said as the last backup: {status}");
    // Ended, the next may begin.
    s.back_up_asked(&ask).unwrap();
    assert!(asked(&mut s).is_some());
    made(&mut s, &folder, "next");

    // `--password-stdin`: made locked with the password handed over; never an empty one, nor a
    // locked ask inside another.
    let password = Secret("studio pass".into());
    let locked = |backup: BackupAsk, password: &Secret| BackupAsk::Locked { backup: Box::new(backup), password: password.clone() };
    assert!(s.back_up_asked(&locked(ask.clone(), &Secret(String::new()))).is_err(), "an empty password");
    assert!(s.back_up_asked(&locked(locked(ask.clone(), &password), &password)).is_err(), "locked twice");
    assert!(s.take_jobs().is_empty());
    s.back_up_asked(&locked(ask.clone(), &password)).unwrap();
    let lock = s.take_jobs().into_iter().find_map(|j| if let Job::BackUp { lock, scheduled: false, .. } = j { Some(lock) } else { None });
    assert_eq!(lock, Some(BackupLock::Given(password)));
}

/// While backups are locked, one another program asks for without a password (a system
/// scheduler's `mailcraft-cli backup --into`) is locked with the kept one, as every backup is;
/// one handed a password is locked with that.
#[test]
fn a_backup_another_program_asks_for_is_locked_while_backups_are() {
    use mailcraft_model::job::BackupAsk;
    let (mut s, _, folder) = with_data_file("asked-locked");
    s.run("backup.lock", &json!({"password": "studio pass"})).unwrap();
    s.apply(Event::BackupPasswordSaved { key: BackupKey::Backups, error: None });
    s.take_jobs();
    let lock_asked = |s: &mut Session| s.take_jobs().into_iter().find_map(|j| if let Job::BackUp { lock, .. } = j { Some(lock) } else { None });
    for ask in [BackupAsk::Into { folder: folder.clone(), keep: None }, BackupAsk::NewFolder { folder: format!("{folder}/today") }] {
        s.back_up_asked(&ask).unwrap();
        assert_eq!(lock_asked(&mut s), Some(BackupLock::Kept), "{ask:?}");
        s.run("backup.stop", &json!({})).unwrap();
        s.apply(Event::BackedUp { report: Box::new(BackupReport { cancelled: true, ..BackupReport::default() }) });
    }
    let given = Secret("another pass".into());
    s.back_up_asked(&BackupAsk::Locked { backup: Box::new(BackupAsk::Into { folder, keep: None }), password: given.clone() }).unwrap();
    assert_eq!(lock_asked(&mut s), Some(BackupLock::Given(given)));
}

/// A dated backup `mailcraft-cli backup` asks the open window for is never the schedule's, as
/// when the command makes it with MailCraft quit: made into another folder, the schedule's own is
/// still due; failed or stopped, the schedule says no failure and its next isn't held off.
#[test]
fn a_backup_another_program_asks_for_leaves_the_schedule_as_it_was() {
    use mailcraft_model::job::BackupAsk;
    let (mut s, _, folder) = with_data_file("asked-schedule");
    s.run("backup.schedule", &json!({"every": "week", "folder": folder})).unwrap();
    let elsewhere = format!("{folder} elsewhere");
    let ask = BackupAsk::Into { folder: elsewhere.clone(), keep: None };
    let start = NOW + BACKUP_START_AFTER_S;
    at(&mut s, start);
    s.back_up_asked(&ask).unwrap();
    let (to, name, _, scheduled) = asked(&mut s).expect("a dated backup");
    assert_eq!((to.as_str(), scheduled), (elsewhere.as_str(), false));
    made(&mut s, &elsewhere, &name);
    let status = s.run("backup.status", &json!({})).unwrap();
    assert_eq!(status["schedule"]["lastOk"], Value::Null, "{status}");
    assert_eq!(status["schedule"]["lastTry"], Value::Null, "{status}");
    assert_eq!(status["due"], true, "the schedule's own is still due: {status}");

    s.back_up_asked(&ask).unwrap();
    assert!(asked(&mut s).is_some());
    failed(&mut s, BackupFailure::FolderMissing { folder: elsewhere.clone() });
    s.back_up_asked(&ask).unwrap();
    assert!(asked(&mut s).is_some());
    s.run("backup.stop", &json!({})).unwrap();
    s.apply(Event::BackedUp { report: Box::new(BackupReport { cancelled: true, ..BackupReport::default() }) });
    let status = s.run("backup.status", &json!({})).unwrap();
    assert_eq!(status["schedule"]["lastFailure"], Value::Null, "{status}");
    at(&mut s, start + 60);
    idle(&mut s, IDLE_AFTER_S);
    let (to, _, _, scheduled) = asked(&mut s).expect("the schedule's backup, not held off");
    assert_eq!((to.as_str(), scheduled), (folder.as_str(), true));
}

/// Backups locked with a password: `backup.lock` keeps it in the keychain (never in the
/// schedule) and the schedule's backups are made with it from then on; turned off, it's
/// forgotten. A password the keychain couldn't keep leaves backups unlocked, and says why.
#[test]
fn backups_locked_with_a_password_are_made_with_the_kept_one() {
    let (mut s, _, folder) = with_data_file("locked");
    s.run("backup.schedule", &json!({"every": "day", "folder": folder})).unwrap();
    assert!(s.run("backup.lock", &json!({"password": ""})).is_err(), "an empty one");
    let saved = |s: &mut Session| {
        s.take_jobs().into_iter().find_map(|j| if let Job::SaveBackupPassword { key, password } = j { Some((key, password)) } else { None })
    };
    assert_eq!(saved(&mut s), None);

    let status = s.run("backup.lock", &json!({"password": "studio pass"})).unwrap();
    assert_eq!(status["schedule"]["locked"], true, "{status}");
    assert_eq!(saved(&mut s), Some((BackupKey::Backups, Some(Secret("studio pass".into())))));
    let kept = std::fs::read_to_string(s.store.as_ref().unwrap().root().join(mailcraft_store::location::backups::SCHEDULE)).unwrap();
    assert!(!kept.contains("studio pass"), "never in the schedule: {kept}");
    s.apply(Event::BackupPasswordSaved { key: BackupKey::Backups, error: None });
    at(&mut s, NOW + BACKUP_START_AFTER_S);
    idle(&mut s, IDLE_AFTER_S);
    let lock = s.take_jobs().into_iter().find_map(|j| if let Job::BackUp { lock, .. } = j { Some(lock) } else { None });
    assert_eq!(lock, Some(BackupLock::Kept));
    s.run("backup.stop", &json!({})).unwrap();
    failed(&mut s, BackupFailure::NoPassword);

    // Off: forgotten.
    let status = s.run("backup.lock", &json!({})).unwrap();
    assert_eq!(status["schedule"]["locked"], false, "{status}");
    assert_eq!(saved(&mut s), Some((BackupKey::Backups, None)));

    // On again, but the keychain couldn't keep it: unlocked, and said.
    s.run("backup.lock", &json!({"password": "studio pass"})).unwrap();
    s.take_jobs();
    s.apply(Event::BackupPasswordSaved { key: BackupKey::Backups, error: Some("the keychain is locked".into()) });
    let status = s.backup_status();
    assert_eq!(status["schedule"]["locked"], false, "{status}");
    assert_eq!(status["passwordError"], "the keychain is locked", "{status}");
}

/// A locked backup asked to be restored from the window: refused without its password or with
/// another, kept for the start in the keychain with it, and forgotten there when it's called
/// off or the keychain couldn't keep it (then nothing waits, as the start couldn't open it).
#[test]
fn a_locked_backup_restored_from_the_window_keeps_its_password_until_the_start() {
    let (mut s, _, folder) = with_data_file("restore-locked");
    let store = s.store.clone().unwrap();
    let (root, files) = (store.root().to_path_buf(), store.data_files_dir().unwrap());
    let backup = std::path::Path::new(&folder).join("Locked");
    let password = mailcraft_store::location::backups::Password::new("studio pass");
    mailcraft_store::location::backups::back_up(&root, &files, &backup, &[], Some(&password)).unwrap();
    let from = backup.display().to_string();
    let none = s.run("backup.restore", &json!({"folder": from}));
    assert!(matches!(&none, Err(CmdError::Failed(e)) if e.contains("locked with a password")), "{none:?}");
    let wrong = s.run("backup.restore", &json!({"folder": from, "password": "studio"}));
    assert!(matches!(&wrong, Err(CmdError::Failed(e)) if e.contains("isn't the backup's password")), "{wrong:?}");
    assert!(s.backup_status()["restore"].is_null() && s.take_jobs().is_empty());

    let status = s.run("backup.restore", &json!({"folder": from, "password": "studio pass"})).unwrap();
    assert_eq!(status["restore"]["from"], from.as_str());
    let jobs = s.take_jobs();
    assert!(matches!(&jobs[..], [Job::SaveBackupPassword { key: BackupKey::Restore, password: Some(p) }] if p.0 == "studio pass"), "{jobs:?}");
    s.run("backup.cancelRestore", &json!({})).unwrap();
    let jobs = s.take_jobs();
    assert!(matches!(&jobs[..], [Job::SaveBackupPassword { key: BackupKey::Restore, password: None }]), "{jobs:?}");

    s.run("backup.restore", &json!({"folder": from, "password": "studio pass"})).unwrap();
    s.take_jobs();
    s.apply(Event::BackupPasswordSaved { key: BackupKey::Restore, error: Some("the keychain is locked".into()) });
    assert!(s.backup_status()["restore"].is_null(), "not waiting for a start that couldn't open it");
    assert!(s.take_jobs().iter().all(|j| matches!(j, Job::SaveBackupPassword { password: None, .. })));
}
