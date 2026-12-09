//! A data file copied for a backup as it was at one moment, never had to itself: what's written
//! while its batches are copied is in the copy, what's written after its moment isn't, a read
//! from the window at the end isn't refused, and the copy opens whole and still the account's.
//! Every way it doesn't end with a copy leaves no file; a compaction's copy and a backup's of the
//! same account aren't made at once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use redb::{ReadableDatabase, ReadableTable};

use super::compact::{damaged, read_back};
use super::*;
use crate::Snapshot;
use crate::packed::owner::owner_of;
use crate::packed::snapshot::JOURNAL_MAX;
use crate::packed::{FILES, lock, read_file};

/// How long a test waits for another thread before it gives up.
const WAIT: Duration = Duration::from_secs(60);

/// A data store at `t` whose account `a1` keeps 24 messages of 1 MiB that don't compress: its
/// copy takes several batches.
fn with_mail(t: &Path) -> (Store, Vec<MessageKey>) {
    let s = packed_store(t);
    let keys: Vec<MessageKey> = (1..=24).map(inbox).collect();
    for k in &keys {
        s.write_body(k, &noise(1 << 20, u64::from(k.uid))).unwrap();
    }
    (s, keys)
}

/// Where a test's copy goes: a folder of its own, made, and the file in it.
fn target(t: &Path) -> PathBuf {
    let dir = t.join("backup.partial");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("zoe.mailcraft")
}

/// Every file of the copy at `path` as it reads back, and the data folder it says it's of.
fn read_copy(path: &Path) -> (BTreeMap<String, Option<Vec<u8>>>, String) {
    let db = redb::Database::open(path).unwrap();
    let tx = db.begin_read().unwrap();
    let files = tx.open_table(FILES).unwrap();
    let keys: Vec<String> = files.iter().unwrap().map(|i| i.unwrap().0.value().to_string()).collect();
    let read = keys.into_iter().map(|k| (k.clone(), read_file(&tx, &files, &k).unwrap())).collect();
    (read, owner_of(&tx).0)
}

/// The files `copied` has otherwise than `want` (or one hasn't), by name.
fn differing(copied: &BTreeMap<String, Option<Vec<u8>>>, want: &BTreeMap<String, Option<Vec<u8>>>) -> Vec<String> {
    let names: std::collections::BTreeSet<&String> = copied.keys().chain(want.keys()).collect();
    names.into_iter().filter(|k| copied.get(*k) != want.get(*k)).cloned().collect()
}

/// The data folder `a1`'s data file says it's of.
fn owner(s: &Store) -> String {
    owner_of(&packs(s).db("a1", false).unwrap().unwrap().begin_read().unwrap()).0
}

/// What's written while the batches are copied is in the copy; what's written once its moment is
/// taken isn't, nor a file made or removed then. Meanwhile a read from the window's thread isn't
/// refused, and a write doesn't wait for the copy to end. The copy opens with every file as it was
/// at that moment, and says it's the same data folder's.
#[test]
fn a_backup_copy_is_the_data_file_at_one_moment() {
    let t = temp("snapshot-moment");
    let (s, keys) = with_mail(&t);
    let to = target(&t);
    let (at_moment, moment) = mpsc::channel();
    let (go, held) = mpsc::channel::<()>();
    *lock(&packs(&s).snapshot_hook) = Some(Box::new(move || {
        at_moment.send(()).unwrap();
        held.recv_timeout(WAIT).unwrap();
    }));
    let want = std::thread::scope(|scope| {
        let copying = scope.spawn(|| {
            let mut asked = 0;
            s.snapshot_data_file("a1", &to, &mut |w| {
                asked += 1;
                assert!(w.total >= 24 && w.done <= w.total, "{w:?}");
                if asked == 2 {
                    // Written while it's copied: one it has copied, one it hasn't yet, a new one and
                    // one taken out.
                    s.write_body(&keys[0], b"Subject: early\r\n\r\nchanged").unwrap();
                    s.write_body(&keys[23], b"Subject: late\r\n\r\nchanged").unwrap();
                    s.write_body(&inbox(100), b"Subject: new\r\n\r\nwhile copied").unwrap();
                    packs(&s).remove_file(&s.body_path(&keys[1])).unwrap();
                }
                true
            })
        });
        moment.recv_timeout(WAIT).unwrap();
        let want = read_back(&s);
        // The window's thread reads, and isn't told to wait: nothing has the file to itself.
        let window = scope.spawn(|| {
            crate::no_waiting();
            s.read_body(&keys[5])
        });
        assert_eq!(window.join().unwrap(), Some(noise(1 << 20, 6)), "read at once");
        // Written after the moment, while the copy still reads at it: not waited for, not in it.
        s.write_body(&keys[2], b"Subject: after\r\n\r\nnot in it").unwrap();
        s.write_body(&inbox(200), b"Subject: after\r\n\r\nnew, not in it").unwrap();
        packs(&s).remove_file(&s.body_path(&keys[3])).unwrap();
        go.send(()).unwrap();
        let made = copying.join().unwrap().unwrap();
        assert!(matches!(made, Snapshot::Made { size } if size == std::fs::metadata(&to).unwrap().len()), "{made:?}");
        want
    });
    *lock(&packs(&s).snapshot_hook) = None;
    let (copied, copied_owner) = read_copy(&to);
    assert_eq!(differing(&copied, &want), Vec::<String>::new(), "every file as it was at the moment");
    assert!(!copied_owner.is_empty() && copied_owner == owner(&s), "still the data folder's: {copied_owner:?}");
    assert!(!packs(&s).copying("a1"), "writes aren't noted for it any more");
    assert_eq!(s.read_body(&keys[2]).unwrap(), b"Subject: after\r\n\r\nnot in it", "the data file has what was written after");
    drop(s);
}

