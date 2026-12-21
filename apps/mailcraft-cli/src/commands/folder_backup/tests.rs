use super::*;
use mailcraft_engine::model::MessageKey;
use mailcraft_engine::store::location::backups::{Backed, BackupName, BackupNote, MANIFEST, MARKED, bring_back, write_schedule};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const NOW: i64 = 1_765_180_800;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn listed(to: &Path) -> Vec<String> {
    let manifest: Value = serde_json::from_slice(&std::fs::read(to.join(MANIFEST)).unwrap()).unwrap();
    manifest["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_string()).collect()
}

/// MailCraft runs on the folder (its data files open, a settings file rewritten over and over,
/// the agents' store open) while it's backed up; the backup restores into another computer's
/// empty folders, and that opens with the same accounts and mail.
#[test]
fn a_running_folder_is_backed_up_whole_and_restores_into_a_new_one() {
    let top = scratch("folder-backup");
    let (root, files) = (top.join("data"), top.join("files"));
    let store = Store::open_packed(&root, &files).unwrap();
    mailcraft_engine::sample::seed_if_empty(&store, NOW).unwrap();
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: 1, uid: 9_001 };
    store.write_body(&key, b"Subject: kept\r\n\r\nthe body").unwrap();
    let accounts = Session::open(Some(store.clone()), Clock::new(NOW, 0)).accounts.len();
    assert!(accounts > 0);
    // What the agents' store and the window keep beside them.
    std::fs::create_dir_all(root.join("agent-store")).unwrap();
    std::fs::write(root.join("agent-store").join("PG_VERSION"), "17\n").unwrap();
    std::fs::write(root.join("agent-store-backup.json"), b"{\"format\":\"fixture\"}").unwrap();
    std::fs::write(root.join("agent-store-open"), b"/elsewhere/agent-store").unwrap();
    std::fs::create_dir_all(root.join("agent-store-set-aside-1")).unwrap();
    std::fs::write(root.join("agent-store-set-aside-1").join("PG_VERSION"), "17\n").unwrap();
    // A new store made for a damaged one, and the record of that: they name these folders only.
    std::fs::create_dir_all(root.join("agent-store-afresh-1")).unwrap();
    std::fs::write(root.join("agent-store-afresh-1").join("PG_VERSION"), "17\n").unwrap();
    std::fs::write(root.join("agent-store-afresh.json"), b"{\"owed\":[1]}").unwrap();
    std::fs::write(root.join("location.json"), b"{\"path\":\"/elsewhere\"}").unwrap();
    std::fs::write(root.join("computer.json"), b"{\"computer\":\"fixture\"}").unwrap();
    std::fs::write(root.join(craft_control::agents::CONNECTION_FILE), b"{}").unwrap();
    // A settings file MailCraft keeps rewriting, whole each time, while the folder is copied.
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let writes = std::sync::Arc::new(AtomicUsize::new(0));
    let writer = {
        let (root, stop, writes) = (root.clone(), stop.clone(), writes.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let n = writes.fetch_add(1, Ordering::AcqRel);
                let text = format!("{{\"written\":{n},\"pad\":\"{}\"}}", "x".repeat(n % 4096));
                std::fs::write(root.join("ui-fixture.json.new"), &text).unwrap();
                std::fs::rename(root.join("ui-fixture.json.new"), root.join("ui-fixture.json")).unwrap();
            }
        })
    };
    while writes.load(Ordering::Acquire) < 10 {
        std::thread::yield_now();
    }
    let to = top.join("backup");
    let Backed { entries, notes, .. } = back_up(&root, &files, &to, &LEAVE_OUT, None).unwrap();
    stop.store(true, Ordering::Release);
    writer.join().unwrap();
    // Where MailCraft can't yet tell whether the agents' store is being written (Windows), the
    // backup leaves it out and says so; elsewhere it says nothing.
    if MARKED {
        assert!(notes.is_empty(), "{notes:?}");
    } else {
        assert_eq!(notes, [BackupNote::UnmarkedStore]);
        assert!(notes[0].to_string().contains("agents' store isn't in it"), "{notes:?}");
    }
    let paths = listed(&to);
    assert_eq!(paths.len(), entries.len());
    for kept in ["settings/accounts.json", "settings/agent-store-backup.json", "settings/ui-fixture.json"] {
        assert!(paths.iter().any(|p| p == kept), "{kept} isn't in it: {paths:?}");
    }
    assert!(paths.iter().any(|p| p.starts_with("files/") && p.ends_with(".mailcraft")), "no data file: {paths:?}");
    for left in [
        "agent-store/",
        "agent-store-open",
        "agent-store-set-aside-",
        "agent-store-afresh",
        "location.json",
        "computer.json",
        craft_control::agents::CONNECTION_FILE,
    ] {
        assert!(!paths.iter().any(|p| p.trim_start_matches("settings/").starts_with(left)), "{left} is in it: {paths:?}");
    }
    drop(store);

    // Another computer: nothing there yet.
    let (root2, files2) = (top.join("data2"), top.join("files2"));
    assert_eq!(bring_back(&to, &root2, &files2, None).unwrap().files, paths.len());
    let rewritten: Value = serde_json::from_slice(&std::fs::read(root2.join("ui-fixture.json")).unwrap()).unwrap();
    assert!(rewritten["written"].is_u64(), "the settings file is one whole version of it");
    assert!(!root2.join("agent-store").exists() && root2.join("agent-store-backup.json").is_file(), "the store comes back as its backup");
    let restored = Store::open_packed(&root2, &files2).unwrap();
    let s = Session::open(Some(restored.clone()), Clock::new(NOW, 0));
    assert_eq!(s.accounts.len(), accounts);
    assert!(!restored.load_folders("sample").unwrap().is_empty());
    assert_eq!(restored.read_body(&key).unwrap(), b"Subject: kept\r\n\r\nthe body");
    drop(s);
    drop(restored);
    // Never over what's there.
    let e = bring_back(&to, &root2, &files2, None).unwrap_err().to_string();
    assert!(e.contains("already has files in it"), "{e}");
    // Nor a backup into itself, nor into one that has files.
    assert!(back_up(&root2, &files2, &root2.join("inside"), &LEAVE_OUT, None).is_err());
    assert!(back_up(&root2, &files2, &to, &LEAVE_OUT, None).unwrap_err().to_string().contains("already has files in it"));
    let _ = std::fs::remove_dir_all(&top);
}

