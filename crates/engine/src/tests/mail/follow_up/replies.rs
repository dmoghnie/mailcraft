//! Engine tests (gap 29): mail flagged in Sent after it went is marked complete by a reply that
//! wasn't in the account's mail then; a reply that names no message counts by its subject, from one it went to, come after
//! it; and one in Junk Email or Deleted Items doesn't count until it's moved out.

use mailcraft_model::{MessageKey, Summary};

use super::sent::{account, flag_ops, kept, mail, send};
use super::*;

/// Sent to Sam (and Ana in Cc) before any follow-up, its copy in Sent: its key.
fn sent_copy(s: &mut Session, id: &str, uid: u32, message_id: &str, subject: &str) -> MessageKey {
    let copy = Summary {
        subject: subject.into(),
        to: vec![mailcraft_model::EmailAddress::new("Sam", "Sam@Example.org")],
        cc: vec![mailcraft_model::EmailAddress::new("", "ana@example.org")],
        date: NOW - 7200,
        ..mail(id, "Sent", uid, "riley@studio.example", message_id, "")
    };
    file_in(s, copy, None)
}

/// Flag `key` in Sent by hand, with `params` as `mail.flag` takes them.
fn flag(s: &mut Session, id: &str, key: &MessageKey, params: Value) {
    s.run("folder.open", &json!({"account": id, "folder": "Sent"})).unwrap();
    s.selection = vec![key.clone()];
    s.run("mail.flag", &params).unwrap();
    s.take_jobs();
}

fn complete(s: &mut Session, key: &MessageKey) -> bool {
    let m = kept(s, key);
    !m.flags.flagged && m.flags.follow_up_complete()
}

/// Flagged in Sent after it went: a reply that came before the flag leaves it flagged (the user
/// flagged it knowing of it), one come since marks it complete, as one flagged while written
/// is. A plain Flag counts as Follow Up does; mail flagged elsewhere than
/// Sent isn't watched.
#[test]
fn mail_flagged_after_it_went_is_completed_by_a_reply() {
    let (mut s, id) = account("follow-up-later");
    // Both copies in Sent first: a folder whose flags are being written keeps its list.
    let copy = sent_copy(&mut s, &id, 1, "<budget@studio.example>", "Budget");
    let plain = sent_copy(&mut s, &id, 2, "<plans@studio.example>", "Plans");
    file_in(&mut s, Summary { date: NOW - 3600, ..mail(&id, "INBOX", 1, "sam@example.org", "<early@example.org>", "<budget@studio.example>") }, None);
    flag(&mut s, &id, &copy, json!({"due": "tomorrow"}));
    assert!(kept(&mut s, &copy).flags.flagged);
    assert_eq!(s.reply_watches.len(), 1);
    // The reply that was there already, its folder looked at again: still flagged.
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    assert!(kept(&mut s, &copy).flags.flagged, "answered before it was flagged");

    // Sam answers again: complete.
    s.clock.now = NOW + 600;
    file_in(&mut s, Summary { date: NOW + 300, ..mail(&id, "INBOX", 2, "sam@example.org", "<again@example.org>", "<budget@studio.example>") }, None);
    assert!(complete(&mut s, &copy), "{:?}", kept(&mut s, &copy).flags);
    assert!(s.reply_watches.is_empty());
    let ops = flag_ops(&mut s);
    assert!(ops.contains(&Op::SetFlag { keys: vec![copy.clone()], flag: Flag::Flagged, on: false }), "{ops:?}");

    // Flag alone (Insert): watched too.
    flag(&mut s, &id, &plain, json!({"on": true}));
    file_in(&mut s, Summary { date: NOW + 900, ..mail(&id, "INBOX", 3, "ana@example.org", "<re@example.org>", "<plans@studio.example>") }, None);
    assert!(complete(&mut s, &plain));

    // A message flagged in the Inbox isn't mail sent: not watched.
    let theirs = file_in(&mut s, mail(&id, "INBOX", 4, "sam@example.org", "<q@example.org>", ""), None);
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.selection = vec![theirs];
    s.run("mail.flag", &json!({"on": true})).unwrap();
    assert!(s.reply_watches.is_empty(), "{:?}", s.reply_watches);
}

/// Flagged in Sent after it went: a reply the server held but hadn't brought yet when it was
/// flagged, sent before the flag, was never known to the user, and counts when it comes; one
/// the account's mail had then (in any folder a reply counts in, filed by a rule) doesn't,
/// however its folder changes.
#[test]
fn a_reply_brought_after_the_flag_counts_whenever_it_was_sent() {
    let (mut s, id) = account("follow-up-unsynced");
    let copy = sent_copy(&mut s, &id, 1, "<budget@studio.example>", "Budget");
    // Sam's first answer, filed in Archive.
    file_in(
        &mut s,
        Summary { date: NOW - 3600, ..mail(&id, "Archive", 1, "sam@example.org", "<early@example.org>", "<budget@studio.example>") },
        None,
    );
    flag(&mut s, &id, &copy, json!({"on": true}));
    for folder in ["INBOX", "Archive"] {
        s.apply(Event::FolderChanged { account: id.clone(), folder: folder.into() });
        assert!(kept(&mut s, &copy).flags.flagged, "{folder}: answered before it was flagged");
    }
    // His second, sent half an hour before the flag, brought by the sync only now.
    s.clock.now = NOW + 60;
    file_in(
        &mut s,
        Summary { date: NOW - 1800, ..mail(&id, "INBOX", 1, "sam@example.org", "<second@example.org>", "<budget@studio.example>") },
        None,
    );
    assert!(complete(&mut s, &copy), "{:?}", kept(&mut s, &copy).flags);
    assert!(s.reply_watches.is_empty());
}

