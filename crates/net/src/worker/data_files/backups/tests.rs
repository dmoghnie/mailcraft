//! Dated backups as the pool makes them: on their own thread while an account syncs into its
//! data file, restored and opened after; refused for want of room or a folder that isn't there,
//! with nothing written and no older backup removed; stopped, and stopped as MailCraft closes;
//! and answered even when the thread breaks.

use std::path::Path;
use std::sync::mpsc::channel;

use mailcraft_model::job::{BackupFailure as Failure, BackupKey, BackupLock, BackupPhase, BackupReport};
use mailcraft_store::location::backups::{Password, backup_locked, bring_back};

use super::*;
use crate::data_files::scratch::scratch;
use crate::fake::{Hold, Holding, LetGo};
use crate::waiting::{eventually, until};
use crate::worker::tests::imap_account;

/// A drive with room to spare.
#[derive(Debug)]
struct Roomy;

impl Space for Roomy {
    fn free(&self, _dir: &Path) -> Option<u64> {
        Some(1 << 40)
    }
}

/// A drive with this many bytes free.
#[derive(Debug)]
struct Free(u64);

impl Space for Free {
    fn free(&self, _dir: &Path) -> Option<u64> {
        Some(self.0)
    }
}

/// A drive asked for room as copying begins, which says so and answers (with room) only once
/// the test lets it: a set point in the backup, with no clock to race.
#[derive(Debug)]
struct Gate {
    asked: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
}

impl Gate {
    /// The gate, how the test hears it was asked, and how it lets it go.
    fn new() -> (Arc<Gate>, Receiver<()>, Sender<()>) {
        let (asked, heard) = channel();
        let (go, wait) = channel();
        (Arc::new(Gate { asked: Mutex::new(asked), go: Mutex::new(wait) }), heard, go)
    }
}

impl Space for Gate {
    fn free(&self, _dir: &Path) -> Option<u64> {
        let _ = lock(&self.asked).send(());
        let _ = lock(&self.go).recv();
        Some(1 << 40)
    }
}

/// A drive asked for room as copying begins that lets the fake server's held command go on: the
/// account's sync writes in its data file while the backup copies it.
struct LetsSyncGoOn(Mutex<Option<Holding>>);

impl std::fmt::Debug for LetsSyncGoOn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LetsSyncGoOn")
    }
}

impl Space for LetsSyncGoOn {
    fn free(&self, _dir: &Path) -> Option<u64> {
        if let Some(holding) = lock(&self.0).take() {
            holding.go(LetGo::Answer);
        }
        Some(1 << 40)
    }
}

/// Asking it for room breaks the backup's thread.
#[derive(Debug)]
struct Breaks;

impl Space for Breaks {
    fn free(&self, _dir: &Path) -> Option<u64> {
        panic!("a drive that breaks the backup's thread");
    }
}

fn key(account: &str, uid: u32) -> MessageKey {
    MessageKey { account: account.into(), folder: "INBOX".into(), validity: 1, uid }
}

/// A test's folder, with a data folder whose account `b1` keeps a few messages in its data
/// file, the folder backups go in, and a pool over it on a drive with room.
fn setup(name: &str) -> (std::path::PathBuf, Store, Pool) {
    let dir = scratch(&format!("backup-{name}"));
    let store = Store::open_packed(dir.join("app"), dir.join("Files")).unwrap();
    store.save_accounts(&[AccountConfig { id: "b1".into(), email: "zoe@studio.example".into(), ..Default::default() }]).unwrap();
    for uid in 1..=5 {
        store.write_body(&key("b1", uid), format!("Subject: {uid}\r\n\r\nHello {uid}.\r\n").as_bytes()).unwrap();
    }
    std::fs::create_dir(dir.join("Backups")).unwrap();
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.backups.space = Arc::new(Roomy);
    (dir, store, pool)
}

/// A backup named for 03:00 on `day` of December 2026 into `folder`, keeping `keep` of set `s1`.
fn back_up(folder: &Path, day: u32, keep: u32) -> Job {
    Job::BackUp {
        folder: folder.display().to_string(),
        name: format!("MailCraft backup 2026-12-{day:02} 0300"),
        keep,
        set: "s1".into(),
        scheduled: true,
        new_folder: false,
        lock: BackupLock::Open,
    }
}