/// A commit the moment sees is in the copy even when the moment is taken just after it committed,
/// before anything else was done of it: what it wrote was noted before it committed. (Noted after,
/// the copy had the file as its batch read it, older than the moment.)
#[test]
fn a_commit_just_before_the_moment_is_in_the_copy() {
    let t = temp("snapshot-just-before");
    let (s, keys) = with_mail(&t);
    let to = target(&t);
    let (committed, was_committed) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let once = AtomicBool::new(false);
    *lock(&packs(&s).committed_hook) = Some(Box::new(move || {
        if !once.swap(true, Ordering::SeqCst) {
            committed.send(()).unwrap();
            // Held until the copy has ended, whatever it does.
            let _ = released.recv_timeout(WAIT);
        }
    }));
    let (write, to_write) = mpsc::channel::<()>();
    let (want, made) = std::thread::scope(|scope| {
        let (s, keys) = (&s, &keys);
        let writer = scope.spawn(move || {
            to_write.recv_timeout(WAIT).unwrap();
            s.write_body(&keys[0], b"Subject: just before\r\n\r\nin it").unwrap();
        });
        let mut want = None;
        let mut asked = 0;
        let made = s.snapshot_data_file("a1", &to, &mut |_| {
            asked += 1;
            if asked == 2 {
                // The first message's batch is copied: it's written, and committed, then held.
                write.send(()).unwrap();
                was_committed.recv_timeout(WAIT).unwrap();
                want = Some(read_back(s));
            }
            true
        });
        release.send(()).unwrap();
        writer.join().unwrap();
        (want.unwrap(), made.unwrap())
    });
    *lock(&packs(&s).committed_hook) = None;
    assert!(matches!(made, Snapshot::Made { .. }), "{made:?}");
    assert_eq!(differing(&read_copy(&to).0, &want), Vec::<String>::new(), "the commit before the moment is in the copy");
    drop(s);
}

/// Until `written` has gone past `seen` by `more`, or [`WAIT`] has gone by.
fn wait_past(written: &AtomicU64, seen: u64, more: u64) {
    let end = Instant::now() + WAIT;
    while written.load(Ordering::SeqCst) < seen + more {
        assert!(Instant::now() < end, "nothing was written");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Writes going on all the while, each a pair of files in one commit (a count, and the file it
/// counts up to): the copy has every pair up to one count, and none after it. Some are written
/// while each batch is copied, and some after the moment, while the copy still reads at it.
#[test]
fn a_backup_copy_never_has_half_of_what_was_written_meanwhile() {
    let t = temp("snapshot-race");
    let (s, _) = with_mail(&t);
    let to = target(&t);
    let (stop, written) = (AtomicBool::new(false), Arc::new(AtomicU64::new(0)));
    let after = written.clone();
    // Once the moment is taken: the second write begun after it has surely committed after it.
    *lock(&packs(&s).snapshot_hook) = Some(Box::new(move || wait_past(&after, after.load(Ordering::SeqCst), 2)));
    let made = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = 0u64;
            while !stop.load(Ordering::SeqCst) {
                n += 1;
                packs(&s)
                    .change("a1", |t| {
                        t.put("count", n.to_string().as_bytes())?;
                        t.put(&format!("counted/{n:08}"), &noise(2_000, n))
                    })
                    .unwrap();
                written.store(n, Ordering::SeqCst);
            }
        });
        let made = s.snapshot_data_file("a1", &to, &mut |_| {
            wait_past(&written, written.load(Ordering::SeqCst), 1);
            true
        });
        stop.store(true, Ordering::SeqCst);
        made
    });
    *lock(&packs(&s).snapshot_hook) = None;
    assert!(matches!(made, Ok(Snapshot::Made { .. })), "{made:?}");
    let (copied, _) = read_copy(&to);
    let count: u64 = copied.get("count").and_then(|c| std::str::from_utf8(c.as_deref()?).ok()?.parse().ok()).unwrap_or(0);
    let counted: Vec<u64> = copied.keys().filter_map(|k| k.strip_prefix("counted/")?.parse().ok()).collect();
    assert_eq!(counted, (1..=count).collect::<Vec<_>>(), "every pair up to the count, none after it");
    for n in counted {
        assert!(copied[&format!("counted/{n:08}")].as_deref() == Some(noise(2_000, n).as_slice()), "counted/{n:08}");
    }
    assert!(count > 0 && written.load(Ordering::SeqCst) > count, "written before and after the moment: {count}");
    drop(s);
}