/// The window's files for agents (its connection and its key) never go into a backup: the CLI
/// tells the core their names, which are craft_control's.
#[test]
fn the_windows_files_for_agents_are_left_out_by_craft_controls_names() {
    assert_eq!(LEAVE_OUT, [craft_control::agents::CONNECTION_FILE, craft_control::agents::TOKEN_FILE]);
    let top = scratch("folder-backup-agents");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    for name in LEAVE_OUT {
        std::fs::write(root.join(name), b"{}").unwrap();
    }
    let to = top.join("backup");
    let backed = back_up(&root, &files, &to, &LEAVE_OUT, None).unwrap();
    assert_eq!(listed(&to), ["settings/accounts.json"]);
    assert_eq!((backed.entries.len(), backed.bytes), (1, 2));
    let _ = std::fs::remove_dir_all(&top);
}

fn args(words: &[&str]) -> Args {
    Args { rest: words.iter().map(|w| (*w).to_string()).collect() }
}

/// This computer's id, and another's, as `location::computer` keeps them.
const HERE: &str = "0123456789abcdef0123456789abcdef";
const THERE: &str = "fedcba9876543210fedcba9876543210";

/// `backup` on the computer `here`.
fn backup_at(here: &'static str, root: &Path, files: &Path, args: &Args) -> Result<(), String> {
    backup_on(root, files, args, None, &|| Some(here.to_string()), &mut |_| Asked::NotRunning)
}