/// Every event until the backup is said to have ended, that one last, and what it came to.
fn until_backed_up(p: &Pool) -> (Vec<Event>, BackupReport) {
    let seen = until(p, "the backup to end", |e| matches!(e, Event::BackedUp { .. }));
    let Some(Event::BackedUp { report }) = seen.last() else { panic!("{seen:?}") };
    let report = (**report).clone();
    (seen, report)
}

/// The names of what's in `folder`.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// An account whose sync is let go on as the backup begins copying: the backup is made on its
/// own thread beside the sync, said as it goes, and brought back into new folders it opens, with
/// every message that was in the data file before the backup began, and of what the sync wrote
/// meanwhile only the account's own messages with their own sources. Whether the sync writes
/// while the data file itself is copied is left to the threads; that the copy is then of one
/// moment is the store's to prove, where the copy can be held at a set point
/// (`packed/tests/snapshot.rs`), as is that an open data file goes to the store to be copied
/// (`location/backups/tests/dated.rs`).
#[test]
fn a_data_file_backed_up_while_it_syncs_restores_and_opens() {
    let st = crate::fake::State::new();
    for n in 1..=30 {
        st.lock().unwrap().add("INBOX", &format!("in {n}"), &[]);
        st.lock().unwrap().add("Archive", &format!("archived {n}"), &[]);
    }
    // The sync held as it reaches the Archive, once the Inbox is in the data file.
    let (hold, holding) = Hold::on("Archive");
    st.lock().unwrap().hold_on = Some(hold);
    let port = crate::fake::serve_tcp(&st);
    let dir = scratch("backup-syncing");
    let store = Store::open_packed(dir.join("app"), dir.join("Files")).unwrap();
    let acc = imap_account("i1", port);
    store.save_accounts(std::slice::from_ref(&acc)).unwrap();
    crate::fakes::fake_dav::looked_for_today(&store, "i1");
    std::fs::create_dir(dir.join("Backups")).unwrap();
    let mut p = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    p.submit(Job::Start { account: acc.clone(), password: Some(Secret("pw".into())) });
    holding.came();
    eventually("the Inbox in the data file", || store.load_folder("i1", "INBOX").is_ok_and(|f| f.messages.len() == 30));
    let inbox = store.load_folder("i1", "INBOX").unwrap().messages;
    assert!(store.load_folder("i1", "Archive").map(|f| f.messages).unwrap_or_default().is_empty(), "the Archive comes during the backup");
    // Let go as the copying begins: the Archive is written while the backup is being made.
    p.backups.space = Arc::new(LetsSyncGoOn(Mutex::new(Some(holding))));
    p.leave_out_of_backups(&["agents-connection.json"]);
    std::fs::write(dir.join("app").join("agents-connection.json"), b"{}").unwrap();

    p.submit(back_up(&dir.join("Backups"), 9, 7));
    let (seen, report) = until_backed_up(&p);
    assert_eq!(report.error, None, "{report:?}");
    assert!(!report.cancelled && report.files > 0 && report.bytes > 0, "{report:?}");
    let made = report.path.clone().unwrap();
    assert_eq!(made, dir.join("Backups").join("MailCraft backup 2026-12-09 0300").display().to_string());
    let phases: Vec<BackupPhase> = seen.iter().filter_map(|e| if let Event::BackingUp { phase, .. } = e { Some(*phase) } else { None }).collect();
    assert_eq!(phases.first(), Some(&BackupPhase::Measuring), "{phases:?}");
    for phase in [BackupPhase::Copying, BackupPhase::Finishing, BackupPhase::Pruning] {
        assert!(phases.contains(&phase), "{phase:?} said: {phases:?}");
    }
    // The sync goes on to its end, which may have come before the backup's (on a busy machine).
    let online = |e: &Event| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if account == "i1");
    if !seen.iter().any(online) {
        until(&p, "the account online", online);
    }
    assert!(!Path::new(&made).join("settings").join("agents-connection.json").exists(), "the app's own file left out");

    let (root, files) = (dir.join("restored-app"), dir.join("restored-Files"));
    assert!(bring_back(Path::new(&made), &root, &files, None).unwrap().files > 0);
    let restored = Store::open_packed(&root, &files).unwrap();
    assert!(restored.data_file("i1").is_some_and(|f| f.starts_with(&files)), "its data file is there");
    let restored_inbox = restored.load_folder("i1", "INBOX").unwrap().messages;
    assert_eq!(restored_inbox.iter().map(|m| &m.key).collect::<Vec<_>>(), inbox.iter().map(|m| &m.key).collect::<Vec<_>>());
    // The Archive as it was when its data file was copied: none of it, some, or all, but only
    // messages the account has.
    let archive = restored.load_folder("i1", "Archive").map(|f| f.messages).unwrap_or_default();
    let synced = store.load_folder("i1", "Archive").unwrap().messages;
    assert_eq!(synced.len(), 30, "the sync wrote the whole Archive");
    for m in &archive {
        assert!(synced.iter().any(|s| s.key == m.key), "{:?} is the account's", m.key);
    }
    for m in restored_inbox.iter().chain(&archive) {
        if restored.has_body(&m.key) {
            assert_eq!(restored.read_body(&m.key).unwrap(), store.read_body(&m.key).unwrap(), "{:?}", m.key);
        }
    }
    p.shutdown();
}

