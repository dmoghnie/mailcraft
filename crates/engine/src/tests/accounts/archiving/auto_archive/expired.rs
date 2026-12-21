//! Engine tests: AutoArchive's expired mail (gap 8): set to, it moves mail whose `Expires` has
//! passed to Deleted Items, never deleting it for good. Expired mail stayed before.

use mailcraft_model::{Flags, Folder, MessageKey, Summary};

use super::*;

/// An account with an Inbox, a folder AutoArchive leaves alone and Deleted Items; expired mail in
/// each, one marked "Do not AutoArchive", and one to expire later. The keys: the Inbox's expired
/// one, the marked one, the one to expire later, the one in the folder left alone, the one in
/// Deleted Items.
fn expiring(name: &str, trash: bool) -> (Session, String, [MessageKey; 5]) {
    let mut s = Session::open(Some(temp(name)), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let folder =
        |path: &str, role| Folder { account: id.clone(), path: path.into(), delimiter: Some('/'), role, selectable: true, ..Default::default() };
    let mut folders = vec![folder("INBOX", FolderRole::Inbox), folder("Kept", FolderRole::Other)];
    if trash {
        folders.push(folder("Trash", FolderRole::Trash));
    }
    s.apply(Event::Folders { account: id.clone(), folders });
    let key = |folder: &str, uid| MessageKey { account: id.clone(), folder: folder.into(), validity: 3, uid };
    let mut file = |k: MessageKey, expires: i64, kept: bool| {
        let mut flags = Flags::default();
        flags.set_keyword(mailcraft_model::NO_AUTO_ARCHIVE, kept);
        let m = Summary {
            key: k,
            subject: "Offer".into(),
            message_id: format!("{expires}.{kept}@x.example"),
            date: NOW - DAY,
            expires,
            flags,
            ..Default::default()
        };
        file_in(&mut s, m, None)
    };
    let keys = [
        file(key("INBOX", 1), NOW - 3600, false),
        file(key("INBOX", 2), NOW - 3600, true),
        file(key("INBOX", 3), NOW + DAY, false),
        file(key("Kept", 1), NOW - 3600, false),
        file(key("Trash", 1), NOW - 3600, false),
    ];
    s.run("autoArchive.folder", &json!({"account": id, "folder": "Kept", "archive": "off"})).unwrap();
    s.take_jobs();
    (s, id, keys)
}

fn moved(jobs: &[Job]) -> Vec<(Vec<MessageKey>, String)> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::Apply { op: Op::Move { keys, to }, .. } => Some((keys.clone(), to.clone())),
            _ => None,
        })
        .collect()
}

/// Off at first: nothing moves. Set to, as it runs: only the Inbox's expired message goes to
/// Deleted Items; not the marked one, the one still to expire, the folder left alone's, nor what's
/// in Deleted Items already (never deleted for good).
#[test]
fn expired_mail_goes_to_deleted_items_when_it_s_set_to() {
    let (mut s, _id, [expired, ..]) = expiring("expired", true);
    assert!(!s.prefs.auto_archive.delete_expired, "off at first");
    s.run("autoArchive.run", &json!({})).unwrap();
    assert!(moved(&s.take_jobs()).is_empty());

    s.run("autoArchive.set", &json!({"deleteExpired": true})).unwrap();
    assert!(s.prefs.auto_archive.delete_expired);
    s.run("autoArchive.run", &json!({})).unwrap();
    let jobs = s.take_jobs();
    assert_eq!(moved(&jobs), [(vec![expired], "Trash".to_string())], "{jobs:?}");
    assert!(!jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::Expunge { .. }, .. })), "never for good");
    assert!(s.notices.iter().any(|n| n.text == "AutoArchive: 1 expired message moved to Deleted Items"), "{:?}", s.notices);
}

/// An account without Deleted Items: its expired mail stays, and that's said.
#[test]
fn without_deleted_items_expired_mail_stays() {
    let (mut s, _id, _) = expiring("expired-no-trash", false);
    s.run("autoArchive.set", &json!({"deleteExpired": true})).unwrap();
    s.run("autoArchive.run", &json!({})).unwrap();
    assert!(moved(&s.take_jobs()).is_empty());
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("without a Deleted Items folder")), "{:?}", s.notices);
}
