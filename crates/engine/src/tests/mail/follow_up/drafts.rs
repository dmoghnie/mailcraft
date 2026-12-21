//! Engine tests: a follow-up chosen while writing stays with the message (issue #297) when it's
//! kept in Drafts and opened again, after a restart or on another computer (gap 29: the draft's
//! copy says it), or taken back out of the Outbox (to change it, or with Undo Send), and still
//! goes with it when it's sent; nothing of it is in what's sent.

use mailcraft_model::Folder;

use super::*;

/// An IMAP account with an Inbox, Drafts and Sent, its Inbox's first look done.
fn account(name: &str) -> (Session, String) {
    let (mut s, id) = server_account(
        name,
        json!({"email": "riley@studio.example", "password": "pw"}),
        &[("INBOX", FolderRole::Inbox), ("Drafts", FolderRole::Drafts), ("Sent", FolderRole::Sent)],
    );
    s.prefs.undo_send_secs = 0;
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    (s, id)
}

/// Its follow-up, as written: due tomorrow.
fn tomorrow(s: &Session) -> crate::SentFollowUp {
    crate::SentFollowUp { due: Some(mailcraft_model::dates::today(&s.clock) + 1), reminder: None }
}

/// The message being written, sent from `account`: the Message-ID it went with.
fn send(s: &mut Session, account: &str) -> String {
    mailcraft_mime::written_message_id(&send_raw(s, account))
}

/// The message being written, sent from `account`: as it went.
fn send_raw(s: &mut Session, account: &str) -> Vec<u8> {
    s.run("compose.send", &json!({})).unwrap();
    let jobs = s.take_jobs();
    let Some(Job::Send { id, raw, .. }) = jobs.iter().find(|j| matches!(j, Job::Send { .. })) else { panic!("{jobs:?}") };
    s.apply(Event::Sent { account: account.into(), id: *id });
    raw.clone()
}

/// Kept in Drafts with its follow-up, closed, then opened again from there (after a restart):
/// it has its follow-up, and sent, it goes with it, nothing of it in what's sent. Saved again
/// without one, it's opened without one.
#[test]
fn a_drafts_follow_up_comes_back_with_it() {
    let (mut s, id) = account("follow-up-draft");
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Budget", "followUp": {"due": "tomorrow"}})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    let jobs = s.take_jobs();
    let Some(Job::SaveDraft { raw, .. }) = jobs.iter().find(|j| matches!(j, Job::SaveDraft { .. })) else { panic!("{jobs:?}") };
    let raw = raw.clone();
    let mid = mailcraft_mime::written_message_id(&raw);
    let due = mailcraft_model::dates::day_string(tomorrow(&s).due.unwrap());
    assert!(String::from_utf8_lossy(&raw).contains(&format!("\r\nX-MailCraft-Follow-Up: flag; due={due}\r\n")), "in the draft's copy");
    s.apply(Event::DraftSaved { account: id.clone(), message_id: mid.clone(), error: None });
    s.run("compose.close", &json!({})).unwrap();
    s.take_jobs();

    // MailCraft opened again; the draft as Drafts has it.
    let mut s = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let f = |p: &str, role| Folder { account: id.clone(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders {
        account: id.clone(),
        folders: vec![f("INBOX", FolderRole::Inbox), f("Drafts", FolderRole::Drafts), f("Sent", FolderRole::Sent)],
    });
    s.prefs.undo_send_secs = 0;
    let key = file_whole(&mut s, mailcraft_model::MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 7, uid: 1 }, &raw);
    s.take_jobs();
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(tomorrow(&s)), "opened with its follow-up");

    // Sent: watched under the Message-ID it went with, nothing of it in the message; the draft
    // keeps none any more.
    let raw = send_raw(&mut s, &id);
    let sent = String::from_utf8_lossy(&raw).to_ascii_lowercase();
    assert!(!sent.contains("follow") && !sent.contains("x-mailcraft"), "nothing of it in what's sent: {sent}");
    let went = mailcraft_mime::written_message_id(&raw);
    assert_eq!(s.reply_watches.iter().map(|w| (w.message_id.clone(), w.follow_up)).collect::<Vec<_>>(), [(went, tomorrow(&s))]);
    assert!(s.draft_follow_ups.is_empty(), "{:?}", s.draft_follow_ups);
    let again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    assert!(again.draft_follow_ups.is_empty(), "nor after a restart: {:?}", again.draft_follow_ups);

    // A draft saved again without one opens without one.
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Plans", "followUp": {"due": "tomorrow"}})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    s.run("compose.update", &json!({"followUp": false})).unwrap();
    s.run("compose.saveDraft", &json!({})).unwrap();
    assert!(s.draft_follow_ups.is_empty(), "{:?}", s.draft_follow_ups);
}

