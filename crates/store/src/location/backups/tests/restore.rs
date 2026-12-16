//! A backup restored from the window: asked for, then carried out at the next start; put back
//! when it fails or a start stops part way at any step, so MailCraft never starts without its
//! data folder; and the file beside the data folder never leads anything else to be removed.

use std::collections::BTreeSet;

use mailcraft_model::dates::Civil;

use super::super::restore::{ASIDE_MARK, MARK, Point, Then, apply_with};
use super::*;

const AT: Civil = Civil { year: 2026, month: 12, day: 14, hour: 10, minute: 30, weekday: 0 };

/// A data folder in use (`root`, its data files in `files`) holding `old`, and a backup of
/// another holding `new`.
struct Setup {
    top: PathBuf,
    root: PathBuf,
    files: PathBuf,
    backup: PathBuf,
}

fn data_folder(root: &Path, files: &Path, what: &[u8]) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::create_dir_all(files).unwrap();
    std::fs::write(root.join("accounts.json"), what).unwrap();
    std::fs::write(files.join("zoe@studio.example.mailcraft"), what).unwrap();
}

/// The data files apart (`apart`: in Documents, as MailCraft keeps them) or inside the data
/// folder (`--data`).
fn setup(name: &str, apart: bool) -> Setup {
    let top = scratch(&format!("restore-{name}"));
    let root = top.join("Application Support").join("MailCraft");
    let files = if apart { top.join("Documents").join("MailCraft Files") } else { root.join("MailCraft Files") };
    data_folder(&root, &files, b"old");
    // This computer's own: where the data files are, and the schedule.
    std::fs::write(root.join("location.json"), json!({"path": files}).to_string()).unwrap();
    std::fs::write(root.join(SCHEDULE), b"{\"every\":\"day\"}").unwrap();
    let (other_root, other_files) = (top.join("other").join("data"), top.join("other").join("files"));
    data_folder(&other_root, &other_files, b"new");
    let backup = top.join("Backups").join("MailCraft backup 2026-12-01 0300");
    back_up(&other_root, &other_files, &backup, &[], None).unwrap();
    Setup { top, root, files, backup }
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

/// The names in the folders the data folder and the data files' folder are in.
fn beside(s: &Setup) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for dir in [s.root.parent().unwrap(), s.files.parent().unwrap()] {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            names.insert(e.file_name().to_string_lossy().into_owned());
        }
    }
    names
}

/// Everything as it was before the restore was asked for.
fn as_it_was(s: &Setup, before: &BTreeSet<String>) {
    assert_eq!(read(&s.root.join("accounts.json")), b"old");
    assert_eq!(read(&s.files.join("zoe@studio.example.mailcraft")), b"old");
    assert_eq!(&beside(s), before, "nothing left beside them");
    assert_eq!(pending_restore(&s.root), None);
    assert!(!s.root.join(ASIDE_MARK).exists() && !s.files.join(ASIDE_MARK).exists(), "never one to delete");
}

fn ask(s: &Setup) {
    ask_restore(&s.backup, &s.root, &s.files, 1_797_000_000, None).unwrap();
}

#[test]
fn a_restore_asked_for_is_done_at_the_next_start_and_the_folders_in_use_kept_aside() {
    for apart in [true, false] {
        let s = setup(&format!("done-{apart}"), apart);
        let before = beside(&s);
        ask(&s);
        assert_eq!(pending_restore(&s.root).map(|p| p.from), Some(s.backup.clone()));
        assert!(restore_file(&s.root).unwrap().is_file(), "recorded beside the data folder");
        // Nothing happens until the next start.
        assert_eq!(read(&s.root.join("accounts.json")), b"old");

        let done = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap();
        assert_eq!(read(&s.root.join("accounts.json")), b"new");
        assert_eq!(read(&s.files.join("zoe@studio.example.mailcraft")), b"new");
        let aside_root = s.root.with_file_name("MailCraft before restore 2026-12-14 1030");
        assert_eq!(done.aside.first(), Some(&aside_root));
        assert_eq!(read(&aside_root.join("accounts.json")), b"old", "set aside, whole");
        if apart {
            let aside_files = s.files.with_file_name("MailCraft Files before restore 2026-12-14 1030");
            assert_eq!(done.aside, [aside_root.clone(), aside_files.clone()]);
            assert_eq!(read(&aside_files.join("zoe@studio.example.mailcraft")), b"old");
        } else {
            assert_eq!(done.aside, std::slice::from_ref(&aside_root));
        }
        // This computer's own files go on: the data files are where they were, the schedule kept.
        assert_eq!(read(&s.root.join("location.json")), read(&aside_root.join("location.json")));
        assert_eq!(read(&s.root.join(SCHEDULE)), b"{\"every\":\"day\"}");
        assert_eq!(done.files, 2);
        assert_eq!(pending_restore(&s.root), None);
        let names = beside(&s);
        assert_eq!(names.len(), before.len() + done.aside.len(), "only the folders set aside are new: {names:?}");
        assert!(apply_pending_restore(&s.root, &AT, None).is_none(), "done once");
        let _ = std::fs::remove_dir_all(&s.top);
    }
}

