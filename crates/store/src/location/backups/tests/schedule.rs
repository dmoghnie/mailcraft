//! The backup schedule kept in the data folder: read back as written, set aside when damaged,
//! never in a backup, none for a cache in memory, and turned off in a folder from elsewhere.

use serde_json::json;

use super::*;
use crate::Store;
use crate::location::computer::arrived;

/// This computer's id, and another's.
const HERE: &str = "0123456789abcdef0123456789abcdef";
const THERE: &str = "fedcba9876543210fedcba9876543210";

fn on() -> Schedule {
    Schedule {
        every: Every::Week,
        keep: 5,
        folder: Some(std::env::temp_dir().join("Backups").to_string_lossy().into_owned()),
        set: "0123456789abcdef0123456789abcdef".into(),
        computer: Some(THERE.into()),
        last_ok: Some(LastBackup { at: 1_765_250_000, name: "MailCraft backup 2026-12-09 0300 (2)".into(), files: 12, bytes: 4096 }),
        last_try: Some(1_765_250_000),
        last_failure: None,
        locked: true,
    }
}

#[test]
fn a_schedule_reads_back_as_it_was_written() {
    let root = scratch("schedule-round");
    let schedule = on();
    write_schedule(&root, &schedule).unwrap();
    assert_eq!(read_schedule(&root).unwrap(), schedule);
    assert!(fuzz_schedule(&std::fs::read(root.join(SCHEDULE)).unwrap()));
    let _ = std::fs::remove_dir_all(&root);
}

/// None kept: off, keeping the default, with a set that's new until it's written; the set kept
/// is the same every time after.
#[test]
fn a_data_folder_with_no_schedule_has_one_that_is_off_and_keeps_its_set_once_written() {
    let root = scratch("schedule-none");
    let first = read_schedule(&root).unwrap();
    assert_eq!((first.every, first.keep, first.folder.as_deref(), first.last_ok.as_ref()), (Every::Off, KEEP_DEFAULT, None, None));
    assert!(!root.join(SCHEDULE).exists(), "reading writes nothing");
    assert_ne!(read_schedule(&root).unwrap().set, first.set, "a set never written is new each time");
    let set = kept_set(&root, HERE).unwrap();
    assert_eq!(set.len(), 32);
    assert_eq!(kept_set(&root, HERE).unwrap(), set);
    assert_eq!(read_schedule(&root).unwrap().set, set);
    let _ = std::fs::remove_dir_all(&root);
}

/// A file that isn't a schedule is set aside, as it was, and an older one set aside goes; a
/// folder of that name is left where it is. Either way a schedule that's off is read.
#[test]
fn a_damaged_schedule_is_set_aside_and_one_that_is_off_takes_its_place() {
    let root = scratch("schedule-damaged");
    let aside = root.join(format!("{SCHEDULE}.damaged"));
    let too_long = format!("{{\"set\":\"abc\",\"pad\":\"{}\"}}", "x".repeat(70 << 10));
    let no_set = json!({"every": "day", "keep": 3}).to_string();
    let not_plain = json!({"every": "day", "set": "../x"}).to_string();
    for damaged in ["", "{\"every\":", "[]", "null", no_set.as_str(), not_plain.as_str(), too_long.as_str()] {
        std::fs::write(root.join(SCHEDULE), damaged).unwrap();
        let read = read_schedule(&root).unwrap();
        assert_eq!(read.every, Every::Off, "{damaged:.40}");
        assert!(!root.join(SCHEDULE).exists(), "{damaged:.40}");
        assert_eq!(std::fs::read(&aside).unwrap(), damaged.as_bytes(), "set aside as it was");
    }
    std::fs::create_dir(root.join(SCHEDULE)).unwrap();
    assert_eq!(read_schedule(&root).unwrap().every, Every::Off);
    assert!(root.join(SCHEDULE).is_dir(), "a folder is never moved");
    let _ = std::fs::remove_dir_all(&root);
}

/// A field that can't be read is unset, and the rest is kept: what a later MailCraft writes
/// loses nothing else.
#[test]
fn a_field_that_cant_be_read_is_unset_and_the_rest_kept() {
    let set = "4f1c2a";
    let read = |value: serde_json::Value| Schedule::parse(value.to_string().as_bytes()).unwrap();
    let s = read(json!({"set": set, "every": "hourly", "keep": 0, "folder": "relative/folder", "last_try": "soon", "future": [1]}));
    assert_eq!((s.every, s.keep, s.folder, s.last_try), (Every::Off, 1, None, None));
    assert_eq!(read(json!({"set": set, "keep": 99})).keep, KEEP_MAX);
    assert_eq!(read(json!({"set": set, "keep": -3})).keep, KEEP_DEFAULT);
    let folder = std::env::temp_dir().to_string_lossy().into_owned();
    let s = read(json!({"set": set, "every": "day", "folder": folder, "last_ok": {"at": 5, "name": "not a backup", "files": 1}}));
    assert_eq!((s.every, s.folder.as_deref(), s.last_ok), (Every::Day, Some(folder.as_str()), None));
    let s = read(json!({"set": set, "last_ok": {"at": 5, "name": "MailCraft backup 2026-12-09 0300", "bytes": "many"}}));
    assert_eq!(s.last_ok, Some(LastBackup { at: 5, name: "MailCraft backup 2026-12-09 0300".into(), files: 0, bytes: 0 }));
    assert!(read(json!({"set": set, "last_ok": {"name": "MailCraft backup 2026-12-09 0300"}})).last_ok.is_none(), "no time");
}