/// Too little room on the drive: refused before anything is copied, saying what it needs and
/// what's free, with nothing of it left and the older backup kept, though only one is kept.
#[test]
fn a_drive_without_room_keeps_every_older_backup() {
    let (dir, _store, mut p) = setup("no-room");
    let backups = dir.join("Backups");
    p.submit(back_up(&backups, 8, 1));
    let (_, first) = until_backed_up(&p);
    assert_eq!(first.error, None, "{first:?}");

    p.backups.space = Arc::new(Free(4096));
    p.submit(back_up(&backups, 9, 1));
    let (seen, report) = until_backed_up(&p);
    let Some(Failure::NoRoom { needs, free }) = report.error else { panic!("{report:?}") };
    assert_eq!(free, 4096);
    assert!(needs > first.bytes + LOW_SPACE - 1, "the backup and room to spare: {needs}");
    assert!(report.path.is_none() && !report.cancelled, "{report:?}");
    assert!(!seen.iter().any(|e| matches!(e, Event::BackingUp { phase: BackupPhase::Copying, .. })), "nothing copied: {seen:?}");
    assert_eq!(names(&backups), ["MailCraft backup 2026-12-08 0300"]);
}

/// A folder that isn't there (a drive not plugged in) is said to be missing, and never made.
#[test]
fn a_missing_folder_is_said_and_never_made() {
    let (dir, _store, mut p) = setup("missing");
    let unplugged = dir.join("Unplugged");
    p.submit(back_up(&unplugged, 9, 7));
    let (_, report) = until_backed_up(&p);
    assert_eq!(report.error, Some(Failure::FolderMissing { folder: unplugged.display().to_string() }));
    assert!(!unplugged.exists());
}

/// Stopped while it's made: said to be stopped, with nothing of it left. A second one asked for
/// meanwhile isn't begun beside it: the one being made is the one that answers.
#[test]
fn a_backup_stopped_leaves_nothing() {
    let (dir, _store, mut p) = setup("stopped");
    let backups = dir.join("Backups");
    let (gate, asked, go) = Gate::new();
    p.backups.space = gate;
    p.submit(back_up(&backups, 9, 7));
    asked.recv().unwrap();
    assert_eq!(names(&backups).len(), 1, "being made: {:?}", names(&backups));
    p.submit(back_up(&backups, 10, 7));
    p.submit(Job::StopBackup);
    go.send(()).unwrap();
    let (_, report) = until_backed_up(&p);
    assert!(report.cancelled && report.error.is_none() && report.path.is_none(), "{report:?}");
    assert_eq!(names(&backups), Vec::<String>::new());
    let thread = &p.backups.running.as_ref().unwrap().thread;
    eventually("the backup's thread to end", || thread.is_finished());
    assert!(!p.poll().iter().any(|e| matches!(e, Event::BackedUp { .. })), "one backup, one answer");
}