/// Gap 20: the folders a restore set aside are offered to be deleted, and deleted when asked.
/// Nothing else is: not the folders in use, one named as one by hand, a marked folder elsewhere
/// or a link to it under such a name, nor a path that goes up.
#[test]
fn the_folders_a_restore_set_aside_can_be_deleted() {
    for apart in [true, false] {
        let s = setup(&format!("set-aside-{apart}"), apart);
        assert!(set_aside_folders(&s.root, &s.files).is_empty());
        ask(&s);
        let done = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap();
        assert_eq!(set_aside_folders(&s.root, &s.files), done.aside);

        let by_hand = s.root.with_file_name("MailCraft before restore 2020-01-01 0000");
        std::fs::create_dir_all(&by_hand).unwrap();
        let elsewhere = s.top.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join(ASIDE_MARK), b"").unwrap();
        let mut bad = vec![s.root.clone(), s.files.clone(), by_hand.clone(), elsewhere.clone(), PathBuf::from("MailCraft before restore")];
        bad.push(done.aside[0].join("..").join(done.aside[0].file_name().unwrap()));
        #[cfg(unix)]
        {
            let link = s.root.with_file_name("MailCraft before restore link");
            std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
            bad.push(link);
        }
        assert_eq!(set_aside_folders(&s.root, &s.files), done.aside, "only those");
        for b in &bad {
            assert!(matches!(delete_set_aside(&s.root, &s.files, b), Err(BackupFailure::NotSetAside(_))), "{b:?}");
        }
        assert!(by_hand.is_dir() && elsewhere.join(ASIDE_MARK).is_file());

        for a in &done.aside {
            delete_set_aside(&s.root, &s.files, a).unwrap();
            assert!(!a.exists(), "{a:?}");
        }
        assert!(set_aside_folders(&s.root, &s.files).is_empty());
        assert_eq!(read(&s.root.join("accounts.json")), b"new");
        assert_eq!(read(&s.files.join("zoe@studio.example.mailcraft")), b"new");
        let _ = std::fs::remove_dir_all(&s.top);
    }
}

/// The computer the data folder last started on goes on with it: the restored folder isn't
/// taken at the start for one that came from another computer, which turns its backup schedule
/// off, forgets its folder and starts a new set (its backups then never pruned).
#[test]
fn a_restored_folder_stays_this_computers_and_its_backup_schedule_stays_on() {
    const HERE: &str = "0123456789abcdef0123456789abcdef";
    for apart in [true, false] {
        let s = setup(&format!("computer-{apart}"), apart);
        assert!(crate::location::computer::arrived(&s.root, HERE), "the first start here");
        // Set in the window: it names no computer, and is this one's as the folder last started here.
        let folder = s.top.join("Backups").to_string_lossy().into_owned();
        let schedule = Schedule { every: Every::Day, folder: Some(folder), ..Schedule::new(&s.root) };
        write_schedule(&s.root, &schedule).unwrap();
        ask(&s);
        apply_pending_restore(&s.root, &AT, None).unwrap().unwrap();
        // What the start does next (`moved_in.rs`): a folder that came here has its schedule off.
        let came = crate::location::computer::arrived(&s.root, HERE);
        if came {
            turn_off_moved_in(&s.root, HERE);
        }
        assert!(!came, "{apart}: taken for a folder from another computer");
        assert_eq!(read_schedule(&s.root).unwrap(), schedule, "{apart}: on, in its folder and set");
        let _ = std::fs::remove_dir_all(&s.top);
    }
}