/// The schedule names this computer's folder and set: a backup never carries it, so a restore
/// elsewhere never backs up into a folder that isn't there, or prunes another computer's.
#[test]
fn the_schedule_is_never_in_a_backup() {
    let top = scratch("schedule-left-out");
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(&files).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("accounts.json"), b"[]").unwrap();
    write_schedule(&root, &on()).unwrap();
    let to = top.join("backup");
    back_up(&root, &files, &to, &[], None).unwrap();
    let paths = listed(&to);
    assert!(paths.contains(&"settings/accounts.json".to_string()), "{paths:?}");
    assert!(!paths.iter().any(|p| p.ends_with(SCHEDULE)), "{paths:?}");
    let _ = std::fs::remove_dir_all(&top);
}

/// A cache in memory (the browser's, the phones', tests') has no schedule, and keeps none; one
/// on disk keeps it in its data folder.
#[test]
fn only_a_cache_on_disk_has_a_schedule() {
    for memory in [Store::memory(), Store::failing()] {
        assert!(memory.backup_schedule().unwrap().is_none());
        assert!(memory.save_backup_schedule(&on()).is_err());
    }
    let root = scratch("schedule-store");
    let store = Store::open(&root).unwrap();
    assert_eq!(store.backup_schedule().unwrap().map(|s| s.every), Some(Every::Off));
    let schedule = on();
    store.save_backup_schedule(&schedule).unwrap();
    assert_eq!(store.backup_schedule().unwrap(), Some(schedule.clone()));
    assert_eq!(read_schedule(&root).unwrap(), schedule);
    drop(store);
    let _ = std::fs::remove_dir_all(&root);
}

/// A data folder from another computer: a schedule there is turned off, with a new set of this
/// computer's, and forgets that computer's folder, how its backups went and that they were
/// locked; how many to keep stays. Said once. One `mailcraft-cli` already made this computer's is kept.
#[test]
fn a_schedule_from_another_computer_is_turned_off_once() {
    let root = scratch("schedule-moved");
    assert!(!turn_off_moved_in(&root, HERE), "none to turn off");
    assert!(!root.join(SCHEDULE).exists(), "and none made");
    let was = on();
    write_schedule(&root, &was).unwrap();
    assert!(turn_off_moved_in(&root, HERE));
    let now = read_schedule(&root).unwrap();
    assert_eq!((now.every, now.keep, now.folder.as_deref(), now.last_ok.as_ref(), now.last_try), (Every::Off, was.keep, None, None, None));
    assert!(!now.locked, "this keychain hasn't that computer's password");
    assert_ne!(now.set, was.set, "never this computer's backups taken for that one's");
    assert_eq!(now.computer.as_deref(), Some(HERE));
    assert!(!turn_off_moved_in(&root, HERE), "off already: nothing to say");
    assert_eq!(read_schedule(&root).unwrap(), now);

    let mine = Schedule { computer: Some(HERE.into()), ..on() };
    write_schedule(&root, &mine).unwrap();
    assert!(!turn_off_moved_in(&root, HERE), "this computer's own");
    assert_eq!(read_schedule(&root).unwrap(), mine, "kept as it was");
    let _ = std::fs::remove_dir_all(&root);
}

/// The set `mailcraft-cli backup --into` makes its backups of is the computer's it runs on: a
/// data folder copied to another computer, where the window never started on it, starts a set
/// of that computer's (off, keeping how many to keep), so neither computer prunes the other's
/// backups in a folder they share. A schedule that names no computer (the window's) is the
/// computer's the folder last started on.
#[test]
fn a_set_is_only_ever_the_computers_it_was_made_on() {
    let root = scratch("schedule-computers");
    let here = kept_set(&root, HERE).unwrap();
    assert_eq!(kept_set(&root, HERE).unwrap(), here);
    let there = kept_set(&root, THERE).unwrap();
    assert_ne!(there, here, "copied to another computer");
    assert_eq!(kept_set(&root, THERE).unwrap(), there);
    let back = kept_set(&root, HERE).unwrap();
    assert!(back != there && back != here, "and back: a set of its own again");

    write_schedule(&root, &Schedule { keep: 3, ..on() }).unwrap();
    let set = kept_set(&root, HERE).unwrap();
    let now = read_schedule(&root).unwrap();
    assert_eq!((now.every, now.keep, now.folder, now.computer.as_deref()), (Every::Off, 3, None, Some(HERE)));
    assert_eq!(now.set, set);
    let mine = Schedule { computer: Some(HERE.into()), ..on() };
    write_schedule(&root, &mine).unwrap();
    assert_eq!(kept_set(&root, HERE).unwrap(), mine.set, "this computer's own");
    assert_eq!(read_schedule(&root).unwrap(), mine, "left as it was, on");

    let unnamed = Schedule { computer: None, ..on() };
    write_schedule(&root, &unnamed).unwrap();
    arrived(&root, HERE);
    assert_eq!(kept_set(&root, HERE).unwrap(), unnamed.set, "the window's, on the computer it last started on");
    assert_eq!(read_schedule(&root).unwrap(), unnamed);
    assert_ne!(kept_set(&root, THERE).unwrap(), unnamed.set, "the window last started on another computer");
    let _ = std::fs::remove_dir_all(&root);
}
