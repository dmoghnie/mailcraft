//! Delivery and read reports attached to loops: downloaded, matched by envelope id or the
//! reported Message-ID, the recipients' states recorded, the loop moved, the report filed in
//! Archive; one matching nothing left alone; a server without delivery reports noted.

use super::*;
use crate::tests::file_in;

/// A report from the mail server, `kind` its report type, its status part `status`, returning
/// the header of the message `original` (empty: none).
fn report(kind: &str, status: &str, original: &str) -> Vec<u8> {
    let part = if kind == "delivery-status" { "message/delivery-status" } else { "message/disposition-notification" };
    let returned = if original.is_empty() {
        String::new()
    } else {
        format!("--R\r\nContent-Type: text/rfc822-headers\r\n\r\nFrom: riley@studio.example\r\nMessage-ID: {original}\r\nSubject: Contract\r\n")
    };
    format!(
        "From: Mail Delivery System <mailer-daemon@mx.studio.example>\r\nTo: riley@studio.example\r\nSubject: Report\r\n\
         Message-ID: <report-{n}@mx.studio.example>\r\nAuto-Submitted: auto-replied\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/report; report-type={kind}; boundary=\"R\"\r\n\r\n\
         --R\r\nContent-Type: text/plain\r\n\r\nAbout your message.\r\n\
         --R\r\nContent-Type: {part}\r\n\r\n{status}\r\n{returned}--R--\r\n",
        n = status.len()
    )
    .into_bytes()
}

/// `raw` come into `account`'s Inbox at `uid`, its summary read from it: its key.
fn arrive(s: &mut Session, account: &str, uid: u32, raw: &[u8]) -> MessageKey {
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: 7, uid };
    let summary = Summary { received: TODAY + 60, ..mailcraft_mime::summary_from_full(raw, key, Default::default(), 0, TODAY + 60) };
    assert_ne!(summary.report, mailcraft_model::ReportKind::None, "a report");
    file_in(s, summary, None)
}

/// Whether the source of `key` was asked for, the jobs taken.
fn fetched(s: &mut Session, key: &MessageKey) -> bool {
    s.take_jobs().iter().any(|j| matches!(j, Job::FetchBody { key: k } if k == key))
}

fn bounce(envid: &str, who: &str) -> String {
    format!(
        "Reporting-MTA: dns; mx.studio.example\r\nOriginal-Envelope-Id: {envid}\r\n\r\n\
         Final-Recipient: rfc822; {who}\r\nAction: failed\r\nStatus: 5.1.1\r\nDiagnostic-Code: smtp; 550 5.1.1 User unknown\r\n"
    )
}

