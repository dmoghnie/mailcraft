//! Backups locked with a password: what's in them can't be read without it, they restore with
//! it, a wrong one is said to be wrong, and any change to them (a chunk changed, cut short,
//! moved or added, the list or `backup.json` changed) is refused before or as it's restored.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::manifest::read_manifest;
use super::stream::{open_all, seal_all};
use super::*;

const SECRET: &[u8] = b"Subject: the studio's plans\r\n\r\nzoe@studio.example";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-locked-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn password() -> Password {
    Password::new("correct horse battery staple")
}

/// A data folder with settings and a data file of `size` bytes holding [`SECRET`].
fn data(top: &Path, size: usize) -> (PathBuf, PathBuf) {
    let (root, files) = (top.join("data"), top.join("files"));
    std::fs::create_dir_all(root.join("plugins")).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(root.join("accounts.json"), SECRET).unwrap();
    std::fs::write(root.join("plugins").join("empty.json"), b"").unwrap();
    let mut file = SECRET.to_vec();
    file.resize(size, b'x');
    std::fs::write(files.join("zoe@studio.example.mailcraft"), &file).unwrap();
    (root, files)
}

/// Every file under `dir`, with its bytes.
fn all_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(all_files(&path));
        } else {
            found.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    found
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The locked file holding the data file, as its place in the list.
fn data_file_in(backup: &Path) -> PathBuf {
    locked_file_of(backup, "files/zoe@studio.example.mailcraft")
}

/// The locked file holding `listed` (its path in the list), as its place in the list.
fn locked_file_of(backup: &Path, listed: &str) -> PathBuf {
    let lock_of = |to: &Path| {
        let listed = read_manifest(to).unwrap();
        let (params, header) = listed.locked.unwrap();
        Lock::open(&header, &params, &password()).unwrap()
    };
    let lock = lock_of(backup);
    let mut list = Vec::new();
    open_all(&lock, Sealed::List, CHUNK, &std::fs::read(backup.join(LOCKED).join(LIST)).unwrap(), &mut list).unwrap();
    let list: Value = serde_json::from_slice(&list).unwrap();
    let place = list["files"].as_array().unwrap().iter().position(|f| f["path"] == listed).unwrap();
    backup.join(LOCKED).join(place.to_string())
}

#[test]
fn a_locked_backup_holds_nothing_readable_and_restores_with_its_password() {
    let top = scratch("round-trip");
    let (root, files) = data(&top, 2 * CHUNK + 5);
    let to = top.join("backup");
    let backed = back_up(&root, &files, &to, &[], Some(&password())).unwrap();
    assert_eq!(backed.entries.len(), 3);
    // Neither the mail, nor an address, nor a file's name is anywhere in it.
    let stored = all_files(&to);
    for (path, bytes) in &stored {
        for said in [&b"studio"[..], b"accounts.json", b"plugins", b"mailcraft\""] {
            assert!(!contains(bytes, said), "{} says {}", path.display(), String::from_utf8_lossy(said));
        }
    }
    let header: Value = serde_json::from_slice(&std::fs::read(to.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(header["format"], LOCKED_FORMAT);
    assert_eq!(header["lock"]["kdf"], "argon2id");
    assert!(header.get("files").is_none());
    assert!(backup_locked(&to));
    // Without its password, with another, or an empty one: refused, and nothing written.
    let (root2, files2) = (top.join("restored"), top.join("restored files"));
    assert!(matches!(bring_back(&to, &root2, &files2, None), Err(BackupFailure::Locked)));
    assert!(matches!(bring_back(&to, &root2, &files2, Some(&Password::new("Correct horse battery staple"))), Err(BackupFailure::WrongPassword)));
    assert!(matches!(bring_back(&to, &root2, &files2, Some(&Password::new(""))), Err(BackupFailure::Locked)));
    assert!(!root2.exists() && !files2.exists(), "nothing written");
    // With it: everything as it was, an empty file too.
    let brought = bring_back(&to, &root2, &files2, Some(&password())).unwrap();
    assert_eq!(brought.files, 3);
    assert_eq!(std::fs::read(root2.join("accounts.json")).unwrap(), SECRET);
    assert_eq!(std::fs::read(root2.join("plugins").join("empty.json")).unwrap(), b"");
    assert_eq!(
        std::fs::read(files2.join("zoe@studio.example.mailcraft")).unwrap(),
        std::fs::read(files.join("zoe@studio.example.mailcraft")).unwrap()
    );
    // A plain backup still restores as before, a password given or not.
    let plain = top.join("plain");
    back_up(&root, &files, &plain, &[], None).unwrap();
    assert!(!backup_locked(&plain));
    assert_eq!(bring_back(&plain, &top.join("r3"), &top.join("f3"), Some(&password())).unwrap().files, 3);
    // Locking with an empty password isn't done.
    assert!(matches!(back_up(&root, &files, &top.join("empty"), &[], Some(&Password::new(""))), Err(BackupFailure::NoPassword)));
    assert!(!top.join("empty").exists());
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_locked_file_cut_short_or_changed_is_refused_and_nothing_is_left_restored() {
    let top = scratch("tampered");
    let (root, files) = data(&top, CHUNK + 100);
    let to = top.join("backup");
    back_up(&root, &files, &to, &[], Some(&password())).unwrap();
    let file = data_file_in(&to);
    let whole = std::fs::read(&file).unwrap();
    let (root2, files2) = (top.join("restored"), top.join("restored files"));
    // Cut short by a chunk, or by a byte: refused as it's checked, before anything is written.
    for cut in [whole.len() - 116, whole.len() - 1] {
        std::fs::write(&file, &whole[..cut]).unwrap();
        assert!(matches!(check_backup(&to, Some(&password())), Err(BackupFailure::Changed(p)) if p == "files/zoe@studio.example.mailcraft"));
    }
    // A byte changed in its first chunk or its last: refused as it's opened, and what was
    // brought before it taken away.
    for at in [10, whole.len() - 3] {
        let mut changed = whole.clone();
        changed[at] ^= 1;
        std::fs::write(&file, &changed).unwrap();
        assert!(check_backup(&to, Some(&password())).is_ok(), "the same size");
        assert!(matches!(bring_back(&to, &root2, &files2, Some(&password())), Err(BackupFailure::Changed(_))));
        for dir in [&root2, &files2] {
            assert!(std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none()), "{} left empty", dir.display());
        }
    }
    let _ = std::fs::remove_dir_all(&top);
}

/// Two locked files of one size swapped: each passes the size check, and each is bound to its
/// own place in the list, so the first opened is refused and nothing is left restored.
#[test]
fn two_locked_files_of_one_size_swapped_are_refused() {
    let top = scratch("swapped");
    let (root, files) = data(&top, 64);
    std::fs::write(root.join("first.json"), b"{\"said\":\"one\"}").unwrap();
    std::fs::write(root.join("second.json"), b"{\"said\":\"two\"}").unwrap();
    let to = top.join("backup");
    back_up(&root, &files, &to, &[], Some(&password())).unwrap();
    let (first, second) = (locked_file_of(&to, "settings/first.json"), locked_file_of(&to, "settings/second.json"));
    let (first_bytes, second_bytes) = (std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap());
    assert_eq!(first_bytes.len(), second_bytes.len());
    std::fs::write(&first, &second_bytes).unwrap();
    std::fs::write(&second, &first_bytes).unwrap();
    assert!(check_backup(&to, Some(&password())).is_ok(), "the same sizes");
    let (root2, files2) = (top.join("restored"), top.join("restored files"));
    let swapped = bring_back(&to, &root2, &files2, Some(&password()));
    assert!(matches!(&swapped, Err(BackupFailure::Changed(p)) if p.starts_with("settings/")), "{swapped:?}");
    for dir in [&root2, &files2] {
        assert!(std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none()), "{} left empty", dir.display());
    }
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_changed_list_or_backup_json_is_refused() {
    let top = scratch("list");
    let (root, files) = data(&top, 64);
    let to = top.join("backup");
    back_up(&root, &files, &to, &[], Some(&password())).unwrap();
    let (root2, files2) = (top.join("restored"), top.join("restored files"));
    // The sealed list changed, or cut short.
    let list = to.join(LOCKED).join(LIST);
    let sealed = std::fs::read(&list).unwrap();
    let mut changed = sealed.clone();
    changed[20] ^= 0x40;
    for bad in [changed, sealed[..sealed.len() - 1].to_vec()] {
        std::fs::write(&list, &bad).unwrap();
        assert!(matches!(check_backup(&to, Some(&password())), Err(BackupFailure::Damaged(_))));
    }
    std::fs::write(&list, &sealed).unwrap();
    // `backup.json` changed where the password doesn't come in (when it was made, its set):
    // every chunk is bound to it as it was written.
    let header = std::fs::read_to_string(to.join(MANIFEST)).unwrap();
    let mut value: Value = serde_json::from_str(&header).unwrap();
    value["made"] = Value::from(1u64);
    std::fs::write(to.join(MANIFEST), value.to_string()).unwrap();
    assert!(matches!(check_backup(&to, Some(&password())), Err(BackupFailure::Damaged(_))));
    // Its key's costs or its check changed: the password no longer opens it.
    let mut value: Value = serde_json::from_str(&header).unwrap();
    value["lock"]["passes"] = Value::from(2u64);
    std::fs::write(to.join(MANIFEST), value.to_string()).unwrap();
    assert!(matches!(check_backup(&to, Some(&password())), Err(BackupFailure::WrongPassword)));
    // Costs past what's taken, or another kind of key: not one MailCraft reads.
    for (field, v) in [("memory", Value::from(1u64 << 30)), ("passes", Value::from(1000u64)), ("kdf", Value::from("scrypt"))] {
        let mut value: Value = serde_json::from_str(&header).unwrap();
        value["lock"][field] = v;
        std::fs::write(to.join(MANIFEST), value.to_string()).unwrap();
        assert!(matches!(check_backup(&to, Some(&password())), Err(BackupFailure::Damaged(_))), "{field}");
    }
    std::fs::write(to.join(MANIFEST), &header).unwrap();
    assert_eq!(bring_back(&to, &root2, &files2, Some(&password())).unwrap().files, 3);
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_sealed_stream_refuses_any_chunk_changed_moved_cut_or_added() {
    let lock = Lock::with_key(&[9; KEY], b"{}").unwrap();
    let plain: Vec<u8> = (0..100u8).collect();
    let sealed = seal_all(&lock, Sealed::File(0), 16, &plain).unwrap();
    assert_eq!(Some(sealed.len() as u64), sealed_len(100, 16));
    let mut back = Vec::new();
    open_all(&lock, Sealed::File(0), 16, &sealed, &mut back).unwrap();
    assert_eq!(back, plain);
    let refused = |bytes: &[u8], what: Sealed| open_all(&lock, what, 16, bytes, &mut Vec::new()).is_err();
    // Cut at a chunk's end: the one before isn't the last.
    let one = 16 + 16;
    assert!(refused(&sealed[..7 + one], Sealed::File(0)));
    assert!(refused(&sealed[..7 + 6 * one], Sealed::File(0)), "every full chunk, the last cut off");
    assert!(refused(&sealed[..5], Sealed::File(0)));
    // Two chunks swapped.
    let mut swapped = sealed.clone();
    let (a, b) = (7..7 + one, 7 + one..7 + 2 * one);
    let first = sealed[a.clone()].to_vec();
    swapped.splice(a, sealed[b.clone()].iter().copied());
    swapped.splice(b, first);
    assert!(refused(&swapped, Sealed::File(0)));
    // More after the last, or read as another file, the list, or under another `backup.json`.
    let mut longer = sealed.clone();
    longer.extend_from_slice(&sealed[7..7 + one]);
    assert!(refused(&longer, Sealed::File(0)));
    assert!(refused(&sealed, Sealed::File(1)));
    assert!(refused(&sealed, Sealed::List));
    let other = Lock::with_key(&[9; KEY], b"{ }").unwrap();
    assert!(open_all(&other, Sealed::File(0), 16, &sealed, &mut Vec::new()).is_err());
    // Exactly full chunks, and nothing at all, round trip.
    for len in [0usize, 16, 64] {
        let sealed = seal_all(&lock, Sealed::List, 16, &plain[..len]).unwrap();
        assert_eq!(Some(sealed.len() as u64), sealed_len(len as u64, 16));
        let mut back = Vec::new();
        open_all(&lock, Sealed::List, 16, &sealed, &mut back).unwrap();
        assert_eq!(back, &plain[..len]);
    }
    // Two files sealed alike never share a nonce prefix.
    assert_ne!(seal_all(&lock, Sealed::List, 16, b"a").unwrap()[..7], seal_all(&lock, Sealed::List, 16, b"a").unwrap()[..7]);
    assert!(fuzz_locked(b"anything at all"));
    assert!(fuzz_locked(b""));
}

#[test]
fn locked_dated_backups_are_kept_and_pruned_as_plain_ones_are() {
    let top = scratch("dated");
    let (root, files) = data(&top, 64);
    let parent = top.join("Backups");
    std::fs::create_dir_all(&parent).unwrap();
    let pw = password();
    let make = |name: &str| {
        let dated =
            Dated { root: &root, files: &files, parent: &parent, name, keep: 1, set: "4f1c2a", scheduled: true, leave_out: &[], password: Some(&pw) };
        back_up_into(&dated, None, &mut |_| true).unwrap()
    };
    let first = make("MailCraft backup 2026-12-08 0300");
    let listed = read_manifest(&first.path).unwrap();
    assert_eq!(listed.set.as_deref(), Some("4f1c2a"), "the set is said, for keeping the newest few");
    let second = make("MailCraft backup 2026-12-09 0300");
    assert_eq!(second.pruned, std::slice::from_ref(&first.path));
    assert!(!first.path.exists(), "removed whole: {:?}", second.left);
    // Something no backup made, in its locked folder: left, with the backup.
    std::fs::write(second.path.join(LOCKED).join("mine.txt"), b"x").unwrap();
    let third = make("MailCraft backup 2026-12-10 0300");
    assert_eq!(third.left, std::slice::from_ref(&second.path));
    assert!(second.path.join(LOCKED).join("mine.txt").exists());
    assert!(!second.path.join(LOCKED).join(LIST).exists());
    assert_eq!(bring_back(&third.path, &top.join("r"), &top.join("f"), Some(&pw)).unwrap().files, 3);
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn an_open_store_s_data_files_go_into_a_locked_backup_and_restore() {
    use mailcraft_model::{AccountConfig, MessageKey};
    let top = scratch("store");
    let (root, files) = (top.join("app"), top.join("Files"));
    let store = crate::Store::open_packed(&root, &files).unwrap();
    store.save_accounts(&[AccountConfig { id: "a1".into(), email: "zoe@studio.example".into(), ..Default::default() }]).unwrap();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
    store.write_body(&key, b"Subject: hi\r\n\r\nhello").unwrap();
    let to = top.join("backup");
    let pw = password();
    back_up_with(&root, &files, &to, &[], Some(&store), Some(&pw), &mut |_| true).unwrap();
    // The copy made beside the data file to seal is gone.
    let left: Vec<_> = std::fs::read_dir(&files).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.iter().all(|n| !n.to_string_lossy().ends_with(".partial")), "{left:?}");
    drop(store);
    let (root2, files2) = (top.join("restored"), top.join("Restored Files"));
    bring_back(&to, &root2, &files2, Some(&pw)).unwrap();
    let restored = crate::Store::open_packed(&root2, &files2).unwrap();
    assert_eq!(restored.read_body(&key).as_deref(), Some(&b"Subject: hi\r\n\r\nhello"[..]));
    let _ = std::fs::remove_dir_all(&top);
}

/// The unsealed copy a locked backup makes beside a data file, left when MailCraft ended as it
/// sealed: removed as the data files open next, whether its account is still there or not;
/// nothing else in the folder is.
#[test]
fn a_copy_left_by_a_locked_backup_that_didn_t_end_is_removed_as_the_data_files_open() {
    use mailcraft_model::AccountConfig;
    let top = scratch("left-copy");
    let (root, files) = (top.join("app"), top.join("Files"));
    let store = crate::Store::open_packed(&root, &files).unwrap();
    store.save_accounts(&[AccountConfig { id: "a1".into(), email: "zoe@studio.example".into(), ..Default::default() }]).unwrap();
    drop(store);
    let left = ["zoe@studio.example.mailcraft", "gone@studio.example.MailCraft"].map(|n| files.join(format!(".{n}.locking.partial")));
    let kept = [files.join(".notes.locking.partial"), files.join("mine.txt")];
    for path in left.iter().chain(&kept) {
        std::fs::write(path, SECRET).unwrap();
    }
    // As the window opens them; `mailcraft-cli` opens none, so never removes one being sealed.
    let store = crate::Store::packed(&root, &files).unwrap();
    store.open_data_files().unwrap();
    for path in &left {
        assert!(!path.exists(), "{} left", path.display());
    }
    for path in &kept {
        assert!(path.exists(), "{} removed", path.display());
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_locked_backup_asked_to_be_restored_needs_its_password_then_and_at_the_start() {
    use mailcraft_model::dates::Civil;
    const AT: Civil = Civil { year: 2026, month: 12, day: 14, hour: 10, minute: 30, weekday: 0 };
    let top = scratch("pending");
    let (other_root, other_files) = data(&top, 64);
    let backup = top.join("Backups").join("b");
    back_up(&other_root, &other_files, &backup, &[], Some(&password())).unwrap();
    let (root, files) = (top.join("MailCraft"), top.join("MailCraft Files"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(root.join("accounts.json"), b"old").unwrap();
    assert!(matches!(ask_restore(&backup, &root, &files, 0, None), Err(BackupFailure::Locked)));
    assert!(matches!(ask_restore(&backup, &root, &files, 0, Some(&Password::new("wrong"))), Err(BackupFailure::WrongPassword)));
    assert_eq!(pending_restore(&root), None);
    ask_restore(&backup, &root, &files, 0, Some(&password())).unwrap();
    let pending = pending_restore(&root).unwrap();
    assert!(pending.locked);
    // The record beside the data folder says it's locked, never the password.
    let record = std::fs::read(restore_file(&root).unwrap()).unwrap();
    assert!(!contains(&record, password().text().as_bytes()));
    // At the start without it: not restored, everything as it was.
    let not = apply_pending_restore(&root, &AT, None).unwrap().unwrap_err();
    assert!(not.why.contains("password"), "{}", not.why);
    assert!(not.stuck.is_empty());
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), b"old");
    // Asked again, and given it at the start: restored.
    ask_restore(&backup, &root, &files, 0, Some(&password())).unwrap();
    let done = apply_pending_restore(&root, &AT, Some(&password())).unwrap().unwrap();
    assert_eq!(done.files, 3);
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), SECRET);
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_password_is_never_shown() {
    assert_eq!(format!("{:?}", password()), "Password(<redacted>)");
    assert_eq!(format!("{:?}", Password::default()), "Password(<empty>)");
}
