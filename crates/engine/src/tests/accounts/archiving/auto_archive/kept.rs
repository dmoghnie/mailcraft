//! Engine tests: a message marked "Do not AutoArchive" (gap 8), as Outlook's on an item. No
//! message could be kept out of AutoArchive on its own before.

use super::*;

/// Marked (and unmarked, and back with Undo) by its command; AutoArchive set to delete old mail
/// leaves it, and takes it again once it's unmarked.
#[test]
fn a_message_marked_do_not_autoarchive_stays() {
    let (mut s, id, [old, ..]) = mailbox("kept-from-archive");
    let marked = |s: &mut Session| s.folder_state(&id, "INBOX").messages.iter().any(|m| m.key == old && m.kept_from_archive());
    s.run("mail.noAutoArchive", &json!({"keys": [old.to_id()], "on": true})).unwrap();
    assert!(marked(&mut s));
    let jobs = s.take_jobs();
    assert!(
        jobs.iter()
            .any(|j| matches!(j, Job::Apply { op: Op::SetKeyword { keyword, on: true, .. }, .. } if keyword == mailcraft_model::NO_AUTO_ARCHIVE)),
        "kept with the message, on the server too: {jobs:?}"
    );
    s.run("edit.undo", &json!({})).unwrap();
    assert!(!marked(&mut s), "undone");
    s.run("mail.noAutoArchive", &json!({"keys": [old.to_id()]})).unwrap();
    assert!(marked(&mut s), "switched on");

    s.run("autoArchive.set", &json!({"everyDays": 14, "olderThan": 6, "unit": "months", "delete": true})).unwrap();
    s.run("autoArchive.folder", &json!({"account": id, "folder": "INBOX/Projects", "archive": "off"})).unwrap();
    s.run("autoArchive.folder", &json!({"account": id, "folder": "Sent", "archive": "off"})).unwrap();
    s.take_jobs();
    s.run("autoArchive.run", &json!({})).unwrap();
    searched(&mut s);
    let expunged = |jobs: &[Job]| jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::Expunge { keys }, .. } if keys.contains(&old)));
    assert!(!expunged(&s.take_jobs()), "kept");

    s.run("mail.noAutoArchive", &json!({"keys": [old.to_id()], "on": false})).unwrap();
    s.run("autoArchive.run", &json!({})).unwrap();
    searched(&mut s);
    assert!(expunged(&s.take_jobs()), "taken once unmarked");
}

/// Clean up old items leaves it too: the file never takes it, and should it be named as archived
/// (marked as it was written), it stays in the mailbox.
#[test]
fn clean_up_leaves_a_message_marked_do_not_autoarchive() {
    let (mut s, id, [old, ..]) = mailbox("kept-from-clean-up");
    s.run("mail.noAutoArchive", &json!({"keys": [old.to_id()], "on": true})).unwrap();
    s.run("dataFile.archive", &json!({"path": "C:/Mail/archive.pst", "before": NOW - 365 * DAY, "folder": "INBOX"})).unwrap();
    searched(&mut s);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::ArchivePst { .. })));
    s.apply(Event::Archived {
        account: id.clone(),
        path: "C:/Mail/archive.pst".into(),
        messages: 1,
        archived: vec![old.clone()],
        items: Default::default(),
        skipped: 0,
        folders_skipped: 0,
        done: true,
        error: None,
    });
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::Expunge { keys }, .. } if keys.contains(&old))), "{jobs:?}");
}
