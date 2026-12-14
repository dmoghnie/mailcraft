//! Dated backups in a folder kept for them: made whole or not at all, named apart, and only the
//! newest few of their own set kept. Nothing else in the folder is ever removed: another set's
//! backups, one made by hand or by an older MailCraft, one of another format, files a backup
//! didn't make, what's reached through a link, or a backup still being made.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;

const SET: &str = "4f1c2a";

/// A data folder and a data files' folder at `top`, with a little in each.
fn data(top: &Path) -> (PathBuf, PathBuf) {
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    std::fs::write(files.join("zoe@studio.example.mailcraft"), b"data file").unwrap();
    (root, files)
}

fn dated<'a>(root: &'a Path, files: &'a Path, parent: &'a Path, name: &'a str, keep: usize) -> Dated<'a> {
    Dated { root, files, parent, name, keep, set: SET, scheduled: true, leave_out: &[], password: None }
}

/// A backup of `top`'s data made in `parent` under `name`, keeping `keep`.
fn made(top: &Path, parent: &Path, name: &str, keep: usize) -> Made {
    let (root, files) = (top.join("data"), top.join("files"));
    back_up_into(&dated(&root, &files, parent, name, keep), None, &mut |_| true).unwrap()
}

/// What's in `dir`, by name, in order.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// A backup folder at `dir` with `file` in it, whose `backup.json` is `manifest` with that file
/// listed.
fn fake(dir: &Path, manifest: Value) {
    std::fs::create_dir_all(dir.join(SETTINGS)).unwrap();
    std::fs::write(dir.join(SETTINGS).join("accounts.json"), b"[]").unwrap();
    let mut manifest = manifest;
    manifest["files"] = json!([{"path": "settings/accounts.json", "size": 2}]);
    std::fs::write(dir.join(MANIFEST), manifest.to_string()).unwrap();
}