/// A bounce for Dana, by the envelope id the loop sent with: her delivery failed, the loop asks
/// the person and wakes the agent (started by mail), whose sends are now asked first; the
/// report is attached, marked read and moved to Archive, and comes back with Show in Inbox.
#[test]
fn a_bounce_asks_the_person_and_is_filed_in_archive() {
    let (mut s, account) = studio("loops-bounce");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    s.clock.now = TODAY + 120;
    let raw = report("delivery-status", &bounce(&format!("mc.{id}.1"), "dana@client.example"), "");
    let key = arrive(&mut s, &account, 1, &raw);
    assert!(fetched(&mut s, &key), "its source asked for");
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert!(!fetched(&mut s, &key), "once");
    s.apply(Event::Body { key: key.clone(), raw: raw.clone() });

    let item = kept(&mut s, &id);
    assert!(matches!(&item.state, LoopState::Escalated { why } if why.contains("dana@client.example (5.1.1)")), "{:?}", item.state);
    let dana = &item.sends[0].recipients[0];
    assert_eq!(dana.delivery, Delivery::Failed { status: "5.1.1".into(), diag: "550 5.1.1 User unknown".into() });
    assert_eq!(item.sends[0].recipients[1].delivery, Delivery::Unknown, "Lee's isn't said");
    let failed = item.timeline.iter().find(|e| e.kind == EventKind::DeliveryFailed).unwrap();
    let report_id = format!("report-{}@mx.studio.example", bounce(&format!("mc.{id}.1"), "dana@client.example").len());
    assert_eq!(failed.message.as_deref(), Some(report_id.as_str()), "attached, as its summary has its Message-ID");
    let filed = ops(&mut s);
    assert!(filed.contains(&Op::SetFlag { keys: vec![key.clone()], flag: mailcraft_model::Flag::Seen, on: true }), "{filed:?}");
    assert!(filed.contains(&Op::Move { keys: vec![key.clone()], to: "Archive".into() }), "{filed:?}");

    // Woken, started by mail; and nothing it sends goes without asking while the loop asks.
    s.tick();
    let c = kept(&mut s, &id).chats.last().cloned().expect("woken");
    assert_eq!(chat(&mut s, &c)["chat"]["startedByMail"], json!(true));
    let item = kept(&mut s, &id);
    let out = Outgoing {
        account: account.clone(),
        from: "riley@studio.example".into(),
        to: vec!["dana@client.example".into()],
        in_reply_to: Some("<m2@studio.example>".into()),
        ..Outgoing::default()
    };
    let now = s.clock.now;
    let used = used(s.loop_items(), &account, now);
    let cx = Context {
        now: s.clock.now,
        limits: Limits::default(),
        used: &used,
        sending_paused: false,
        send_checks: &[],
        run: Run { started_by_mail: true, read_outside_thread: false },
    };
    assert_eq!(gate(&item, &out, &cx), Verdict::Ask(Why::Busy), "a report never sends");

    // Show in Inbox: from Archive, where it went.
    let in_archive = Summary {
        key: MessageKey { folder: "Archive".into(), uid: 9, ..key.clone() },
        message_id: report_id.clone(),
        ..mail(&account, "Archive", 9, "mailer-daemon@mx.studio.example", "", "", TODAY)
    };
    let archived = file_in(&mut s, in_archive, None);
    s.take_jobs();
    s.run("loop.reportToInbox", &json!({"loop": id, "message": format!("<{report_id}>")})).unwrap();
    assert!(ops(&mut s).contains(&Op::Move { keys: vec![archived], to: "INBOX".into() }));
    assert!(s.run("loop.reportToInbox", &json!({"loop": id, "message": "<other@example.org>"})).is_err(), "only a report attached to it");
}

/// A report that comes while another folder is in view is attached all the same: Show in Inbox
/// finds it.
#[test]
fn a_report_is_attached_whatever_folder_is_in_view() {
    let (mut s, account) = studio("loops-report-elsewhere");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    s.run("folder.open", &json!({"account": account, "folder": "Sent"})).unwrap();
    s.clock.now = TODAY + 120;
    let raw = report("delivery-status", &bounce(&format!("mc.{id}.1"), "dana@client.example"), "");
    let key = arrive(&mut s, &account, 1, &raw);
    s.apply(Event::Body { key, raw });
    let item = kept(&mut s, &id);
    let failed = item.timeline.iter().find(|e| e.kind == EventKind::DeliveryFailed).unwrap();
    let report_id = format!("report-{}@mx.studio.example", bounce(&format!("mc.{id}.1"), "dana@client.example").len());
    assert_eq!(failed.message.as_deref(), Some(report_id.as_str()));
}

/// A report attached is taken once: its copy in Archive (where it was moved) and in the Inbox
/// again (Show in Inbox) aren't read again, so the loop isn't escalated, the agent woken and the
/// report moved a second time.
#[test]
fn a_report_attached_is_taken_once() {
    let (mut s, account) = studio("loops-report-once");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    s.clock.now = TODAY + 120;
    let raw = report("delivery-status", &bounce(&format!("mc.{id}.1"), "dana@client.example"), "");
    let key = arrive(&mut s, &account, 1, &raw);
    s.apply(Event::Body { key: key.clone(), raw: raw.clone() });
    assert!(ops(&mut s).contains(&Op::Move { keys: vec![key.clone()], to: "Archive".into() }));
    s.run("loop.reopen", &json!({"loop": id})).unwrap();
    s.loops.wakes = Wakes::default();
    // The server's echoes of the mark and the move made here.
    for folder in ["INBOX", "INBOX", "Archive"] {
        s.apply(Event::FolderChanged { account: account.clone(), folder: folder.into() });
    }

    for (folder, uid) in [("Archive", 5), ("INBOX", 6)] {
        let again = MessageKey { folder: folder.into(), uid, ..key.clone() };
        let summary = Summary { received: TODAY + 60, ..mailcraft_mime::summary_from_full(&raw, again.clone(), Default::default(), 0, TODAY + 60) };
        file_in(&mut s, summary, None);
        assert!(!fetched(&mut s, &again), "{folder}: not asked for again");
        // Its source come all the same (asked for before the first was attached): not taken.
        s.loops.reports_wanted.insert(again.clone());
        s.apply(Event::Body { key: again, raw: raw.clone() });
        let item = kept(&mut s, &id);
        assert_eq!(item.timeline.iter().filter(|e| e.kind == EventKind::DeliveryFailed).count(), 1, "{folder}");
        assert_eq!(item.state, LoopState::Drafting, "{folder}: reopened, it stays so");
        assert!(ops(&mut s).is_empty(), "{folder}: left where it is");
    }
}