/// MailCraft closing stops the backup being made and waits for it to take away what it made.
#[test]
fn closing_stops_the_backup_and_waits_for_it() {
    let (dir, _store, mut p) = setup("closing");
    let backups = dir.join("Backups");
    let (gate, asked, go) = Gate::new();
    p.backups.space = gate;
    p.submit(back_up(&backups, 9, 7));
    asked.recv().unwrap();
    // Let go only once closing has asked it to stop: the stop is heard as it goes on.
    let stop = p.backups.running.as_ref().unwrap().stop.clone();
    std::thread::spawn(move || {
        eventually("closing to stop the backup", || stop.load(Ordering::Relaxed));
        let _ = go.send(());
    });
    p.shutdown();
    assert!(p.backups.running.as_ref().unwrap().thread.is_finished(), "waited for");
    assert_eq!(names(&backups), Vec::<String>::new());
    let ended = p.poll().into_iter().find_map(|e| if let Event::BackedUp { report } = e { Some(report) } else { None });
    assert!(ended.is_some_and(|r| r.cancelled), "said as it stopped");
}

/// A thread that breaks still answers, so the engine never waits on a backup that died; what it
/// left is taken away by the next backup of its set, which is made.
#[test]
fn a_broken_backup_still_answers() {
    let (dir, _store, mut p) = setup("breaks");
    let backups = dir.join("Backups");
    p.backups.space = Arc::new(Breaks);
    p.submit(back_up(&backups, 8, 7));
    let (_, report) = until_backed_up(&p);
    assert!(matches!(report.error, Some(Failure::Other { .. })) && report.path.is_none(), "{report:?}");

    p.backups.space = Arc::new(Roomy);
    p.submit(back_up(&backups, 9, 7));
    let (_, report) = until_backed_up(&p);
    assert_eq!(report.error, None, "{report:?}");
    assert_eq!(names(&backups), ["MailCraft backup 2026-12-09 0300"]);
}

/// A backup asked for once the last one has answered is made, though the last one's thread is
/// still ending: a retry right after a failure is never let be without an answer.
#[test]
fn a_backup_asked_for_as_the_last_ones_thread_ends_is_made() {
    let (dir, _store, mut p) = setup("as-it-ends");
    let backups = dir.join("Backups");
    // The first backup's thread held once it has answered, until the test lets it end.
    let (let_end, held) = channel::<()>();
    let held = Mutex::new(held);
    p.backups.answered = Some(Arc::new(move || {
        let _ = lock(&held).recv();
    }));
    p.submit(back_up(&backups, 8, 7));
    let (_, first) = until_backed_up(&p);
    assert_eq!(first.error, None, "{first:?}");
    assert!(!p.backups.running.as_ref().unwrap().thread.is_finished(), "the first one's thread is still ending");

    p.submit(back_up(&backups, 9, 7));
    let (_, report) = until_backed_up(&p);
    drop(let_end);
    assert_eq!(report.error, None, "{report:?}");
    assert_eq!(names(&backups), ["MailCraft backup 2026-12-08 0300", "MailCraft backup 2026-12-09 0300"]);
}

/// A store whose data files aren't kept in files makes no backup, and says so.
#[test]
fn a_store_in_memory_makes_none() {
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    p.submit(back_up(&std::env::temp_dir(), 9, 7));
    let (_, report) = until_backed_up(&p);
    assert_eq!(report.error, Some(Failure::Unsupported));
}

/// The store's failures, as the window is told them: a refusal to write is the system's, a full
/// drive is short of room, any other failure is the disk's.
#[test]
fn the_stores_failures_are_worded_for_the_window() {
    let io = |kind: std::io::ErrorKind| BackupFailure::Io { path: "/Volumes/B/x".into(), error: kind.into() };
    let room = || (10, 2);
    assert_eq!(failure(io(std::io::ErrorKind::PermissionDenied), room), Failure::NotPermitted { path: "/Volumes/B/x".into() });
    assert_eq!(failure(io(std::io::ErrorKind::StorageFull), room), Failure::NoRoom { needs: 10, free: 2 });
    assert!(matches!(failure(io(std::io::ErrorKind::Other), room), Failure::Disk { .. }));
    assert_eq!(failure(BackupFailure::InsideDataFolder, room), Failure::InsideDataFolder);
    assert_eq!(failure(BackupFailure::Busy("a.mailcraft".into()), room), Failure::Busy { file: "a.mailcraft".into() });
    assert_eq!(failure(BackupFailure::TooMuchWritten("a.mailcraft".into()), room), Failure::TooMuchWritten { file: "a.mailcraft".into() });
    assert!(matches!(failure(BackupFailure::BadSet, room), Failure::Other { .. }));
}