/// A start that stops at any step (a crash, a power cut) leaves the folders in use somewhere
/// they're found, never none; the next start puts them back as they were and says why.
#[test]
fn a_restore_stopped_at_any_step_is_put_back_at_the_next_start() {
    let points = [Point::Copying, Point::Copied, Point::Swapping, Point::RootAside, Point::FilesAside, Point::RootIn, Point::FilesIn, Point::Carried];
    for apart in [true, false] {
        // The data files inside the data folder go with it.
        for point in points.into_iter().filter(|p| apart || !matches!(p, Point::FilesAside | Point::FilesIn)) {
            let s = setup(&format!("crash-{apart}-{point:?}"), apart);
            let before = beside(&s);
            ask(&s);
            let stopped = apply_with(&s.root, &AT, None, &mut |p| if p == point { Then::Crash } else { Then::Go });
            assert!(matches!(stopped, Some(Err(_))), "{point:?}");
            // The data folder that was in use is still somewhere: in its place, or set aside.
            let aside_root = s.root.with_file_name("MailCraft before restore 2026-12-14 1030");
            assert!(
                read(&s.root.join("accounts.json")) == b"old" || read(&aside_root.join("accounts.json")) == b"old",
                "{apart} {point:?}: the data folder is gone"
            );
            assert!(restore_file(&s.root).unwrap().is_file(), "{point:?}: the record stays for the next start");
            let next = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap_err();
            assert!(next.stuck.is_empty(), "{point:?}: {next:?}");
            assert!(next.why.contains("stopped while it was restoring"), "{}", next.why);
            as_it_was(&s, &before);
            assert!(apply_pending_restore(&s.root, &AT, None).is_none());
            let _ = std::fs::remove_dir_all(&s.top);
        }
    }
}

/// A start that stops once the restore is done, its record not yet removed, leaves the restore
/// as it is: the next start never takes the restored folders for ones to remove.
#[test]
fn a_restore_done_but_for_its_record_is_left_done() {
    for apart in [true, false] {
        let s = setup(&format!("done-record-{apart}"), apart);
        ask(&s);
        let path = restore_file(&s.root).unwrap();
        let mut record = Vec::new();
        let done = apply_with(&s.root, &AT, None, &mut |p| {
            if p == Point::Carried {
                record = read(&path);
            }
            Then::Go
        });
        let done = done.unwrap().unwrap();
        assert!(!record.is_empty());
        for folder in [&s.root, &s.files] {
            assert!(!folder.join(MARK).exists(), "{}: no longer the restore's", folder.display());
        }
        std::fs::write(&path, &record).unwrap();
        assert!(apply_pending_restore(&s.root, &AT, None).is_none(), "nothing to undo or say");
        assert!(!path.exists());
        assert_eq!(read(&s.root.join("accounts.json")), b"new");
        assert_eq!(read(&s.files.join("zoe@studio.example.mailcraft")), b"new");
        for aside in &done.aside {
            assert!(aside.is_dir(), "{}", aside.display());
        }
        let _ = std::fs::remove_dir_all(&s.top);
    }
}

/// A start that stops as the restore's marks are being removed, one folder's gone and the
/// other's not (a crash, or a power cut that took only the first to the disk), leaves the restore
/// done: the next start removes the mark that's left and starts, rather than put back one folder
/// and leave the other, and stop at every start after.
#[test]
fn a_restore_stopped_as_its_marks_go_is_left_done() {
    for apart in [true, false] {
        let s = setup(&format!("unmarking-{apart}"), apart);
        ask(&s);
        let stopped = apply_with(&s.root, &AT, None, &mut |p| if p == Point::Carried { Then::Crash } else { Then::Go });
        assert!(matches!(stopped, Some(Err(_))));
        assert!(s.root.join(MARK).is_file());
        std::fs::remove_file(s.root.join(MARK)).unwrap();
        assert!(apply_pending_restore(&s.root, &AT, None).is_none(), "{apart}: nothing to undo or say");
        assert!(!restore_file(&s.root).unwrap().exists());
        assert_eq!(read(&s.root.join("accounts.json")), b"new");
        assert_eq!(read(&s.files.join("zoe@studio.example.mailcraft")), b"new");
        for folder in [&s.root, &s.files] {
            assert!(!folder.join(MARK).exists(), "{}: no longer the restore's", folder.display());
        }
        let aside_root = s.root.with_file_name("MailCraft before restore 2026-12-14 1030");
        assert_eq!(read(&aside_root.join("accounts.json")), b"old");
        if apart {
            let aside_files = s.files.with_file_name("MailCraft Files before restore 2026-12-14 1030");
            assert_eq!(read(&aside_files.join("zoe@studio.example.mailcraft")), b"old");
        }
        assert!(apply_pending_restore(&s.root, &AT, None).is_none());
        let _ = std::fs::remove_dir_all(&s.top);
    }
}

