use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::copy::{AgentStore, store_copy};
use super::*;

mod dated;
mod names;
mod restore;
mod schedule;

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

/// The data files a backup says it left outside are said as MailCraft starts and by the CLI:
/// a `backup.json` listing millions, or names no file has, gives no more than a notice can say.
#[test]
fn a_backup_says_only_so_many_data_files_left_outside_it() {
    let top = scratch("folder-backup-outside-many");
    let to = top.join("backup");
    std::fs::create_dir_all(to.join(SETTINGS)).unwrap();
    std::fs::write(to.join(SETTINGS).join("accounts.json"), b"[]").unwrap();
    let long = "x".repeat(10_000);
    let mut names: Vec<String> = vec![long.clone(), "archive.pst.mailcraft".into()];
    names.extend((0..100_000).map(|i| format!("{i:012}")));
    let manifest = json!({"format": FORMAT, "files": [{"path": "settings/accounts.json", "size": 2}], "outside": names});
    std::fs::write(to.join(MANIFEST), manifest.to_string()).unwrap();
    let checked = check_backup(&to, None).unwrap();
    let outside = checked.outside();
    assert_eq!(outside.len(), 100, "only so many");
    assert_eq!(outside.first().map(String::as_str), Some("archive.pst.mailcraft"), "a name no file has is passed over");
    assert!(outside.iter().all(|n| n.len() <= 255));
    assert!(fuzz_manifest(manifest.to_string().as_bytes()));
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
        assert!(bring_back(&to, &root, &files, None).is_err(), "{path}");
    }
    let manifest = json!({"format": FORMAT, "files": [{"path": "settings/accounts.json", "size": 3}]});
    std::fs::write(to.join(MANIFEST), manifest.to_string()).unwrap();
    assert!(bring_back(&to, &root, &files, None).unwrap_err().to_string().contains("isn't as it was saved"));
    assert!(!root.exists() && !files.exists(), "nothing was written");
    let manifest = json!({"format": FORMAT, "files": [{"path": "settings/accounts.json", "size": 2}]});
    std::fs::write(to.join(MANIFEST), manifest.to_string()).unwrap();
    assert_eq!(bring_back(&to, &root, &files, None).unwrap().files, 1);
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), b"[]");
    let _ = std::fs::remove_dir_all(&top);
}