/// `backup --into PARENT --keep 1`, twice: the second backup takes the first's place, as a dated
/// folder of this data folder's set, and restores into another computer's empty folders. What
/// no backup of the set made in PARENT stays.
#[test]
fn dated_backups_into_a_folder_keep_the_newest_and_restore() {
    let top = scratch("folder-backup-into");
    let (root, files, parent) = (top.join("data"), top.join("files"), top.join("backups"));
    let store = Store::open_packed(&root, &files).unwrap();
    mailcraft_engine::sample::seed_if_empty(&store, NOW).unwrap();
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: 1, uid: 9_001 };
    store.write_body(&key, b"Subject: kept\r\n\r\nthe body").unwrap();
    std::fs::create_dir_all(&parent).unwrap();
    // A file of the person's own, and a backup by hand under a dated name: never removed.
    std::fs::write(parent.join("notes.txt"), b"mine").unwrap();
    let by_hand = parent.join("MailCraft backup 2020-01-01 0000");
    std::fs::create_dir_all(&by_hand).unwrap();
    std::fs::write(by_hand.join("kept.txt"), b"mine").unwrap();
    let parent_arg = parent.to_str().unwrap();

    // The folder has to be there: it's never made.
    let missing = top.join("unplugged");
    let e = backup_at(HERE, &root, &files, &args(&["backup", "--into", missing.to_str().unwrap()])).unwrap_err();
    assert!(e.contains("isn't there"), "{e}");
    assert!(!missing.exists());
    for (words, said) in [
        (vec!["backup", "--into", parent_arg, "--keep", "0"], "--keep takes a number from 1 to 30"),
        (vec!["backup", "--into", parent_arg, "--keep", "31"], "--keep takes a number from 1 to 30"),
        (vec!["backup", "--into", parent_arg, "--keep", "two"], "--keep takes a number"),
        (vec!["backup", "elsewhere", "--into", parent_arg], "not both"),
        (vec!["backup", "elsewhere", "--keep", "1"], "--keep goes with --into"),
    ] {
        let e = backup_at(HERE, &root, &files, &args(&words)).unwrap_err();
        assert!(e.contains(said), "{words:?}: {e}");
    }
    assert!(!top.join("elsewhere").exists());

    let into = args(&["backup", "--into", parent_arg, "--keep", "1"]);
    backup_at(HERE, &root, &files, &into).unwrap();
    backup_at(HERE, &root, &files, &into).unwrap();
    let set = kept_set(&root, HERE).unwrap();
    let mut made: Vec<PathBuf> = std::fs::read_dir(&parent)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p != &by_hand && p.file_name().and_then(|n| n.to_str()).and_then(BackupName::parse).is_some())
        .collect();
    assert_eq!(made.len(), 1, "{made:?}");
    let kept = made.remove(0);
    let manifest: Value = serde_json::from_slice(&std::fs::read(kept.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest["set"].as_str(), Some(set.as_str()), "a backup of this data folder's set");
    assert_eq!(std::fs::read(parent.join("notes.txt")).unwrap(), b"mine");
    assert_eq!(std::fs::read(by_hand.join("kept.txt")).unwrap(), b"mine");
    let names: Vec<String> = std::fs::read_dir(&parent).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 3, "nothing else is left there: {names:?}");
    drop(store);

    // Another computer: nothing there yet.
    let (root2, files2) = (top.join("data2"), top.join("files2"));
    let from = kept.to_str().unwrap();
    restore(&root2, &files2, None, &args(&["restore", from])).unwrap();
    let restored = Store::open_packed(&root2, &files2).unwrap();
    assert!(!restored.load_folders("sample").unwrap().is_empty());
    assert_eq!(restored.read_body(&key).unwrap(), b"Subject: kept\r\n\r\nthe body");
    drop(restored);
    let _ = std::fs::remove_dir_all(&top);
}

/// The dated backups in `parent`, by the set each is of.
fn dated_sets(parent: &Path) -> Vec<(PathBuf, String)> {
    let mut found: Vec<(PathBuf, String)> = std::fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).and_then(BackupName::parse).is_some())
        .map(|p| {
            let manifest: Value = serde_json::from_slice(&std::fs::read(p.join(MANIFEST)).unwrap()).unwrap();
            let set = manifest["set"].as_str().unwrap().to_string();
            (p, set)
        })
        .collect();
    found.sort();
    found
}

fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_all(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// A data folder copied by hand to another computer, used there through the CLI alone (the
/// window never starts on it there), backed up into the same folder as the first computer's:
/// each computer keeps its own newest backup, and neither run removes the other's.
#[test]
fn a_copied_data_folder_never_prunes_the_other_computers_backups() {
    let top = scratch("folder-backup-two-computers");
    let (root, files, parent) = (top.join("data"), top.join("files"), top.join("backups"));
    let store = Store::open_packed(&root, &files).unwrap();
    mailcraft_engine::sample::seed_if_empty(&store, NOW).unwrap();
    drop(store);
    // The window started on it here.
    mailcraft_engine::store::location::computer::arrived(&root, HERE);
    std::fs::create_dir_all(&parent).unwrap();
    let into = args(&["backup", "--into", parent.to_str().unwrap(), "--keep", "1"]);

    backup_at(HERE, &root, &files, &into).unwrap();
    let [(first, here_set)] = <[_; 1]>::try_from(dated_sets(&parent)).unwrap();
    let (root2, files2) = (top.join("data2"), top.join("files2"));
    copy_all(&root, &root2);
    copy_all(&files, &files2);

    backup_at(THERE, &root2, &files2, &into).unwrap();
    let after = dated_sets(&parent);
    assert!(after.contains(&(first.clone(), here_set.clone())), "the first computer's backup is still there: {after:?}");
    let [(_, there_set)] = <[_; 1]>::try_from(after.into_iter().filter(|(p, _)| p != &first).collect::<Vec<_>>()).unwrap();
    assert_ne!(there_set, here_set, "a set of the other computer's");

    for (computer, root, files, set) in [(HERE, &root, &files, &here_set), (THERE, &root2, &files2, &there_set), (HERE, &root, &files, &here_set)] {
        backup_at(computer, root, files, &into).unwrap();
        let sets: Vec<String> = dated_sets(&parent).into_iter().map(|(_, set)| set).collect();
        assert_eq!(sets.len(), 2, "the newest of each: {sets:?}");
        assert!(sets.contains(&here_set) && sets.contains(&there_set), "{sets:?}");
        assert_eq!(kept_set(root, computer).unwrap(), *set);
    }
    let _ = std::fs::remove_dir_all(&top);
}

/// The help gives `--keep`'s range as the store takes it.
#[test]
fn the_help_gives_the_range_kept() {
    assert!(include_str!("../../help.txt").contains(&format!("1 to {KEEP_MAX}")));
}

/// `backup` on this computer, MailCraft's window answering with `asked`; what it was asked.
fn backup_with_window(root: &Path, files: &Path, args: &Args, asked: impl Fn() -> Asked) -> (Result<(), String>, Vec<BackupAsk>) {
    let mut seen = Vec::new();
    let done = backup_on(root, files, args, None, &|| Some(HERE.to_string()), &mut |ask| {
        seen.push(ask.clone());
        asked()
    });
    (done, seen)
}

/// With MailCraft's window open on the data folder, the window makes the backup and nothing is
/// copied here; the arguments are checked before it's asked. Refused, or lost once begun,
/// nothing is copied here either (never two backups at once into one folder); only when
/// nothing was begun there (not taken in time, or no window) are the files copied here.
#[test]
fn the_open_window_makes_the_backup_and_the_files_are_copied_here_only_when_it_began_nothing() {
    let top = scratch("folder-backup-window");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    let to = top.join("backup");
    let new_folder = BackupAsk::NewFolder { folder: to.display().to_string() };
    let report = BackupReport { path: Some(to.display().to_string()), files: 4, bytes: 5 << 20, ..BackupReport::default() };

    let (done, seen) = backup_with_window(&root, &files, &args(&["backup", to.to_str().unwrap()]), || Asked::Ended(report.clone()));
    assert_eq!((done, seen), (Ok(()), vec![new_folder.clone()]));
    assert!(!to.exists(), "made by the window, not here");

    let parent = top.join("backups");
    let (done, seen) =
        backup_with_window(&root, &files, &args(&["backup", "--into", parent.to_str().unwrap(), "--keep", "2"]), || Asked::Ended(report.clone()));
    assert_eq!((done, seen), (Ok(()), vec![BackupAsk::Into { folder: parent.display().to_string(), keep: Some(2) }]));
    let (done, seen) =
        backup_with_window(&root, &files, &args(&["backup", "--into", parent.to_str().unwrap(), "--keep", "0"]), || panic!("not asked"));
    assert!(done.unwrap_err().contains("--keep takes a number from 1 to"));
    assert!(seen.is_empty());

    for (asked, says) in [
        (Asked::Refused("a backup is being made already".into()), "a backup is being made already"),
        (Asked::Lost("it closed before the backup ended".into()), "how the backup ended"),
        (Asked::Ended(BackupReport { cancelled: true, ..BackupReport::default() }), "stopped"),
        (Asked::Ended(BackupReport { error: Some(Failed::NoRoom { needs: 5 << 30, free: 1 << 30 }), ..BackupReport::default() }), "hasn't room"),
    ] {
        let (done, seen) = backup_with_window(&root, &files, &args(&["backup", to.to_str().unwrap()]), || asked.clone());
        assert!(done.as_ref().is_err_and(|e| e.contains(says)), "{asked:?}: {done:?}");
        assert_eq!(seen.len(), 1);
        assert!(!to.exists(), "{asked:?}: nothing copied here");
    }

    for nothing_begun in [Asked::NotRunning, Asked::NotTaken("its window didn't take the request in time".into())] {
        let _ = std::fs::remove_dir_all(&to);
        let (done, _) = backup_with_window(&root, &files, &args(&["backup", to.to_str().unwrap()]), || nothing_begun.clone());
        assert_eq!(done, Ok(()), "{nothing_begun:?}");
        assert_eq!(listed(&to), ["settings/accounts.json"], "{nothing_begun:?}: copied here");
    }
    let _ = std::fs::remove_dir_all(&top);
}

/// `backup --password-stdin`: locked, made here when no window takes it, or by the window
/// handed the password with the request (never one that comes back unlocked, which is said);
/// `restore` asks for its password, says a wrong one is wrong, and restores with it.
#[test]
fn a_backup_locked_with_a_password_restores_only_with_it() {
    let top = scratch("folder-backup-locked");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&files).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("accounts.json"), b"[\"zoe@studio.example\"]").unwrap();
    std::fs::write(files.join("zoe@studio.example.mailcraft"), b"the studio's mail").unwrap();
    let pw = Password::new("studio pass");
    assert_eq!(password_from(&mut &b"studio pass\r\n"[..]).unwrap(), pw);
    assert!(password_from(&mut &b"\n"[..]).is_err(), "an empty one");

    // Asked of a window, the request is locked; one that answers with an unlocked backup is
    // said not to have locked it.
    let to = top.join("backup");
    let plain_report = BackupReport { path: Some(to.display().to_string()), files: 2, ..BackupReport::default() };
    back_up(&root, &files, &to, &LEAVE_OUT, None).unwrap();
    let mut seen = Vec::new();
    let done = backup_on(&root, &files, &args(&["backup", "elsewhere", "--password-stdin"]), Some(&pw), &|| Some(HERE.into()), &mut |ask| {
        seen.push(ask.clone());
        Asked::Ended(plain_report.clone())
    });
    assert!(done.is_err_and(|e| e.contains("without locking it")));
    assert!(matches!(&seen[..], [BackupAsk::Locked { password, .. }] if password.0 == "studio pass"));
    std::fs::remove_dir_all(&to).unwrap();

    // No window: made here, locked.
    let done = backup_on(&root, &files, &args(&["backup", to.to_str().unwrap()]), Some(&pw), &|| Some(HERE.into()), &mut |_| Asked::NotRunning);
    assert_eq!(done, Ok(()));
    assert!(backup_locked(&to));
    assert!(!std::fs::read(to.join(MANIFEST)).unwrap().windows(6).any(|w| w == b"studio"));

    let (root2, files2) = (top.join("data2"), top.join("files2"));
    let wrong = restore_from(&to, &root2, &files2, None, &mut || password_from(&mut &b"studio pas\n"[..])).unwrap_err();
    assert!(wrong.contains("isn't the backup's password"), "{wrong}");
    assert!(restore_from(&to, &root2, &files2, None, &mut || password_from(&mut &b""[..])).is_err(), "none given");
    assert!(!root2.exists() && !files2.exists());
    restore_from(&to, &root2, &files2, None, &mut || password_from(&mut &b"studio pass\n"[..])).unwrap();
    assert_eq!(std::fs::read(files2.join("zoe@studio.example.mailcraft")).unwrap(), b"the studio's mail");
    let _ = std::fs::remove_dir_all(&top);
}