/// A restore that fails at any step (a full disk, a folder that can't be renamed) is put back at
/// once, and says why.
#[test]
fn a_restore_that_fails_at_any_step_is_put_back_at_once() {
    let points = [Point::Copying, Point::Copied, Point::RootAside, Point::FilesAside, Point::RootIn, Point::FilesIn, Point::Carried];
    for apart in [true, false] {
        for point in points.into_iter().filter(|p| apart || !matches!(p, Point::FilesAside | Point::FilesIn)) {
            let s = setup(&format!("fail-{apart}-{point:?}"), apart);
            let before = beside(&s);
            ask(&s);
            let failed = apply_with(&s.root, &AT, None, &mut |p| if p == point { Then::Fail } else { Then::Go }).unwrap().unwrap_err();
            assert!(failed.stuck.is_empty(), "{point:?}: {failed:?}");
            assert_eq!(failed.from, s.backup);
            as_it_was(&s, &before);
            assert!(apply_pending_restore(&s.root, &AT, None).is_none());
            let _ = std::fs::remove_dir_all(&s.top);
        }
    }
}

/// Checked when it's asked for, as `mailcraft-cli restore` checks it, and again at the start: a
/// folder that isn't a backup, one inside the folders it would replace, and one changed since
/// are refused, and nothing is changed.
#[test]
fn a_restore_is_checked_when_asked_for_and_again_at_the_start() {
    let s = setup("checked", true);
    let before = beside(&s);
    let not_one = s.top.join("Documents");
    assert!(matches!(ask_restore(&not_one, &s.root, &s.files, 0, None), Err(BackupFailure::NotABackup { .. })));
    let inside = s.root.join("old backup");
    std::fs::rename(&s.backup, &inside).unwrap();
    assert!(matches!(ask_restore(&inside, &s.root, &s.files, 0, None), Err(BackupFailure::RestoreFromInside)));
    std::fs::rename(&inside, &s.backup).unwrap();
    assert!(ask_restore(Path::new("relative/backup"), &s.root, &s.files, 0, None).is_err());
    assert_eq!(pending_restore(&s.root), None);
    assert_eq!(beside(&s), before, "nothing recorded");

    // Changed since it was asked for (a file of it cut short): nothing is changed at the start.
    ask(&s);
    std::fs::write(s.backup.join("settings").join("accounts.json"), b"n").unwrap();
    let refused = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap_err();
    assert!(refused.why.contains("isn't as it was saved"), "{}", refused.why);
    as_it_was(&s, &before);
    // Its drive not there at the start: the same.
    std::fs::write(s.backup.join("settings").join("accounts.json"), b"new").unwrap();
    ask(&s);
    std::fs::remove_dir_all(&s.backup).unwrap();
    assert!(apply_pending_restore(&s.root, &AT, None).unwrap().is_err());
    as_it_was(&s, &before);
    let _ = std::fs::remove_dir_all(&s.top);
}

