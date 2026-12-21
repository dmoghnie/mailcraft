//! Gap 24: rules on any header by its name, on mail as it arrives over IMAP. Told the names the
//! rules look at, the sync keeps those headers on the list's entries (only those, few and
//! short, never all of a message's), and the rules match what was kept.

use mailcraft_model::organize::{Condition, KEPT_HEADER_CHARS, KEPT_HEADERS, Rule, RuleAction, TextOp};

use super::*;

fn acme_rule() -> Rule {
    let mailer = Condition::Header { name: "X-Mailer".into(), value: "acme".into(), op: TextOp::Contains };
    Rule {
        name: "Acme".into(),
        enabled: true,
        account: None,
        filter: Condition::all(vec![mailer]),
        actions: vec![RuleAction::MarkRead],
        stop: false,
        sent: false,
    }
}

/// The header a rule names is kept from the folder's listing, nothing ahead downloaded; mail
/// without it, and the headers no rule names, aren't kept. Mail arriving later with the header
/// hundreds of times, long and with control characters in it, keeps a few, short and on one line.
#[test]
fn arriving_mail_keeps_the_headers_rules_name() {
    let st = State::new();
    let acme = b"From: Acme <alerts@monitor.example>\r\nTo: me@studio.example\r\nSubject: Disk almost full\r\n\
X-Mailer: Acme\r\n Monitor 2\r\nX-Secret: never kept\r\n\r\nNearly full.\r\n";
    {
        let mut s = st.lock().unwrap();
        s.add_raw("INBOX", acme.to_vec());
        s.add("INBOX", "Plain", &[]);
    }
    let imap_port = serve_tcp(&st);
    let store = store("rule-headers");
    crate::fakes::fake_dav::looked_for_today(&store, "a1");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    // The listing alone: nothing downloaded ahead.
    pool.submit(Job::SetSync { messages: 50, offline: 0, offline_mb: 0 });
    pool.submit(Job::KeepHeaders { names: vec!["X-Mailer".into(), "x-spam".into(), "not a name:".into()] });
    pool.submit(Job::Start { account: imap_account(imap_port, 1), password: Some(Secret("pw".into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert_eq!(&*store.kept_headers(), ["x-mailer".to_string(), "x-spam".to_string()], "header names only");

    let rule = acme_rule();
    let inbox = store.load_folder("a1", "INBOX").unwrap();
    let alert = inbox.messages.iter().find(|m| m.subject == "Disk almost full").unwrap();
    assert!(!store.has_body(&alert.key), "from the listing");
    assert_eq!(alert.headers, [("x-mailer".to_string(), "Acme Monitor 2".to_string())], "only what rules name, unfolded");
    assert!(rule.matches(alert));
    let plain = inbox.messages.iter().find(|m| m.subject == "Plain").unwrap();
    assert!(plain.headers.is_empty() && !rule.matches(plain));
    // Each read for both names: one it hasn't is known missing, so "not" a test on it matches.
    assert!(plain.header_read("X-Mailer") && plain.header_read("x-spam") && alert.header_read("x-spam"));
    assert!(Condition::Not { of: Box::new(rule.filter.clone()) }.matches(plain));

    // Hostile mail arriving: the header many times over, long, with control characters.
    let mut junk = b"From: x@junk.example\r\nSubject: Junk\r\n".to_vec();
    for i in 0..KEPT_HEADERS * 2 {
        junk.extend_from_slice(format!("X-Mailer: acme {i} \x01{}\x7f\r\n\t more\r\n", "z".repeat(600)).as_bytes());
    }
    junk.extend_from_slice(b"\r\nbody\r\n");
    st.lock().unwrap().add_raw("INBOX", junk);
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    eventually("the junk synced", || store.load_folder("a1", "INBOX").unwrap().messages.iter().any(|m| m.subject == "Junk"));
    let inbox = store.load_folder("a1", "INBOX").unwrap();
    let junk = inbox.messages.iter().find(|m| m.subject == "Junk").unwrap();
    assert_eq!(junk.headers.len(), KEPT_HEADERS);
    assert!(junk.headers.iter().all(|(n, v)| n == "x-mailer" && v.chars().count() <= KEPT_HEADER_CHARS && !v.chars().any(char::is_control)));
    assert!(rule.matches(junk));

    // Rules naming no header any more: none kept on what comes next.
    pool.submit(Job::KeepHeaders { names: Vec::new() });
    st.lock().unwrap().add_raw("INBOX", acme.to_vec());
    pool.submit(Job::SyncFolder { account: "a1".into(), folder: "INBOX".into() });
    eventually("the second alert synced", || {
        store.load_folder("a1", "INBOX").unwrap().messages.iter().filter(|m| m.subject == "Disk almost full").count() == 2
    });
    let inbox = store.load_folder("a1", "INBOX").unwrap();
    assert_eq!(inbox.messages.iter().filter(|m| m.subject == "Disk almost full" && m.headers.is_empty()).count(), 1);
    pool.submit(Job::Remove { account: "a1".into() });
}