/// A reply that names no message (no `In-Reply-To`, no `References`), as some mail programs
/// send one: it counts by its subject with `Re:`, `AW:`… (any case), from one the message went
/// to, come after it went. Not mail with the subject alone, nor a forward (`FW:`, `WG:`), nor
/// from someone else, nor from before, nor a reply naming another message.
#[test]
fn a_reply_naming_no_message_counts_by_its_subject() {
    let (mut s, id) = account("follow-up-subject");
    // Sent before, to be flagged later; filed first (a folder whose flags are being written
    // keeps its list).
    let later = sent_copy(&mut s, &id, 2, "<totals@studio.example>", "Totals");
    let mid = send(&mut s, &id, json!({"due": "tomorrow"}));
    let copy = file_in(&mut s, mail(&id, "Sent", 1, "riley@studio.example", &mid, ""), None);
    assert!(kept(&mut s, &copy).flags.flagged);
    let by_subject = |uid: u32, from: &str, subject: &str, date: i64, answers: &str| Summary {
        subject: subject.into(),
        date,
        ..mail(&id, "INBOX", uid, from, &format!("<{uid}@example.org>"), answers)
    };
    for (uid, m, why) in [
        (1, by_subject(1, "sam@example.org", "Budget", NOW + 60, ""), "no Re:: a new message, not a reply"),
        (2, by_subject(2, "ana@example.org", "Re: Budget", NOW + 60, ""), "from someone it didn't go to"),
        (3, by_subject(3, "sam@example.org", "Re: Budget", NOW - 60, ""), "from before it went"),
        (4, by_subject(4, "sam@example.org", "Re: Budget", NOW + 60, "<other@studio.example>"), "a reply to another message"),
        (5, by_subject(5, "sam@example.org", "Re: Budget plans", NOW + 60, ""), "another subject"),
        (9, by_subject(9, "sam@example.org", "FW: Budget", NOW + 60, ""), "a forward, copied to the sender: no answer"),
        (10, by_subject(10, "sam@example.org", "WG: Re: Budget", NOW + 60, ""), "a reply passed on"),
    ] {
        file_in(&mut s, m, None);
        assert!(kept(&mut s, &copy).flags.flagged, "uid {uid}: {why}");
    }
    assert_eq!(s.reply_watches.len(), 1);
    file_in(&mut s, by_subject(6, "Sam@Example.org", "AW: RE: [Studio] budget", NOW + 60, ""), None);
    assert!(complete(&mut s, &copy), "{:?}", kept(&mut s, &copy).flags);
    assert!(s.reply_watches.is_empty());

    // Flagged after it went, to Sam and Ana: Ana's reply by its subject alone, brought since the
    // flag (not hers the Inbox had then), though she sent it before.
    file_in(&mut s, by_subject(7, "ana@example.org", "Re: Totals", NOW + 60, ""), None);
    s.clock.now = NOW + 90;
    flag(&mut s, &id, &later, json!({"on": true}));
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    assert!(kept(&mut s, &later).flags.flagged, "Ana's reply was there when it was flagged");
    file_in(&mut s, by_subject(8, "ana@example.org", "Re: Totals", NOW + 80, ""), None);
    assert!(complete(&mut s, &later));
}

/// A reply in Junk Email or Deleted Items isn't an answer the user has: the message stays
/// flagged until the reply is moved out (Not Junk), when it counts.
#[test]
fn a_reply_in_junk_or_deleted_items_does_not_count() {
    let (mut s, id) = server_account(
        "follow-up-junk",
        json!({"email": "riley@studio.example", "password": "pw"}),
        &[("INBOX", FolderRole::Inbox), ("Sent", FolderRole::Sent), ("Junk", FolderRole::Junk), ("Trash", FolderRole::Trash)],
    );
    s.prefs.undo_send_secs = 0;
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    let mid = send(&mut s, &id, json!({"due": "tomorrow"}));
    let copy = file_in(&mut s, mail(&id, "Sent", 1, "riley@studio.example", &mid, ""), None);
    file_in(&mut s, mail(&id, "Junk", 1, "sam@example.org", "<re@example.org>", &mid), None);
    file_in(&mut s, mail(&id, "Trash", 1, "sam@example.org", "<re2@example.org>", &mid), None);
    assert!(kept(&mut s, &copy).flags.flagged);
    assert_eq!(s.reply_watches.len(), 1);
    // Not Junk: it's in the Inbox now.
    file_in(&mut s, mail(&id, "INBOX", 1, "sam@example.org", "<re@example.org>", &mid), None);
    assert!(complete(&mut s, &copy));
}