/// Another program with the folders open (`mailcraft-cli` syncing, an agent's MCP server, a
/// store on the folder layout) would go on writing into the folder set aside: the restore waits,
/// nothing is changed, and it's done at a start once they're closed.
#[test]
fn a_restore_waits_while_another_program_has_the_folders_open() {
    let s = setup("open-elsewhere", true);
    let before = beside(&s);
    ask(&s);
    let busy = s.files.join("busy@studio.example.mailcraft");
    let db = redb::Database::create(&busy).unwrap();
    let waits = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap_err();
    assert!(waits.why.contains("open in another program") && waits.stuck.is_empty(), "{waits:?}");
    assert_eq!(read(&s.root.join("accounts.json")), b"old");
    assert_eq!(pending_restore(&s.root).map(|p| p.from), Some(s.backup.clone()), "still asked for");
    drop(db);

    let lease = crate::leases::folders(&s.root);
    std::fs::create_dir_all(lease.parent().unwrap()).unwrap();
    let held = std::fs::File::create(&lease).unwrap();
    held.lock_shared().unwrap();
    let waits = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap_err();
    assert!(waits.why.contains("open in another program"), "{waits:?}");
    assert_eq!(read(&s.root.join("accounts.json")), b"old");
    drop(held);

    apply_pending_restore(&s.root, &AT, None).unwrap().unwrap();
    assert_eq!(read(&s.root.join("accounts.json")), b"new");
    assert_eq!(beside(&s).len(), before.len() + 2, "only the folders set aside are new");
    let _ = std::fs::remove_dir_all(&s.top);
}

#[test]
fn a_restore_asked_for_can_be_called_off_before_the_start() {
    let s = setup("cancel", true);
    let before = beside(&s);
    assert!(!cancel_restore(&s.root).unwrap(), "none asked for");
    ask(&s);
    assert!(cancel_restore(&s.root).unwrap());
    assert_eq!(pending_restore(&s.root), None);
    assert!(apply_pending_restore(&s.root, &AT, None).is_none());
    as_it_was(&s, &before);
    let _ = std::fs::remove_dir_all(&s.top);
}

/// The file beside the data folder is read as hostile: one naming any folder but those a
/// restore makes beside the two, or another data folder, is set aside and nothing in it acted
/// on; a damaged one too.
#[test]
fn a_restores_record_never_leads_anything_else_to_be_removed() {
    let s = setup("hostile", true);
    let path = restore_file(&s.root).unwrap();
    let precious = s.root.with_file_name("Precious");
    std::fs::create_dir_all(&precious).unwrap();
    std::fs::write(precious.join("keep.txt"), b"mine").unwrap();
    let record = |staged: &Path, aside: Option<&Path>, root: &Path| {
        json!({
            "format": "mailcraft-restore-v1", "from": s.backup, "root": root, "files": s.files, "asked": 0,
            "step": "swapping", "stagedRoot": staged, "asideRoot": aside,
        })
        .to_string()
    };
    let staged = s.root.with_file_name("MailCraft restoring");
    for text in [
        record(&precious, None, &s.root),
        record(&staged, Some(&precious), &s.root),
        record(&staged, Some(&s.top.join("elsewhere").join("MailCraft before restore x")), &s.root),
        record(&staged, None, &s.top.join("another")),
        "{not json".to_string(),
    ] {
        std::fs::write(&path, &text).unwrap();
        let refused = apply_pending_restore(&s.root, &AT, None).unwrap().unwrap_err();
        assert!(refused.why.contains("record"), "{}", refused.why);
        assert_eq!(read(&precious.join("keep.txt")), b"mine", "{text}");
        assert_eq!(read(&s.root.join("accounts.json")), b"old", "{text}");
        assert!(!path.exists() && path.with_extension("json.damaged").exists(), "set aside");
        assert_eq!(pending_restore(&s.root), None);
    }
    let _ = std::fs::remove_dir_all(&s.top);
}

/// What the fuzz target checks of the record, on records a restore writes and ones it doesn't.
#[test]
fn a_restores_record_is_what_the_fuzz_target_checks() {
    let good = json!({
        "format": "mailcraft-restore-v1", "from": "/Volumes/Backups/b", "root": "/data/MailCraft", "files": "/docs/MailCraft Files",
        "asked": 1, "step": "swapping", "stagedRoot": "/data/MailCraft restoring", "stagedFiles": "/docs/MailCraft Files restoring (2)",
        "asideRoot": "/data/MailCraft before restore 2026-12-14 1030", "asideFiles": "/docs/MailCraft Files before restore 2026-12-14 1030",
    });
    assert!(fuzz_restore_record(good.to_string().as_bytes()));
    assert!(fuzz_restore_record(b"{}"));
    assert!(fuzz_restore_record(b"\xff"));
    let mut bad = good.clone();
    bad["stagedRoot"] = json!("/data/MailCraft");
    assert!(fuzz_restore_record(bad.to_string().as_bytes()), "refused, so nothing is taken from it");
}