/// While backups are locked (`backup.lock` in the window), a backup asked for without a password
/// is the window's to lock with the one it keeps; with no window, none is made here unlocked,
/// and nothing is written.
#[test]
fn a_backup_without_a_password_while_backups_are_locked_is_never_made_plain_here() {
    let top = scratch("folder-backup-locked-schedule");
    let (root, files, parent) = (top.join("data"), top.join("files"), top.join("backups"));
    for dir in [&root, &files, &parent] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    let mut schedule = read_schedule(&root).unwrap();
    schedule.locked = true;
    write_schedule(&root, &schedule).unwrap();
    let to = top.join("backup");
    for words in [vec!["backup", to.to_str().unwrap()], vec!["backup", "--into", parent.to_str().unwrap()]] {
        let mut seen = Vec::new();
        let done = backup_on(&root, &files, &args(&words), None, &|| Some(HERE.into()), &mut |ask| {
            seen.push(ask.clone());
            Asked::NotRunning
        });
        assert!(done.as_ref().is_err_and(|e| e.contains("--password-stdin")), "{words:?}: {done:?}");
        assert!(matches!(&seen[..], [BackupAsk::NewFolder { .. } | BackupAsk::Into { .. }]), "the window is asked first: {seen:?}");
        assert!(!to.exists(), "{words:?}");
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 0, "{words:?}");
    }
    // Given one: made here, locked with it.
    let pw = Password::new("studio pass");
    backup_on(&root, &files, &args(&["backup", to.to_str().unwrap()]), Some(&pw), &|| Some(HERE.into()), &mut |_| Asked::NotRunning).unwrap();
    assert!(backup_locked(&to));
    let _ = std::fs::remove_dir_all(&top);
}

/// `restore` without `--password-stdin` asks for a locked backup's password at the terminal,
/// which shows nothing as it's typed: never a line read from stdin, which a terminal shows as
/// it's typed and keeps. With no terminal to ask at, it says to use `--password-stdin`.
#[test]
fn a_locked_backup_s_password_is_asked_for_without_showing_it() {
    let mut asked = Vec::new();
    let mut terminal = |prompt: &str| {
        asked.push(prompt.to_string());
        Ok("studio pass".to_string())
    };
    let pw = asked_password(false, &mut &b"typed where it shows\n"[..], &mut terminal).unwrap();
    assert_eq!(pw, Password::new("studio pass"));
    assert_eq!(asked, [ASK_PASSWORD]);
    let pw = asked_password(true, &mut &b"from stdin\n"[..], &mut |_| panic!("not asked at the terminal")).unwrap();
    assert_eq!(pw, Password::new("from stdin"));
    let none = asked_password(false, &mut &b"studio pass\n"[..], &mut |_| Err(std::io::ErrorKind::NotFound.into())).unwrap_err();
    assert!(none.contains("--password-stdin"), "{none}");
    assert!(asked_password(false, &mut &b""[..], &mut |_| Ok(String::new())).is_err(), "an empty one");
}
