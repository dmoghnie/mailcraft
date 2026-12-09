use super::*;
use mailcraft_engine::model::MessageKey;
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
    let Backed { entries, notes, .. } = back_up(&root, &files, &to, &LEAVE_OUT).unwrap();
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
    assert_eq!(bring_back(&to, &root2, &files2).unwrap(), paths.len());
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
    let e = bring_back(&to, &root2, &files2).unwrap_err().to_string();
    assert!(e.contains("already has files in it"), "{e}");
    // Nor a backup into itself, nor into one that has files.
    assert!(back_up(&root2, &files2, &root2.join("inside"), &LEAVE_OUT).is_err());
    assert!(back_up(&root2, &files2, &to, &LEAVE_OUT).unwrap_err().to_string().contains("already has files in it"));
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_backup_that_names_a_file_outside_it_or_a_changed_file_is_refused_before_anything_is_written() {
    let top = scratch("folder-backup-bad");
    let to = top.join("backup");
    std::fs::create_dir_all(to.join(SETTINGS)).unwrap();
    std::fs::write(to.join(SETTINGS).join("accounts.json"), b"[]").unwrap();
    let (root, files) = (top.join("data"), top.join("files"));
    for path in ["settings/../escape", "files//x", "other/accounts.json", "/settings/accounts.json", "settings"] {
        let manifest = json!({"format": FORMAT, "files": [{"path": path, "size": 1}]});
        std::fs::write(to.join(MANIFEST), manifest.to_string()).unwrap();
        assert!(bring_back(&to, &root, &files).is_err(), "{path}");
    }
    let manifest = json!({"format": FORMAT, "files": [{"path": "settings/accounts.json", "size": 3}]});
    std::fs::write(to.join(MANIFEST), manifest.to_string()).unwrap();
    assert!(bring_back(&to, &root, &files).unwrap_err().to_string().contains("isn't as it was saved"));
    assert!(!root.exists() && !files.exists(), "nothing was written");
    let manifest = json!({"format": FORMAT, "files": [{"path": "settings/accounts.json", "size": 2}]});
    std::fs::write(to.join(MANIFEST), manifest.to_string()).unwrap();
    assert_eq!(bring_back(&to, &root, &files).unwrap(), 1);
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), b"[]");
    let _ = std::fs::remove_dir_all(&top);
}

/// Which of the agents' store goes into a backup: its backup when that's up to date; its own
/// files only when nothing has them open and the backup isn't; nothing where the folder can't
/// say whether they're being written (Windows, which keeps no backup or open marker yet).
#[test]
fn the_agents_store_goes_as_its_backup_or_its_files_at_rest_and_never_half_written() {
    let store = |backed_up, behind, open, marked| AgentStore { exists: true, backed_up, behind, open, marked };
    let said = |s: &AgentStore| store_copy(s).1.map(|n| n.to_string()).unwrap_or_default();
    // Its backup, up to date, open or not.
    assert_eq!(store_copy(&store(true, false, true, true)), (false, None));
    assert_eq!(store_copy(&store(true, false, false, true)), (false, None));
    // Closed, with no backup or one behind it: its files.
    assert!(store_copy(&store(false, false, false, true)).0);
    assert!(store_copy(&store(true, true, false, true)).0, "a backup that fell behind isn't taken for the store");
    // Open, with no backup or one behind it: left out, and said why.
    assert!(!store_copy(&store(false, false, true, true)).0);
    assert!(said(&store(false, false, true, true)).contains("five minutes"));
    assert!(!store_copy(&store(true, true, true, true)).0);
    assert!(said(&store(true, true, true, true)).contains("couldn't bring its backup up to date"));
    // Where nothing says it's open, its files may be being written all the same.
    for (backed_up, behind, open) in [(false, false, false), (true, false, false), (false, false, true)] {
        let windows = store(backed_up, behind, open, false);
        assert!(!store_copy(&windows).0, "{backed_up} {behind} {open}");
        assert!(said(&windows).contains("isn't in it"));
    }
    assert_eq!(store_copy(&AgentStore { exists: false, backed_up: false, behind: false, open: false, marked: false }), (false, None));
}

/// Closed, with a backup that fell behind it (the store grew past the backup's limit), the
/// store's own files go into the backup, beside that backup.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_closed_store_whose_backup_fell_behind_is_copied_as_its_files() {
    let top = scratch("folder-backup-behind");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(root.join("agent-store")).unwrap();
    std::fs::write(root.join("agent-store").join("PG_VERSION"), "17\n").unwrap();
    std::fs::write(root.join("agent-store-backup.json"), b"{\"format\":\"fixture\"}").unwrap();
    std::fs::write(root.join("agent-store-backup-behind"), b"1765180800").unwrap();
    std::fs::create_dir_all(root.join("agent-store-restoring")).unwrap();
    std::fs::write(root.join("agent-store-restoring").join("PG_VERSION"), "17\n").unwrap();
    let to = top.join("backup");
    let Backed { notes, .. } = back_up(&root, &files, &to, &LEAVE_OUT).unwrap();
    assert_eq!(notes, [BackupNote::StoreAsFiles]);
    assert!(notes[0].to_string().contains("database files"));
    let paths = listed(&to);
    assert!(paths.iter().any(|p| p == "settings/agent-store/PG_VERSION"), "{paths:?}");
    assert!(paths.iter().any(|p| p == "settings/agent-store-backup.json"), "{paths:?}");
    assert!(!paths.iter().any(|p| p.starts_with("settings/agent-store-restoring")), "an unfinished restore: {paths:?}");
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
    let backed = back_up(&root, &files, &to, &LEAVE_OUT).unwrap();
    assert_eq!(listed(&to), ["settings/accounts.json"]);
    assert_eq!((backed.entries.len(), backed.bytes), (1, 2));
    let _ = std::fs::remove_dir_all(&top);
}

/// A file whose name isn't Unicode is left out and said to be, not copied under a name
/// `backup.json` can't hold. Linux only: macOS's file systems refuse such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_isnt_unicode_is_left_out_and_said_to_be() {
    use std::os::unix::ffi::OsStrExt;
    let top = scratch("folder-backup-bytes");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    let odd = root.join(std::ffi::OsStr::from_bytes(b"odd-\xff"));
    std::fs::write(&odd, b"x").unwrap();
    let to = top.join("backup");
    let backed = back_up(&root, &files, &to, &LEAVE_OUT).unwrap();
    assert_eq!(backed.skipped, [odd]);
    assert_eq!(listed(&to), ["settings/accounts.json"]);
    let _ = std::fs::remove_dir_all(&top);
}