/// Waiting in the Outbox (Undo Send's seconds), taken back with Undo Send or to be changed: it
/// keeps its follow-up and isn't watched under the Message-ID it would have gone with; sent
/// again, it's watched under the new one.
#[test]
fn a_follow_up_comes_back_out_of_the_outbox() {
    let (mut s, id) = account("follow-up-outbox");
    s.prefs.undo_send_secs = 10;
    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.update", &json!({"to": "sam@example.org", "subject": "Budget", "followUp": {"due": "tomorrow"}})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    assert_eq!(s.reply_watches.len(), 1, "watched as it waits");
    s.run("outbox.undoSend", &json!({})).unwrap();
    assert!(s.reply_watches.is_empty(), "it won't go under that Message-ID");
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(tomorrow(&s)));

    // Delay Delivery: changed from the Outbox.
    let later = NOW + 3600;
    s.prefs.undo_send_secs = 0;
    s.run("compose.update", &json!({"sendAfter": later})).unwrap();
    s.run("compose.send", &json!({})).unwrap();
    assert_eq!(s.reply_watches.len(), 1);
    s.run("folder.outbox", &json!({})).unwrap();
    let queued = s.list.first().map(|m| m.key.clone()).unwrap();
    s.run("outbox.edit", &json!({"key": queued.to_id()})).unwrap();
    assert!(s.reply_watches.is_empty());
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(tomorrow(&s)), "changed, it still has it");
    s.run("compose.update", &json!({"sendAfter": 0})).unwrap();
    let went = send(&mut s, &id);
    assert_eq!(s.reply_watches.iter().map(|w| w.message_id.clone()).collect::<Vec<_>>(), [went]);
}

/// What's kept with drafts comes from the disk: what can't be one is left out as it's read.
#[test]
fn the_drafts_follow_ups_read_from_disk_are_sound() {
    let read: Vec<crate::session::DraftFollowUp> = serde_json::from_value(json!([
        {"messageId": "ok@x", "followUp": {"due": 20_400}},
        {"messageId": "far@x", "followUp": {"due": i64::MAX}},
        {"messageId": " ", "followUp": {}},
    ]))
    .unwrap();
    let kept = crate::session::sound_drafts(read);
    assert_eq!(kept.iter().map(|d| d.message_id.as_str()).collect::<Vec<_>>(), ["ok@x"]);
}

/// Gap 29: a draft kept with its follow-up on another computer (its copy saying it, nothing kept
/// here) opens with it, and sent, goes with it; one whose field says nothing that can be read
/// opens without one.
#[test]
fn a_draft_from_another_computer_has_its_follow_up() {
    let (mut s, id) = account("follow-up-draft-elsewhere");
    let today = mailcraft_model::dates::today(&s.clock);
    let due = mailcraft_model::dates::day_string(today + 1);
    let draft = |mid: &str, field: &str| {
        format!("From: riley@studio.example\r\nTo: sam@example.org\r\nSubject: Budget\r\nMessage-ID: <{mid}>\r\n{field}\r\n\r\nFigures?\r\n")
            .into_bytes()
    };
    let raw = draft("elsewhere@studio.example", &format!("X-MailCraft-Follow-Up: flag; due={due}; reminder={}", NOW + 3600));
    let key = file_whole(&mut s, mailcraft_model::MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 7, uid: 1 }, &raw);
    s.take_jobs();
    s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
    let want = crate::SentFollowUp { due: Some(today + 1), reminder: Some(NOW + 3600) };
    assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), Some(want));
    let went = send(&mut s, &id);
    assert_eq!(s.reply_watches.iter().map(|w| (w.message_id.clone(), w.follow_up)).collect::<Vec<_>>(), [(went, want)]);

    for (uid, field) in [(2, "X-MailCraft-Follow-Up: due=2026-10-15"), (3, "X-MailCraft-Follow-Up: flag; due=99999-01-01"), (4, "X-Other: flag")] {
        let raw = draft(&format!("{uid}@studio.example"), field);
        let key = file_whole(&mut s, mailcraft_model::MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 7, uid }, &raw);
        s.run("draft.edit", &json!({"key": key.to_id()})).unwrap();
        assert_eq!(s.compose.as_ref().and_then(|c| c.follow_up), None, "{field}");
        s.run("compose.close", &json!({"discard": true})).unwrap();
    }
}
