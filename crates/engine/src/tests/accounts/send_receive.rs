//! Engine tests: Send / Receive as Outlook's progress window shows it, each POP or IMAP account's
//! sending and receiving: asked for, under way, done, failed with why, cancelled.

use mailcraft_model::job::{Transfer, TransferKind, TransferState};

use super::*;

fn add(s: &mut Session, v: serde_json::Value) -> String {
    s.run("account.add", &v).unwrap()["account"].as_str().unwrap().to_string()
}

/// `account`'s task of `kind`, as the session has it.
fn task(s: &Session, account: &str, kind: TransferKind) -> Option<Transfer> {
    s.send_receive.rows.iter().find(|r| r.account == account && r.transfer.kind == kind).map(|r| r.transfer.clone())
}

#[test]
fn send_receive_follows_each_accounts_sending_and_receiving() {
    let mut s = Session::open(Some(temp("send-receive")), mailcraft_model::dates::Clock::new(NOW, 0));
    let pop = add(&mut s, json!({"email": "zoe@example.org", "password": "pw", "pop": true}));
    let imap = add(&mut s, json!({"email": "ana@example.org", "password": "pw"}));
    let jmap = add(&mut s, json!({"email": "bo@example.org", "password": "pw", "jmap": "https://jmap.example.org/session"}));
    s.take_jobs();

    // Send / Receive: each POP and IMAP account's two tasks wait, sending first; the JMAP one,
    // which syncs on its own all the time, has none. Its window isn't asked for unless the user
    // asked for that, as Outlook's.
    s.run("mail.sync", &json!({})).unwrap();
    assert!(!s.send_receive.show_asked);
    s.run("mail.openSyncProgress", &json!({"on": true})).unwrap();
    s.run("mail.sync", &json!({})).unwrap();
    let rows: Vec<(String, TransferKind, TransferState)> =
        s.send_receive.rows.iter().map(|r| (r.account.clone(), r.transfer.kind, r.transfer.state)).collect();
    let waiting = TransferState::Waiting;
    assert_eq!(
        rows,
        [
            (pop.clone(), TransferKind::Sending, waiting),
            (pop.clone(), TransferKind::Receiving, waiting),
            (imap.clone(), TransferKind::Sending, waiting),
            (imap.clone(), TransferKind::Receiving, waiting)
        ]
    );
    assert!(s.send_receive.show_asked);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncAll { account } if *account == jmap)), "it syncs all the same");

    // As the network side says it goes: under way, then done.
    let going = Transfer { done: 2, total: 158, bytes_done: 1 << 20, bytes_total: 210 << 20, ..Transfer::working(TransferKind::Receiving) };
    s.apply(Event::Transfer { account: pop.clone(), transfer: going.clone() });
    assert_eq!(task(&s, &pop, TransferKind::Receiving), Some(going.clone()));
    s.apply(Event::Transfer {
        account: pop.clone(),
        transfer: Transfer { kind: TransferKind::Sending, state: TransferState::Done, ..Transfer::default() },
    });
    assert_eq!(s.send_receive.completed(), (1, 4));
    // Said of the JMAP account: not a task.
    s.apply(Event::Transfer { account: jmap.clone(), transfer: going.clone() });
    assert!(task(&s, &jmap, TransferKind::Receiving).is_none());

    // The IMAP account's connection fails: what it had waiting fails with its words.
    assert!(!s.send_receive.unseen_error);
    s.apply(Event::Status { account: imap.clone(), status: SyncStatus::NeedsPassword { error: "-ERR [AUTH] Authentication failed.".into() } });
    for kind in [TransferKind::Sending, TransferKind::Receiving] {
        let t = task(&s, &imap, kind).unwrap();
        assert_eq!((t.state, t.error.as_deref()), (TransferState::Failed, Some("-ERR [AUTH] Authentication failed.")));
    }
    assert!(s.send_receive.unseen_error, "the status bar says so until the window shows it");
    assert_eq!(s.send_receive.errors().count(), 2);
    s.transfers_seen();
    assert!(!s.send_receive.unseen_error);
    // One the network side says failed with no words of its own takes the account's.
    s.apply(Event::Transfer {
        account: imap.clone(),
        transfer: Transfer { state: TransferState::Failed, ..Transfer::working(TransferKind::Receiving) },
    });
    assert_eq!(task(&s, &imap, TransferKind::Receiving).and_then(|t| t.error), Some("-ERR [AUTH] Authentication failed.".into()));

    // Cancel All: what hasn't begun is cancelled now; what's under way is asked to stop.
    s.run("mail.sync", &json!({"account": pop})).unwrap();
    s.apply(Event::Transfer { account: pop.clone(), transfer: going.clone() });
    s.take_jobs();
    let r = s.run("mail.cancelSync", &json!({})).unwrap();
    assert_eq!((r["cancelled"].as_u64(), r["stopping"].as_u64()), (Some(1), Some(1)));
    assert_eq!(task(&s, &pop, TransferKind::Sending).map(|t| t.state), Some(TransferState::Cancelled));
    assert_eq!(task(&s, &pop, TransferKind::Receiving).map(|t| t.state), Some(TransferState::Working), "until the network side says it stopped");
    assert_eq!(s.take_jobs(), [Job::CancelTransfers { account: String::new() }]);
    // One account's (Cancel Task).
    s.run("mail.cancelSync", &json!({"account": pop})).unwrap();
    assert_eq!(s.take_jobs(), [Job::CancelTransfers { account: pop.clone() }]);

    // Told not to show its window: Send / Receive doesn't ask for it.
    s.send_receive.show_asked = false;
    s.run("mail.openSyncProgress", &json!({"on": false})).unwrap();
    s.run("mail.sync", &json!({})).unwrap();
    assert!(!s.send_receive.show_asked);

    // A removed account's tasks go with it.
    s.run("account.remove", &json!({"account": imap})).unwrap();
    assert!(s.send_receive.rows.iter().all(|r| r.account != imap));
}