/// A backup appears under its name with everything in it, `backup.json` saying its set, that it
/// was scheduled and which MailCraft made it, and nothing of the folder it was made in; it
/// restores. Another made under a name taken already is numbered.
#[test]
fn a_dated_backup_appears_whole_under_its_name_and_restores() {
    let top = scratch("dated-whole");
    data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    let mut phases = Vec::new();
    let (root, files) = (top.join("data"), top.join("files"));
    let first = back_up_into(&dated(&root, &files, &parent, "MailCraft backup 2026-12-09 0300", 7), None, &mut |p| {
        if phases.last() != Some(&p.phase) {
            phases.push(p.phase);
        }
        true
    })
    .unwrap();
    assert_eq!(phases, [Phase::Measuring, Phase::Copying, Phase::Finishing, Phase::Pruning]);
    assert_eq!(first.path, parent.join("MailCraft backup 2026-12-09 0300"));
    assert_eq!(names(&first.path), [MANIFEST, FILES, SETTINGS]);
    let manifest: Value = serde_json::from_slice(&std::fs::read(first.path.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!((manifest["set"].as_str(), manifest["scheduled"].as_bool()), (Some(SET), Some(true)));
    assert_eq!(manifest["version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
    let second = made(&top, &parent, "MailCraft backup 2026-12-09 0300", 7);
    assert_eq!(second.path, parent.join("MailCraft backup 2026-12-09 0300 (2)"));
    assert_eq!(names(&parent), ["MailCraft backup 2026-12-09 0300", "MailCraft backup 2026-12-09 0300 (2)"]);
    let (root2, files2) = (top.join("restored"), top.join("restored files"));
    assert_eq!(bring_back(&second.path, &root2, &files2, None).unwrap().files, 2);
    assert_eq!(std::fs::read(files2.join("zoe@studio.example.mailcraft")).unwrap(), b"data file");
}

/// What the fuzz target checks of `backup.json` and of a backup's name holds for a dated backup
/// made here, its name, the name of the folder it's made in, and the target's seeds.
#[test]
fn a_dated_backups_list_and_name_are_what_the_fuzz_target_checks() {
    let top = scratch("dated-fuzz");
    data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    let first = made(&top, &parent, "MailCraft backup 2026-12-09 0300", 7);
    assert!(fuzz_manifest(&std::fs::read(first.path.join(MANIFEST)).unwrap()));
    assert!(fuzz_manifest(b"MailCraft backup 2026-12-09 0300 (2)"));
    assert!(fuzz_manifest(b".MailCraft backup 2026-12-09 0300.partial"));
    let seeds = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/backup_manifest");
    for seed in std::fs::read_dir(&seeds).unwrap() {
        let seed = seed.unwrap().path();
        assert!(fuzz_manifest(&std::fs::read(&seed).unwrap()), "{}", seed.display());
    }
    let _ = std::fs::remove_dir_all(&top);
}

/// The folder backups are kept in is never made: a drive not plugged in leaves its mount point
/// empty. A name that isn't a backup's, or a set that isn't a plain id, is refused.
#[test]
fn a_dated_backup_needs_its_folder_there_and_a_backups_name() {
    let top = scratch("dated-missing");
    let (root, files) = data(&top);
    let parent = top.join("Unplugged");
    let failure = back_up_into(&dated(&root, &files, &parent, "MailCraft backup 2026-12-09 0300", 7), None, &mut |_| true).unwrap_err();
    assert!(matches!(failure, BackupFailure::FolderMissing(_)), "{failure}");
    assert!(!parent.exists());
    std::fs::create_dir_all(&parent).unwrap();
    for name in ["../escape", "MailCraft backup 2026-12-09 0300 (2)", "Backup"] {
        let failure = back_up_into(&dated(&root, &files, &parent, name, 7), None, &mut |_| true).unwrap_err();
        assert!(matches!(failure, BackupFailure::BadName(_)), "{name}: {failure}");
    }
    for set in ["", "a/b", "..", &"x".repeat(65)] {
        let plan = Dated { set, ..dated(&root, &files, &parent, "MailCraft backup 2026-12-09 0300", 7) };
        assert!(matches!(back_up_into(&plan, None, &mut |_| true), Err(BackupFailure::BadSet)), "{set}");
    }
    assert!(names(&parent).is_empty());
    let inside = dated(&root, &files, &root, "MailCraft backup 2026-12-09 0300", 7);
    assert!(matches!(back_up_into(&inside, None, &mut |_| true), Err(BackupFailure::InsideDataFolder)));
    assert_eq!(names(&root), ["accounts.json"]);
}

/// The newest few of the set are kept, the new one with them; the older ones go whole.
#[test]
fn the_newest_backups_of_the_set_are_kept() {
    let top = scratch("dated-keep");
    data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    for (name, keep) in [("MailCraft backup 2026-12-01 0300", 7), ("MailCraft backup 2026-12-02 0300", 7), ("MailCraft backup 2026-12-03 0300", 7)] {
        made(&top, &parent, name, keep);
    }
    let last = made(&top, &parent, "MailCraft backup 2026-12-04 0300", 2);
    assert_eq!(last.pruned, [parent.join("MailCraft backup 2026-12-02 0300"), parent.join("MailCraft backup 2026-12-01 0300")]);
    assert!(last.left.is_empty(), "{:?}", last.left);
    assert_eq!(names(&parent), ["MailCraft backup 2026-12-03 0300", "MailCraft backup 2026-12-04 0300"]);
    // The one just made stays, whatever the others say of when they were made.
    let later = parent.join("MailCraft backup 2026-12-05 0300");
    fake(&later, json!({"format": FORMAT, "made": u64::MAX, "set": SET}));
    let newest = made(&top, &parent, "MailCraft backup 2026-12-06 0300", 1);
    assert!(newest.path.join(MANIFEST).is_file());
    assert_eq!(names(&parent), ["MailCraft backup 2026-12-06 0300"]);
}

/// Pruning leaves alone what isn't a backup of this set: another computer's, one made by hand
/// (`backup`, no set) or by an older MailCraft, one of another format, one with a damaged
/// `backup.json`, a folder not named as dated backups are, and a link named as one to a
/// backup of the set. Of one with files it doesn't list, only what it lists goes: the folder
/// stays with the rest, and is said to be left. A listed file reached through a link stays.
#[test]
fn pruning_never_removes_what_a_backup_of_the_set_didnt_make() {
    let top = scratch("dated-others");
    let (root, files) = data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    let old = |day: u32| parent.join(format!("MailCraft backup 2026-11-{day:02} 0300"));
    fake(&old(1), json!({"format": FORMAT, "made": 1, "set": "another-computer"}));
    fake(&old(2), json!({"format": FORMAT, "made": 2}));
    back_up(&root, &files, &old(3), &[], None).unwrap();
    fake(&old(4), json!({"format": "mailcraft-folder-backup-v2", "made": 4, "set": SET}));
    std::fs::create_dir_all(old(5)).unwrap();
    std::fs::write(old(5).join(MANIFEST), b"{\"format\": \"mailcraft-folder-backup-v1\", \"set\": \"4f1c2a\", \"files\": [{\"path\": \"../x\"")
        .unwrap();
    fake(&parent.join("Before the move"), json!({"format": FORMAT, "made": 6, "set": SET}));
    fake(&old(7), json!({"format": FORMAT, "made": 7, "set": SET}));
    std::fs::write(old(7).join("notes.txt"), b"mine").unwrap();
    std::fs::create_dir_all(old(7).join(SETTINGS).join("mine")).unwrap();
    let elsewhere = top.join("Elsewhere");
    fake(&elsewhere.join("MailCraft backup 2026-11-08 0300"), json!({"format": FORMAT, "made": 8, "set": SET}));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(elsewhere.join("MailCraft backup 2026-11-08 0300"), old(8)).unwrap();
        // A backup of the set whose settings folder is a link to one outside it.
        let linked = old(9);
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::create_dir_all(elsewhere.join("settings")).unwrap();
        std::fs::write(elsewhere.join("settings").join("accounts.json"), b"[]").unwrap();
        std::os::unix::fs::symlink(elsewhere.join("settings"), linked.join(SETTINGS)).unwrap();
        let manifest = json!({"format": FORMAT, "made": 9, "set": SET, "files": [{"path": "settings/accounts.json", "size": 2}]});
        std::fs::write(linked.join(MANIFEST), manifest.to_string()).unwrap();
    }
    let before = names(&parent);
    let newest = made(&top, &parent, "MailCraft backup 2026-12-01 0300", 1);
    for day in [1, 2, 3, 4, 5] {
        assert!(old(day).join(MANIFEST).is_file(), "{day}");
    }
    assert!(parent.join("Before the move").join(MANIFEST).is_file());
    // Only what its backup.json lists went, and that.
    assert_eq!(names(&old(7)), ["notes.txt", SETTINGS]);
    assert_eq!(names(&old(7).join(SETTINGS)), ["mine"]);
    assert!(newest.left.contains(&old(7)), "{:?}", newest.left);
    assert!(elsewhere.join("MailCraft backup 2026-11-08 0300").join(MANIFEST).is_file(), "reached through a link");
    assert!(elsewhere.join("settings").join("accounts.json").is_file(), "reached through a link");
    #[cfg(unix)]
    {
        assert!(std::fs::symlink_metadata(old(8)).unwrap().file_type().is_symlink());
        // Its own link and backup.json go; the folder stays, holding the link.
        assert_eq!(names(&old(9)), [SETTINGS]);
        assert!(newest.left.contains(&old(9)), "{:?}", newest.left);
    }
    let mut after = before.clone();
    after.push("MailCraft backup 2026-12-01 0300".into());
    after.sort();
    assert_eq!(names(&parent), after);
}

/// A folder a backup of the set began and never finished is removed by the next backup; another
/// set's, one still being made (its mark locked), and what a backup didn't put in one are left.
/// So is one finished but for its name, which the backup making it may be about to rename: it's
/// said to be left.
#[test]
fn a_backup_never_finished_is_removed_but_one_being_made_isnt() {
    let top = scratch("dated-partial");
    data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    let partial = |day: u32| parent.join(format!(".MailCraft backup 2026-11-{day:02} 0300.partial"));
    let begun = |day: u32, set: &str| {
        std::fs::create_dir_all(partial(day).join(FILES).join("sub")).unwrap();
        std::fs::write(partial(day).join(FILES).join("zoe@studio.example.mailcraft.partial"), b"half").unwrap();
        std::fs::write(partial(day).join(FILES).join("sub").join("a"), b"a").unwrap();
        std::fs::write(partial(day).join(PARTIAL_MARK), set).unwrap();
    };
    begun(1, SET);
    begun(2, "another-computer");
    begun(3, SET);
    let held = std::fs::File::open(partial(3).join(PARTIAL_MARK)).unwrap();
    held.lock().unwrap();
    begun(4, SET);
    std::fs::write(partial(4).join("mine.txt"), b"mine").unwrap();
    // Finished but for its name.
    fake(&partial(5), json!({"format": FORMAT, "made": 5, "set": SET}));
    fake(&partial(6), json!({"format": FORMAT, "made": 6, "set": "another-computer"}));
    let newest = made(&top, &parent, "MailCraft backup 2026-12-01 0300", 7);
    assert!(!partial(1).exists());
    assert!(partial(2).join(PARTIAL_MARK).is_file() && partial(6).join(MANIFEST).is_file(), "another set's");
    assert!(partial(3).join(FILES).join("sub").join("a").is_file(), "being made");
    assert_eq!(names(&partial(4)), ["mine.txt"]);
    assert_eq!(names(&partial(5)), [MANIFEST, SETTINGS], "perhaps about to be renamed");
    // Each said once, though both the backup's start and its pruning look for them.
    let mut left = newest.left.clone();
    left.sort();
    assert_eq!(left, [partial(4), partial(5)]);
    drop(held);
}

/// Every file a backup copies, its `backup.json`, its folders and then its new name are flushed
/// to the disk before any older backup is removed for it: a power cut just after can't leave
/// its files empty with the older ones gone.
#[test]
fn a_dated_backup_is_on_the_disk_before_an_older_one_is_removed() {
    use super::super::durable::FLUSHED;
    let top = scratch("dated-flushed");
    let (root, files) = data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    made(&top, &parent, "MailCraft backup 2026-12-08 0300", 1);
    FLUSHED.with_borrow_mut(Vec::clear);
    let mut at_pruning = Vec::new();
    let newest = back_up_into(&dated(&root, &files, &parent, "MailCraft backup 2026-12-09 0300", 1), None, &mut |p| {
        if p.phase == Phase::Pruning {
            at_pruning = FLUSHED.with_borrow(Vec::clone);
        }
        true
    })
    .unwrap();
    assert_eq!(newest.pruned, [parent.join("MailCraft backup 2026-12-08 0300")]);
    // Flushed where they were made, before the folder was named.
    let partial = parent.join(".MailCraft backup 2026-12-09 0300.partial");
    let copied = [partial.join(SETTINGS).join("accounts.json.partial"), partial.join(FILES).join("zoe@studio.example.mailcraft.partial")];
    let folders = [partial.join(SETTINGS), partial.join(FILES), partial.clone()];
    for path in copied.iter().chain([&partial.join(MANIFEST)]).chain(&folders) {
        assert!(at_pruning.contains(path), "{} not flushed: {at_pruning:?}", path.display());
    }
    assert_eq!(at_pruning.last(), Some(&parent), "its name, last");
}

/// A backup that fails, or is stopped, leaves nothing of itself and removes no older backup.
#[test]
fn a_backup_that_fails_prunes_nothing_and_leaves_nothing() {
    let top = scratch("dated-fails");
    let (root, files) = data(&top);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    for day in 1..=3 {
        made(&top, &parent, &format!("MailCraft backup 2026-11-{day:02} 0300"), 7);
    }
    let before = names(&parent);
    for stop_at in [Phase::Measuring, Phase::Copying, Phase::Finishing] {
        let failure =
            back_up_into(&dated(&root, &files, &parent, "MailCraft backup 2026-12-01 0300", 1), None, &mut |p| p.phase != stop_at).unwrap_err();
        assert!(matches!(failure, BackupFailure::Stopped), "{stop_at:?}: {failure}");
        assert_eq!(names(&parent), before, "{stop_at:?}");
    }
    // A file that can't be read.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = root.join("locked.json");
        std::fs::write(&locked, b"{}").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&locked).is_err() {
            let failure = made_failing(&root, &files, &parent);
            assert!(matches!(failure, BackupFailure::Io { .. }), "{failure}");
            assert_eq!(names(&parent), before);
        }
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[cfg(unix)]
fn made_failing(root: &Path, files: &Path, parent: &Path) -> BackupFailure {
    back_up_into(&dated(root, files, parent, "MailCraft backup 2026-12-01 0300", 1), None, &mut |_| true).unwrap_err()
}

/// With the store open, its data files are copied as each was at one moment while it writes
/// them, and the backup restores into a store that reads the mail back.
#[test]
fn a_store_s_open_data_files_are_copied_at_one_moment_and_restore() {
    use mailcraft_model::{AccountConfig, MessageKey};
    let top = scratch("dated-store");
    let (root, files) = (top.join("app"), top.join("Files"));
    let store = crate::Store::open_packed(&root, &files).unwrap();
    store.save_accounts(&[AccountConfig { id: "a1".into(), email: "zoe@studio.example".into(), ..Default::default() }]).unwrap();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    store.write_body(&key, b"Subject: hi\r\n\r\nhello").unwrap();
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    let plan = Dated {
        root: &root,
        files: &files,
        parent: &parent,
        name: "MailCraft backup 2026-12-09 0300",
        keep: 7,
        set: SET,
        scheduled: false,
        leave_out: &[],
        password: None,
    };
    let mut go_on = |_: Progress| true;
    let run = super::super::copy::Run::new(&mut go_on, Some(&store), &files);
    assert_eq!(run.kept_files(), ["zoe@studio.example.mailcraft"], "copied by the store");
    drop(run);
    let snapshots = super::super::copy::SNAPSHOTS.get();
    let made = back_up_into(&plan, Some(&store), &mut |_| true).unwrap();
    // The backup handed its data file to the store: an idle data file copied byte for byte
    // would restore the same.
    assert_eq!(super::super::copy::SNAPSHOTS.get() - snapshots, 1, "copied by the store");
    assert!(
        made.backed.notes.iter().all(|n| !matches!(n, BackupNote::DamagedCopiedWhole(_) | BackupNote::AccountGone(_))),
        "{:?}",
        made.backed.notes
    );
    assert!(made.backed.entries.iter().any(|e| e.path == "files/zoe@studio.example.mailcraft"), "{:?}", made.backed.entries);
    // Still the store's, and written to as ever.
    store.write_body(&MessageKey { uid: 8, ..key.clone() }, b"Subject: later\r\n\r\n").unwrap();
    drop(store);
    let (root2, files2) = (top.join("restored"), top.join("Restored Files"));
    bring_back(&made.path, &root2, &files2, None).unwrap();
    let restored = crate::Store::open_packed(&root2, &files2).unwrap();
    assert_eq!(restored.read_body(&key).as_deref(), Some(&b"Subject: hi\r\n\r\nhello"[..]));
    assert_eq!(restored.read_body(&MessageKey { uid: 8, ..key }), None);
}

/// A drive that fills up while the store copies an open data file is said to be full, as it is
/// for any other file: the store's error keeps the disk's own kind.
#[test]
fn a_full_drive_while_a_data_file_is_copied_is_said_to_be_full() {
    let from = Path::new("/Volumes/B/zoe@studio.example.mailcraft");
    let full = crate::StoreError::Io { path: "a1".into(), source: std::io::ErrorKind::StorageFull.into() };
    let BackupFailure::Io { path, error } = super::super::copy::snapshot_failure(from, full) else { panic!("not the disk's") };
    assert_eq!(path, from);
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull, "{error}");
    let damaged = crate::StoreError::Damaged { path: "a1".into(), what: "pieces".into() };
    let BackupFailure::Io { error, .. } = super::super::copy::snapshot_failure(from, damaged) else { panic!("not the disk's") };
    assert_eq!(error.kind(), std::io::ErrorKind::Other, "{error}");
}

/// A v1 backup, its `backup.json` without a set, whether it was scheduled or which MailCraft
/// made it, still restores.
#[test]
fn a_v1_backup_without_the_new_fields_still_restores() {
    let top = scratch("dated-v1");
    let to = top.join("backup");
    fake(&to, json!({"format": FORMAT, "made": 1}));
    let (root, files) = (top.join("data"), top.join("files"));
    assert_eq!(bring_back(&to, &root, &files, None).unwrap().files, 1);
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), b"[]");
}