/// A data file kept outside the data files' folder (an Outlook data file's copy beside it, a POP
/// account's data file taken where it was) isn't copied: the backup says so by its name, in
/// `backup.json` and in its notes, and the restore says it again. One the list names in the data
/// files' folder by its whole path is copied as any other; one that's gone isn't named.
#[test]
fn a_data_file_kept_outside_is_left_out_and_named() {
    let top = scratch("folder-backup-outside");
    let (root, files, elsewhere) = (top.join("data"), top.join("files"), top.join("Documents"));
    for dir in [&root, &files, &elsewhere] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    std::fs::write(files.join("zoe@studio.example.mailcraft"), b"zoe").unwrap();
    std::fs::write(files.join("in place.mailcraft"), b"pop").unwrap();
    std::fs::write(elsewhere.join("archive.mailcraft"), b"archive").unwrap();
    let names = json!({
        "a1": "zoe@studio.example.mailcraft",
        "a2": elsewhere.join("archive.mailcraft"),
        "a3": files.join("in place.mailcraft"),
        "a4": elsewhere.join("gone.mailcraft"),
    });
    std::fs::write(root.join("datafiles.json"), names.to_string()).unwrap();
    let to = top.join("backup");
    let backed = back_up(&root, &files, &to, &[], None).unwrap();
    assert_eq!(backed.outside, ["archive.mailcraft"]);
    assert!(backed.notes.contains(&BackupNote::KeptElsewhere("archive.mailcraft".into())), "{:?}", backed.notes);
    let copied = listed(&to);
    assert!(copied.contains(&"files/in place.mailcraft".to_string()) && !copied.iter().any(|p| p.contains("archive")), "{copied:?}");
    let manifest: Value = serde_json::from_slice(&std::fs::read(to.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest["outside"], json!(["archive.mailcraft"]));
    assert_eq!(check_backup(&to, None).unwrap().outside(), ["archive.mailcraft"]);
    let brought = bring_back(&to, &top.join("data2"), &top.join("files2"), None).unwrap();
    assert_eq!(brought.outside, ["archive.mailcraft"]);

    // Nothing kept outside: `backup.json` says nothing of it.
    std::fs::write(root.join("datafiles.json"), json!({"a1": "zoe@studio.example.mailcraft"}).to_string()).unwrap();
    let plain = top.join("plain");
    assert!(back_up(&root, &files, &plain, &[], None).unwrap().outside.is_empty());
    let manifest: Value = serde_json::from_slice(&std::fs::read(plain.join(MANIFEST)).unwrap()).unwrap();
    assert!(manifest.get("outside").is_none());
    // A list that can't be read names none (and the backup is made all the same).
    std::fs::write(root.join("datafiles.json"), b"not json").unwrap();
    assert!(back_up(&root, &files, &top.join("damaged"), &[], None).unwrap().outside.is_empty());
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
    let Backed { notes, .. } = back_up(&root, &files, &to, &[], None).unwrap();
    assert_eq!(notes, [BackupNote::StoreAsFiles]);
    assert!(notes[0].to_string().contains("database files"));
    let paths = listed(&to);
    assert!(paths.iter().any(|p| p == "settings/agent-store/PG_VERSION"), "{paths:?}");
    assert!(paths.iter().any(|p| p == "settings/agent-store-backup.json"), "{paths:?}");
    assert!(!paths.iter().any(|p| p.starts_with("settings/agent-store-restoring")), "an unfinished restore: {paths:?}");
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
    let backed = back_up(&root, &files, &to, &[], None).unwrap();
    assert_eq!(backed.skipped, [odd]);
    assert_eq!(listed(&to), ["settings/accounts.json"]);
    let _ = std::fs::remove_dir_all(&top);
}

/// A backup isn't made inside a data folder named through a link: neither the data folder, nor
/// the data files' folder, nor the backup's own folder (through a link, or with `..` after a
/// folder not made yet), and nothing is written there.
#[cfg(unix)]
#[test]
fn a_backup_inside_a_data_folder_named_through_a_link_is_refused() {
    let top = scratch("folder-backup-link");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    std::os::unix::fs::symlink(&root, top.join("data-link")).unwrap();
    std::os::unix::fs::symlink(&files, top.join("files-link")).unwrap();
    let refused = |root: &Path, files: &Path, to: &Path| {
        let failure = back_up(root, files, to, &[], None).unwrap_err();
        assert!(matches!(failure, BackupFailure::InsideDataFolder), "{}: {failure}", to.display());
    };
    refused(&top.join("data-link"), &files, &root.join("backup"));
    refused(&root, &top.join("files-link"), &files.join("backup"));
    refused(&root, &files, &top.join("data-link").join("backup"));
    refused(&root, &files, &top.join("files-link").join("backup"));
    refused(&root, &files, &top.join("new").join("..").join("data-link").join("backup"));
    assert!(!root.join("backup").exists() && !files.join("backup").exists(), "written inside a data folder");
    assert!(back_up(&top.join("data-link"), &top.join("files-link"), &top.join("backup"), &[], None).is_ok(), "beside them");
    let _ = std::fs::remove_dir_all(&top);
}

/// On a file system that ignores case (as macOS's and Windows' do unless asked not to), the data
/// folder named in another case is the same folder, and a backup isn't made inside it.
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn a_backup_inside_a_data_folder_named_in_another_case_is_refused() {
    let top = scratch("folder-backup-case");
    let (root, files) = (top.join("Data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    if !top.join("DATA").is_dir() {
        // This file system tells case apart: DATA would be another folder.
        let _ = std::fs::remove_dir_all(&top);
        return;
    }
    let failure = back_up(&root, &files, &top.join("DATA").join("backup"), &[], None).unwrap_err();
    assert!(matches!(failure, BackupFailure::InsideDataFolder), "{failure}");
    assert!(!root.join("backup").exists(), "written inside the data folder");
    let _ = std::fs::remove_dir_all(&top);
}

/// On macOS, `/Users` and `/private` are firmlinks into `/System/Volumes/Data`, which resolving
/// a path doesn't follow: a data folder, its data files' folder or a backup folder named through
/// `/System/Volumes/Data` is still the same folder, and a backup isn't made inside it.
#[cfg(target_os = "macos")]
#[test]
fn a_backup_inside_a_data_folder_named_through_a_firmlink_is_refused() {
    let top = std::fs::canonicalize(scratch("folder-backup-firmlink")).unwrap();
    let other = Path::new("/System/Volumes/Data").join(top.strip_prefix("/").unwrap());
    if !other.is_dir() {
        // No firmlinks here (before macOS 10.15).
        let _ = std::fs::remove_dir_all(&top);
        return;
    }
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    let refused = |root: &Path, files: &Path, to: &Path| {
        let failure = back_up(root, files, to, &[], None).unwrap_err();
        assert!(matches!(failure, BackupFailure::InsideDataFolder), "{}: {failure}", to.display());
    };
    refused(&root, &files, &other.join("data").join("backup"));
    refused(&root, &files, &other.join("files").join("backup"));
    refused(&other.join("data"), &files, &root.join("backup"));
    refused(&root, &other.join("files"), &files.join("backup"));
    assert!(!root.join("backup").exists() && !files.join("backup").exists(), "written inside a data folder");
    assert!(back_up(&root, &files, &other.join("backup"), &[], None).is_ok(), "beside them");
    let _ = std::fs::remove_dir_all(&top);
}

/// A copy a compaction is making of a data file (`<name>.mailcraft.compacting` beside it) isn't
/// in a backup: it's half made, as big as the data file, written all the while it's copied, and
/// removed when the data files next open anyway. Other files of the data files' folder are.
#[test]
fn a_compactions_half_made_copy_is_left_out() {
    let top = scratch("folder-backup-compacting");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(files.join("sub")).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    std::fs::write(files.join("zoe@studio.example.mailcraft"), b"data file").unwrap();
    std::fs::write(files.join("zoe@studio.example.mailcraft.compacting"), b"half made").unwrap();
    std::fs::write(files.join("notes.compacting"), b"not a copy").unwrap();
    std::fs::write(files.join("sub").join("a.mailcraft.compacting"), b"not where copies are made").unwrap();
    let to = top.join("backup");
    back_up(&root, &files, &to, &[], None).unwrap();
    let mut paths = listed(&to);
    paths.sort();
    assert_eq!(paths, ["files/notes.compacting", "files/sub/a.mailcraft.compacting", "files/zoe@studio.example.mailcraft", "settings/accounts.json"]);
    assert!(!to.join(FILES).join("zoe@studio.example.mailcraft.compacting").exists());
    let _ = std::fs::remove_dir_all(&top);
}

/// A data file in the data files' folder can be named with its extension in another case
/// (`Archive.MailCraft`, taken where it is or made there by New Outlook Data File): the copy a
/// compaction makes of it, named after it, is left out of a backup too.
#[test]
fn a_compactions_copy_of_a_data_file_named_in_another_case_is_left_out() {
    let top = scratch("folder-backup-compacting-case");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    std::fs::write(files.join("Archive.MailCraft"), b"data file").unwrap();
    std::fs::write(files.join("Archive.MailCraft.compacting"), b"half made").unwrap();
    let to = top.join("backup");
    back_up(&root, &files, &to, &[], None).unwrap();
    let mut paths = listed(&to);
    paths.sort();
    assert_eq!(paths, ["files/Archive.MailCraft", "settings/accounts.json"]);
    assert!(!to.join(FILES).join("Archive.MailCraft.compacting").exists());
    let _ = std::fs::remove_dir_all(&top);
}

/// Made by the process that has the data files open (`mailcraft-cli backup FOLDER` asking the
/// open window), each data file is copied by the store as it was at one moment; stopped, or
/// failed, at any point, it leaves nothing in the folder, and the folder goes when it made it,
/// with the folders above it that it made.
#[test]
fn a_backup_into_a_new_folder_with_the_store_copies_its_data_files_and_a_stopped_one_leaves_nothing() {
    use mailcraft_model::{AccountConfig, MessageKey};
    let top = scratch("folder-backup-with-store");
    let (root, files) = (top.join("app"), top.join("Files"));
    let store = crate::Store::open_packed(&root, &files).unwrap();
    store.save_accounts(&[AccountConfig { id: "a1".into(), email: "zoe@studio.example".into(), ..Default::default() }]).unwrap();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    store.write_body(&key, b"Subject: hi\r\n\r\nhello").unwrap();

    let empty = top.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    for to in [top.join("new").join("backup"), empty.clone()] {
        for stop_at in [Phase::Measuring, Phase::Copying] {
            let failure = back_up_with(&root, &files, &to, &[], Some(&store), None, &mut |p| p.phase != stop_at).unwrap_err();
            assert!(matches!(failure, BackupFailure::Stopped), "{stop_at:?}: {failure}");
            assert!(!has_entries(&to), "{stop_at:?}: nothing left in {}", to.display());
            assert_eq!(to.exists(), to == empty, "{stop_at:?}: only a folder it made goes");
            assert!(!top.join("new").exists(), "{stop_at:?}: the folders it made above it go too");
        }
    }

    let snapshots = super::copy::SNAPSHOTS.get();
    let to = top.join("backup");
    let backed = back_up_with(&root, &files, &to, &[], Some(&store), None, &mut |_| true).unwrap();
    assert_eq!(super::copy::SNAPSHOTS.get() - snapshots, 1, "copied by the store");
    assert!(backed.entries.iter().any(|e| e.path == "files/zoe@studio.example.mailcraft"), "{:?}", backed.entries);
    drop(store);
    let (root2, files2) = (top.join("restored"), top.join("Restored Files"));
    bring_back(&to, &root2, &files2, None).unwrap();
    let restored = crate::Store::open_packed(&root2, &files2).unwrap();
    assert_eq!(restored.read_body(&key).as_deref(), Some(&b"Subject: hi\r\n\r\nhello"[..]));
}

/// Issue #222: the CLI holds the data folder's window lock (`.locks/foreground.lock`) while it
/// restores into it, so nothing starts on the folder meanwhile. That lock, said to be the
/// restoring process's own, isn't something in the folder, and it stays when a restore fails
/// part-way; anything else there, another process's lock too, still is.
#[test]
fn a_restore_doesnt_count_its_own_lock_as_files_in_the_folder() {
    let top = scratch("folder-restore-held");
    let to = top.join("backup");
    std::fs::create_dir_all(to.join(SETTINGS)).unwrap();
    std::fs::write(to.join(SETTINGS).join("accounts.json"), b"[]").unwrap();
    std::fs::write(to.join(MANIFEST), json!({"format": FORMAT, "files": [{"path": "settings/accounts.json", "size": 2}]}).to_string()).unwrap();
    let locked = |name: &str, other: Option<&str>| {
        let root = top.join(name);
        let held = root.join(".locks").join("foreground.lock");
        std::fs::create_dir_all(root.join(".locks")).unwrap();
        std::fs::write(&held, b"").unwrap();
        if let Some(other) = other {
            std::fs::write(root.join(other), b"").unwrap();
        }
        (root, held)
    };
    let (root, held) = locked("only", None);
    assert_eq!(bring_back_holding(&to, &root, &top.join("only-files"), None, Some(&held)).unwrap().files, 1);
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), b"[]");
    assert!(held.is_file(), "the lock stays");
    // Not said to be the restoring process's, the lock is something in the folder.
    let (root, _) = locked("unsaid", None);
    assert!(matches!(bring_back(&to, &root, &top.join("unsaid-files"), None), Err(BackupFailure::RestoreNotEmpty { data_files: false, .. })));
    for (n, other) in [".locks/background.lock", "ui.json"].into_iter().enumerate() {
        let (root, held) = locked(&format!("other{n}"), Some(other));
        let failure = bring_back_holding(&to, &root, &top.join(format!("other{n}-files")), None, Some(&held)).unwrap_err();
        assert!(matches!(failure, BackupFailure::RestoreNotEmpty { data_files: false, .. }), "{other}: {failure}");
        assert!(!root.join("accounts.json").exists(), "{other}: nothing written");
    }
    // A file it can't write once another is written (its folder would be the lock): what was
    // brought goes again, and the lock stays where it is.
    let blocked = "settings/.locks/foreground.lock/inside";
    std::fs::create_dir_all(to.join(SETTINGS).join(".locks").join("foreground.lock")).unwrap();
    std::fs::write(to.join(blocked), b"x").unwrap();
    let files = json!([{"path": "settings/accounts.json", "size": 2}, {"path": blocked, "size": 1}]);
    std::fs::write(to.join(MANIFEST), json!({"format": FORMAT, "files": files}).to_string()).unwrap();
    let (root, held) = locked("fails", None);
    assert!(bring_back_holding(&to, &root, &top.join("fails-files"), None, Some(&held)).is_err());
    assert!(!root.join("accounts.json").exists(), "taken away again");
    assert!(held.is_file(), "the lock stays");
    let _ = std::fs::remove_dir_all(&top);
}