/// Issue #231: an Exchange (EWS) account has its sending and receiving in the window too, as
/// Outlook's has the Exchange account's: the window said nothing had been sent or received while
/// the status bar said its folders were being read. A Microsoft Graph one still has none.
#[test]
fn an_exchange_accounts_send_receive_is_shown() {
    let mut s = Session::open(Some(temp("send-receive-ews")), mailcraft_model::dates::Clock::new(NOW, 0));
    let ews = add(&mut s, json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}));
    s.take_jobs();
    s.run("mail.sync", &json!({})).unwrap();
    assert_eq!(task(&s, &ews, TransferKind::Sending).map(|t| t.state), Some(TransferState::Waiting));
    assert_eq!(task(&s, &ews, TransferKind::Receiving).map(|t| t.state), Some(TransferState::Waiting));
    let going = Transfer { folders_done: 3, folders_total: 47, folder: "Projects".into(), ..Transfer::working(TransferKind::Receiving) };
    s.apply(Event::Transfer { account: ews.clone(), transfer: going.clone() });
    assert_eq!(task(&s, &ews, TransferKind::Receiving), Some(going));
    let graph = mailcraft_model::AccountConfig { graph: Some("https://graph.microsoft.com/v1.0".into()), ..Default::default() };
    assert!(!graph.sends_and_receives());
}