/// Delivered to both (matched by the reported Message-ID, no envelope id): delivered; a read
/// receipt from Dana: read, and when.
#[test]
fn delivery_and_read_receipts_move_the_loop() {
    let (mut s, account) = studio("loops-receipts");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    s.clock.now = TODAY + 120;
    let status = "Reporting-MTA: dns; mx.studio.example\r\n\r\n\
                  Final-Recipient: rfc822; dana@client.example\r\nAction: delivered\r\nStatus: 2.0.0\r\n\r\n\
                  Final-Recipient: rfc822; <lee@client.example>\r\nAction: relayed\r\nStatus: 2.0.0\r\n";
    let delivered = report("delivery-status", status, "<m2@studio.example>");
    let mdn = "Reporting-UA: mail.client.example\r\nFinal-Recipient: rfc822; dana@client.example\r\n\
               Original-Message-ID: <m2@studio.example>\r\nDisposition: manual-action/MDN-sent-manually; displayed\r\n";
    let read = report("disposition-notification", mdn, "");
    // Both come before either is read (a folder whose read marks are being written keeps its
    // list).
    let first = arrive(&mut s, &account, 1, &delivered);
    let second = arrive(&mut s, &account, 2, &read);
    s.apply(Event::Body { key: first, raw: delivered });
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Delivered);
    assert_eq!(item.sends[0].recipients.iter().map(|r| r.delivery.clone()).collect::<Vec<_>>(), [Delivery::Delivered, Delivery::Relayed]);
    s.apply(Event::Body { key: second, raw: read });
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Read);
    assert_eq!(item.sends[0].recipients[0].read_at, Some(TODAY + 120));
    assert!(!s.loops.wakes.busy(&id), "delivered and read wake nobody");
}

/// A report that matches no loop's send is left where it is, unread.
#[test]
fn a_report_that_matches_nothing_is_left_alone() {
    let (mut s, account) = studio("loops-report-other");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    s.clock.now = TODAY + 120;
    let raw = report("delivery-status", &bounce("someone-else", "ana@example.org"), "<other@studio.example>");
    let key = arrive(&mut s, &account, 1, &raw);
    s.take_jobs();
    s.apply(Event::Body { key, raw });
    assert!(ops(&mut s).is_empty(), "not filed");
    assert_eq!(kept(&mut s, &id).state, LoopState::Sent);
}

/// A report come before any loop sent is no loop's: its source isn't asked for.
#[test]
fn reports_from_before_a_loops_sends_are_not_fetched() {
    let (mut s, account) = studio("loops-report-old");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    let mut item = kept(&mut s, &id);
    item.sends[0].at = TODAY + 2 * DAY;
    s.loop_put(item).unwrap();
    let raw = report("delivery-status", &bounce(&format!("mc.{id}.1"), "dana@client.example"), "");
    let key = arrive(&mut s, &account, 1, &raw);
    assert!(!fetched(&mut s, &key));
}

/// A server that sends no delivery reports is noted on the loop that sent, once.
#[test]
fn a_server_without_delivery_reports_is_noted_once() {
    let (mut s, account) = studio("loops-no-reports");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    for _ in 0..2 {
        s.apply(Event::DeliveryReports { account: account.clone(), id: 42, offered: false });
    }
    s.apply(Event::DeliveryReports { account: account.clone(), id: 42, offered: true });
    let item = kept(&mut s, &id);
    assert_eq!(item.timeline.iter().filter(|e| e.kind == EventKind::NoReports).count(), 1);
}