/// `mailcraft-cli backup FOLDER` asked of the window: the backup fills that new folder, its
/// data files copied by the store as each was at one moment, nothing pruned; stopped, it leaves
/// nothing there, not even the folder it made.
#[test]
fn a_backup_into_a_new_folder_fills_it_and_a_stopped_one_leaves_nothing() {
    let (dir, _store, mut p) = setup("new-folder");
    let to = dir.join("Backups").join("Friday");
    let new_folder = |to: &Path| Job::BackUp {
        folder: to.display().to_string(),
        name: String::new(),
        keep: 1,
        set: "s1".into(),
        scheduled: false,
        new_folder: true,
        lock: BackupLock::Open,
    };
    p.submit(new_folder(&to));
    let (_, report) = until_backed_up(&p);
    assert_eq!(report.error, None, "{report:?}");
    assert_eq!(report.path.as_deref(), Some(to.display().to_string().as_str()));
    assert!(report.files > 0 && report.pruned.is_empty() && report.left.is_empty(), "{report:?}");
    assert!(to.join("backup.json").is_file() && to.join("files").join("zoe@studio.example.mailcraft").is_file());

    // A folder with something in it already is refused, and kept as it was.
    p.submit(new_folder(&to));
    let (_, report) = until_backed_up(&p);
    assert!(matches!(report.error, Some(Failure::Other { .. })), "{report:?}");
    assert!(to.join("backup.json").is_file());

    let stopped = dir.join("Backups").join("Saturday");
    let (gate, asked, go) = Gate::new();
    p.backups.space = gate;
    p.submit(new_folder(&stopped));
    asked.recv().unwrap();
    p.submit(Job::StopBackup);
    go.send(()).unwrap();
    let (_, report) = until_backed_up(&p);
    assert!(report.cancelled && report.error.is_none() && report.path.is_none(), "{report:?}");
    assert!(!stopped.exists(), "nothing of it left");
}

/// A scheduled backup locked with the password the keychain keeps for backups: made locked, and
/// restored with it alone. With none kept there it isn't made, and says why. The password is
/// kept, and forgotten, through the keychain alone.
#[test]
fn a_backup_locked_with_the_kept_password_restores_with_it_alone() {
    let (dir, store, _) = setup("locked");
    let creds = Arc::new(MemoryCredentials::default());
    let mut p = Pool::new(store.clone(), creds.clone());
    p.backups.space = Arc::new(Roomy);
    let locked = |day: u32| Job::BackUp {
        folder: dir.join("Backups").display().to_string(),
        name: format!("MailCraft backup 2026-12-{day:02} 0300"),
        keep: 7,
        set: "s1".into(),
        scheduled: true,
        new_folder: false,
        lock: BackupLock::Kept,
    };
    // None kept: not made, and nothing written.
    p.submit(locked(8));
    let (_, report) = until_backed_up(&p);
    assert_eq!(report.error, Some(Failure::NoPassword), "{report:?}");
    assert!(names(&dir.join("Backups")).is_empty());

    p.submit(Job::SaveBackupPassword { key: BackupKey::Backups, password: Some(Secret("studio pass".into())) });
    until(&p, "the password kept", |e| matches!(e, Event::BackupPasswordSaved { key: BackupKey::Backups, error: None }));
    assert_eq!(creds.get_key(BackupKey::Backups.name()).as_deref(), Some("studio pass"));
    p.submit(locked(9));
    let (_, report) = until_backed_up(&p);
    assert_eq!(report.error, None, "{report:?}");
    let made = std::path::PathBuf::from(report.path.unwrap());
    assert!(backup_locked(&made));
    assert!(!made.join("files").exists() && !made.join("settings").exists(), "no name of a file in it");
    let (root, files) = (dir.join("restored-app"), dir.join("restored-Files"));
    assert!(bring_back(&made, &root, &files, None).is_err(), "not without it");
    assert!(bring_back(&made, &root, &files, Some(&Password::new("studio pass"))).unwrap().files > 0);
    let restored = Store::open_packed(&root, &files).unwrap();
    assert!(restored.read_body(&key("b1", 3)).is_some_and(|b| b.ends_with(b"Hello 3.\r\n")));

    p.submit(Job::SaveBackupPassword { key: BackupKey::Backups, password: None });
    until(&p, "the password forgotten", |e| matches!(e, Event::BackupPasswordSaved { key: BackupKey::Backups, error: None }));
    assert_eq!(creds.get_key(BackupKey::Backups.name()), None);
}