/// Issue #403: mail refused because the organisation turned off sending over SMTP (kept in the
/// Outbox, as a refused sign-in is, or not sent) has Microsoft Graph offered, once for the
/// account, where it can move there; any other refusal, or an account that can't, doesn't.
#[test]
fn an_organisation_that_turned_smtp_off_has_graph_offered_once() {
    let mut s = Session::open(Some(temp("smtp-closed")), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = add(&mut s, json!({"email": "ann@studio.example", "oauth": "microsoft"}));
    let other = add(&mut s, json!({"email": "bo@studio.example", "password": "pw"}));
    // As the network side says it: a refused sign-in's words.
    let closed =
        format!("sign-in failed: {} (535 5.7.139 SmtpClientAuthentication is disabled for the Tenant.)", mailcraft_model::MICROSOFT_SMTP_CLOSED);
    let queued = |s: &mut Session, account: &str, error: &str| {
        s.apply(Event::Queued { account: account.into(), id: 1, error: error.into(), kind: Default::default() })
    };
    queued(&mut s, &id, "sign-in failed: 535 5.7.3 Authentication unsuccessful");
    queued(&mut s, &other, &closed);
    assert!(s.ask_graph.is_empty(), "not for another refusal, nor an account that can't move");
    queued(&mut s, &id, &closed);
    s.apply(Event::SendFailed { account: id.clone(), id: 2, error: closed.clone() });
    assert_eq!(s.ask_graph, [id], "once");
}

/// Issue #403: an account moved to Microsoft Graph takes what's waiting in its Outbox along (mail
/// SMTP refused), to be sent through Graph, rather than leaving it behind.
#[test]
fn moving_to_graph_takes_the_outbox_along() {
    let mut s = Session::open(Some(temp("graph-outbox")), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = add(&mut s, json!({"email": "ann@studio.example", "oauth": "microsoft"}));
    let item =
        mailcraft_store::OutboxItem { id: 7, from: "ann@studio.example".into(), recipients: vec!["bo@studio.example".into()], ..Default::default() };
    let raw = b"From: ann@studio.example\r\nTo: bo@studio.example\r\nSubject: Frames\r\n\r\nHi\r\n";
    s.store.as_ref().unwrap().outbox_add(&id, &item, raw).unwrap();
    s.refresh_outbox();
    let new = s.run("account.useGraph", &json!({"account": id})).unwrap()["account"].as_str().unwrap().to_string();
    assert!(s.account(&new).is_some_and(|a| a.config.graph.is_some()));
    assert_eq!(s.outbox.iter().map(|(a, i)| (a.as_str(), i.id)).collect::<Vec<_>>(), [(new.as_str(), 7)]);
    assert_eq!(s.store.as_ref().unwrap().outbox_raw(&new, 7).as_deref(), Some(&raw[..]));
}

#[test]
fn a_graph_conversion_refused_by_policy_keeps_the_original_outbox() {
    let mut s = Session::open(Some(temp("graph-policy-outbox")), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = add(&mut s, json!({"email":"ann@studio.example","oauth":"microsoft"}));
    let raw = b"Subject: Unsent\r\n\r\nKeep this";
    let item = mailcraft_store::OutboxItem { id: 7, ..Default::default() };
    s.store.as_ref().unwrap().outbox_add(&id, &item, raw).unwrap();
    let policy = json!({"accounts":{"onlyOrganisationDomains":true,"domains":["allowed.example"]}});
    s.set_organisation(crate::policy::Organisation::from_sources(vec![("fixture".into(), policy, true)]));
    assert!(s.run("account.useGraph", &json!({"account":id})).is_err());
    assert!(s.account(&id).is_some());
    assert_eq!(s.store.as_ref().unwrap().outbox_raw(&id, 7).as_deref(), Some(&raw[..]));
}

/// Moved to Microsoft Graph, an account keeps its id, and its Outbox is staged apart before the
/// one durable switch (the account list saved with it on Graph): a failure before that leaves
/// the account and every queued message as they were, nothing staged left behind; one after it,
/// putting the Outbox back, keeps the staged copy for the next start to put back.
#[test]
fn graph_conversion_keeps_each_queued_message_until_the_replacement_commits() {
    let stage = "a1+to-graph";
    for (read, write) in
        [(Some("a1/outbox/8.eml"), None), (None, Some("a1to-graph/outbox/8.json")), (None, Some("accounts.json")), (Some("a1/outbox"), None)]
    {
        let store = mailcraft_store::Store::failing();
        let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
        s.oauth_available = vec!["microsoft".into()];
        let id = add(&mut s, json!({"email":"queue@example.org","oauth":"microsoft"}));
        assert_eq!(id, "a1");
        let rows = [7, 8].map(|id| mailcraft_store::OutboxItem {
            id,
            from: "queue@example.org".into(),
            recipients: vec!["hidden@example.org".into()],
            not_before: NOW + 300,
            attempts: 2,
            ..Default::default()
        });
        for row in &rows {
            store.outbox_add(&id, row, &row.id.to_le_bytes()).unwrap();
        }
        store.fail(read, write);
        assert!(s.run("account.useGraph", &json!({"account":id})).is_err(), "{read:?} {write:?}");
        store.fail(None, None);
        assert_eq!(store.load_accounts().unwrap().len(), 1);
        assert!(store.load_accounts().unwrap()[0].graph.is_none());
        assert_eq!(store.outbox(&id), rows);
        assert!(!store.has_account_files(stage), "nothing staged left: {read:?} {write:?}");
        assert!(s.account(&id).is_some());
        let new = s.run("account.useGraph", &json!({"account":id})).unwrap()["account"].as_str().unwrap().to_owned();
        assert_eq!(new, id, "the same id: its keys and drafts go with it");
        assert_eq!(store.outbox(&new), rows);
        for row in &rows {
            assert_eq!(store.outbox_raw(&new, row.id).unwrap(), row.id.to_le_bytes());
        }
        assert!(!store.has_account_files(stage));
        let reopened = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
        assert_eq!(reopened.outbox.len(), 2);
        assert!(reopened.outbox.iter().all(|(account, _)| account == &new));
    }
    // Committed, the Outbox not put back in place (a write failing): still staged, it's put back
    // at the next start.
    let store = mailcraft_store::Store::failing();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = add(&mut s, json!({"email":"queue@example.org","oauth":"microsoft"}));
    let rows = [7, 8].map(|id| mailcraft_store::OutboxItem { id, sent_folder: Some("Sent".into()), ..Default::default() });
    for row in &rows {
        store.outbox_add(&id, row, &row.id.to_le_bytes()).unwrap();
    }
    store.fail(None, Some("a1/outbox/8.json"));
    assert_eq!(s.run("account.useGraph", &json!({"account":id})).unwrap()["account"], json!(id));
    store.fail(None, None);
    assert!(store.load_accounts().unwrap()[0].graph.is_some(), "moved");
    assert!(store.has_account_files(stage), "kept aside");
    let reopened = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    let back: Vec<u64> = reopened.outbox.iter().map(|(_, i)| i.id).collect();
    assert_eq!(back, [7, 8]);
    assert!(reopened.outbox.iter().all(|(_, i)| i.sent_folder.is_none()), "Graph files its own sent copy");
    assert!(!store.has_account_files(stage), "let go once back");
}

#[test]
fn a_missing_source_and_an_active_delivery_stop_graph_conversion() {
    let store = mailcraft_store::Store::memory();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = add(&mut s, json!({"email":"queue@example.org","oauth":"microsoft"}));
    let item = mailcraft_store::OutboxItem { id: 5, ..Default::default() };
    store.outbox_add(&id, &item, b"unsent").unwrap();
    let active = store.use_outbox(&id, false).unwrap();
    assert!(s.run("account.useGraph", &json!({"account":id})).is_err());
    drop(active);
    store.outbox_outcome_unwritten(&id, item.id);
    assert!(s.run("account.useGraph", &json!({"account":id})).is_err());
    // Refused, the account and its queue are as they were, under the same id, nothing staged.
    assert!(store.load_accounts().unwrap()[0].graph.is_none());
    assert_eq!(store.outbox(&id), std::slice::from_ref(&item));
    assert!(!store.has_account_files("a1+to-graph"));
    let damaged = mailcraft_store::Store::memory_from(store.snapshot(|p| !p.ends_with("/5.eml")));
    let mut reopened = Session::open(Some(damaged.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    reopened.oauth_available = vec!["microsoft".into()];
    assert!(reopened.run("account.useGraph", &json!({"account":id})).is_err());
    assert!(damaged.load_accounts().unwrap()[0].graph.is_none());
    assert!(damaged.snapshot(|p| p.ends_with("/5.json")).len() == 1);
}

#[test]
fn an_interrupted_graph_conversion_only_sends_from_the_committed_account() {
    let store = mailcraft_store::Store::memory();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let old = add(&mut s, json!({"email":"queue@example.org","oauth":"microsoft"}));
    let item = mailcraft_store::OutboxItem { id: 9, ..Default::default() };
    store.outbox_add(&old, &item, b"unsent").unwrap();
    // A process stopped after staging, before it could publish the new account list.
    store.stage_outbox(&old, "a2").unwrap();
    let mut reopened = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    reopened.oauth_available = vec!["microsoft".into()];
    assert_eq!(reopened.outbox.len(), 1);
    assert_eq!(reopened.outbox[0].0, old);
    let new = reopened.run("account.useGraph", &json!({"account":old})).unwrap()["account"].as_str().unwrap().to_owned();
    assert_ne!(new, "a2", "an interrupted stage is never reused");
    let mut reopened = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_eq!(reopened.outbox.len(), 1);
    assert_eq!(reopened.outbox[0], (new.clone(), item));
    let unrelated = add(&mut reopened, json!({"email":"other@example.org","password":"pw"}));
    assert_ne!(unrelated, "a2");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn graph_conversion_reopens_the_replacement_queue_from_a_real_data_file() {
    let root = std::env::temp_dir().join(format!("mailcraft-graph-packed-{}", std::process::id()));
    let files = root.join("files");
    let store = mailcraft_store::Store::open_packed(root.join("data"), &files).unwrap();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    s.oauth_available = vec!["microsoft".into()];
    let id = add(&mut s, json!({"email":"queue@example.org","oauth":"microsoft"}));
    let item = mailcraft_store::OutboxItem { id: 44, recipients: vec!["undisclosed@example.org".into()], ..Default::default() };
    store.outbox_add(&id, &item, b"original message").unwrap();
    s.oauth_available = vec!["microsoft".into()];
    let new = s.run("account.useGraph", &json!({"account":id})).unwrap()["account"].as_str().unwrap().to_owned();
    drop(s);
    drop(store);
    let store = mailcraft_store::Store::open_packed(root.join("data"), &files).unwrap();
    let reopened = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_eq!(reopened.outbox, vec![(new.clone(), item)]);
    assert_eq!(store.outbox_raw(&new, 44).unwrap(), b"original message");
    drop(reopened);
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