/// Stopped, the account removed, too much written meanwhile, a damaged file: no copy, and no file
/// left at the target. A file already there is never touched.
#[test]
fn a_backup_copy_that_doesnt_end_leaves_no_file() {
    let t = temp("snapshot-no-file");
    let (s, _) = with_mail(&t);
    let to = target(&t);
    let mut asked = 0;
    let stopped = s.snapshot_data_file("a1", &to, &mut |_| {
        asked += 1;
        asked < 2
    });
    assert_eq!(stopped.unwrap(), Snapshot::Stopped);
    assert!(!to.exists() && !packs(&s).copying("a1"), "thrown away");

    let mut asked = 0;
    let overflowed = s.snapshot_data_file("a1", &to, &mut |_| {
        asked += 1;
        if asked == 2 {
            packs(&s).copied_again("a1", (0..=JOURNAL_MAX).map(|i| format!("k{i}")).collect());
        }
        true
    });
    assert_eq!(overflowed.unwrap(), Snapshot::TooMuchWritten);
    assert!(!to.exists());

    std::fs::write(&to, b"someone's").unwrap();
    let e = s.snapshot_data_file("a1", &to, &mut |_| panic!("nothing is copied")).unwrap_err();
    assert!(matches!(&e, crate::StoreError::Io { source, .. } if source.kind() == std::io::ErrorKind::AlreadyExists), "{e}");
    assert_eq!(std::fs::read(&to).unwrap(), b"someone's", "left as it was");
    std::fs::remove_file(&to).unwrap();

    assert_eq!(s.snapshot_data_file("nobody", &to, &mut |_| true).unwrap(), Snapshot::Gone);
    let mut asked = 0;
    let gone = s.snapshot_data_file("a1", &to, &mut |_| {
        asked += 1;
        if asked == 2 {
            s.remove_account("a1").unwrap();
        }
        true
    });
    assert_eq!(gone.unwrap(), Snapshot::Gone);
    assert!(!to.exists());
    drop(s);

    let t = temp("snapshot-damaged");
    let (s, _) = with_mail(&t);
    let to = target(&t);
    damaged(&s, "Damaged/1/1.eml");
    assert_eq!(s.snapshot_data_file("a1", &to, &mut |_| true).unwrap(), Snapshot::Damaged(1));
    assert!(!to.exists());
    drop(s);
}

/// A compaction's copy of an account's data file isn't begun while a backup's is being made, nor
/// the other way round: each is told it's busy, and the one under way ends as ever, with what was
/// written to a file it had copied already before the other was refused. (Refused, the other once
/// emptied the first one's journal: the backup held the file's older value, and the compaction put
/// a copy without the change in the data file's place.)
#[test]
fn a_backup_copy_and_a_compaction_copy_arent_made_at_once() {
    let t = temp("snapshot-busy");
    let (s, keys) = with_mail(&t);
    let to = target(&t);
    let (mut refused, mut asked) = (None, 0);
    let made = s.snapshot_data_file("a1", &to, &mut |_| {
        asked += 1;
        if asked == 2 {
            // Written to a file the first batch has copied, then the other copy tried.
            s.write_body(&keys[0], b"Subject: backup\r\n\r\nwritten while copied").unwrap();
            refused = Some(s.copy_data_file("a1", &mut |_| panic!("not copied"), &mut || panic!("not swapped")).unwrap_err());
        }
        true
    });
    let refused = refused.unwrap();
    assert!(refused.to_string().contains("being copied already"), "{refused}");
    assert!(matches!(made.unwrap(), Snapshot::Made { .. }));
    let (copied, _) = read_copy(&to);
    assert_eq!(differing(&copied, &read_back(&s)), Vec::<String>::new(), "the backup has what was written");
    std::fs::remove_file(&to).unwrap();

    let (mut busy, mut asked) = (None, 0);
    let shrunk = s.copy_data_file(
        "a1",
        &mut |_| {
            asked += 1;
            if asked == 2 {
                s.write_body(&keys[0], b"Subject: compaction\r\n\r\nwritten while copied").unwrap();
                busy = Some(s.snapshot_data_file("a1", &to, &mut |_| panic!("not copied")).unwrap());
            }
            true
        },
        &mut || true,
    );
    assert_eq!(busy, Some(Snapshot::Busy));
    assert!(!to.exists(), "no file made");
    assert!(shrunk.unwrap().is_some_and(|s| s.copied));
    assert_eq!(s.read_body(&keys[0]).unwrap(), b"Subject: compaction\r\n\r\nwritten while copied", "the data file keeps what was written");
    drop(s);
}
