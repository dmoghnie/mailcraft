//! The arrival feed (`mail_arrivals`, design G): only the keys of what came into an Inbox and
//! was left there for automations, only of the accounts agents read as it's read, and a cursor
//! from elsewhere answered `reset` with what came since a time.

use mailcraft_model::MessageKey;
use mailcraft_model::organize::{Condition, Rule, RuleAction};
use serde_json::{Value, json};

use crate::Session;
use crate::tests::{NOW, file_in, sample_session};

/// A message come into the sample's Inbox from `from`, as the network layer files one.
fn arrive(s: &mut Session, from: &str, subject: &str) -> MessageKey {
    let store = s.store.clone().unwrap();
    let st = store.load_folder("sample", "INBOX").unwrap();
    let uid = st.messages.iter().map(|m| m.key.uid).max().unwrap_or(0) + 1;
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: st.validity, uid };
    let raw = format!(
        "From: {from}\r\nTo: riley@studio.example\r\nSubject: {subject}\r\nDate: Mon, 16 Nov 2026 09:00:00 +0000\r\nMessage-ID: <a{uid}@friends.example>\r\n\r\nHello.\r\n"
    );
    let summary = mailcraft_mime::summary_from_full(raw.as_bytes(), key, mailcraft_model::Flags::default(), 0, NOW);
    file_in(s, summary, Some(raw.as_bytes()))
}

fn arrivals(s: &mut Session, args: Value) -> Value {
    s.agent_read("mail_arrivals", &args).unwrap()
}

fn keys(v: &Value) -> Vec<String> {
    v["keys"].as_array().unwrap().iter().map(|k| k.as_str().unwrap().to_string()).collect()
}

#[test]
fn new_mail_is_told_of_by_its_key_alone() {
    let mut s = sample_session("arrivals-told");
    let start = arrivals(&mut s, json!({}));
    assert_eq!((keys(&start).len(), &start["reset"], &start["live"]), (0, &json!(false), &json!(true)), "{start}");
    let first = arrive(&mut s, "Ana Lima <ana@friends.example>", "Rushes are up");
    let second = arrive(&mut s, "Ana Lima <ana@friends.example>", "And the stills");

    let told = arrivals(&mut s, json!({"cursor": start["cursor"]}));
    assert_eq!(keys(&told), [first.to_id(), second.to_id()], "{told}");
    let entry = told.as_object().unwrap();
    assert!(entry.keys().all(|k| ["keys", "cursor", "reset", "live", "more"].contains(&k.as_str())), "keys, and nothing of the mail: {told}");
    // Page by page, then nothing new.
    let one = arrivals(&mut s, json!({"cursor": start["cursor"], "limit": 1}));
    assert_eq!((keys(&one), &one["more"]), (vec![first.to_id()], &json!(true)), "{one}");
    let two = arrivals(&mut s, json!({"cursor": one["cursor"], "limit": 1}));
    assert_eq!((keys(&two), &two["more"]), (vec![second.to_id()], &json!(false)), "{two}");
    let none = arrivals(&mut s, json!({"cursor": told["cursor"]}));
    assert!(keys(&none).is_empty() && none["cursor"] == told["cursor"], "{none}");
}

#[test]
fn a_kept_accounts_arrivals_are_not_given() {
    let mut s = sample_session("arrivals-kept");
    let start = arrivals(&mut s, json!({}));
    arrive(&mut s, "Ana Lima <ana@friends.example>", "Rushes are up");
    s.prefs.agents_hidden.push("sample".into());
    let kept = arrivals(&mut s, json!({"cursor": start["cursor"]}));
    assert!(keys(&kept).is_empty(), "kept since it came: left out too: {kept}");
    let since = arrivals(&mut s, json!({"cursor": "1.0", "since": 0}));
    assert!(keys(&since).is_empty(), "nor found in its Inbox: {since}");
    s.prefs.agents_hidden.clear();
    assert_eq!(keys(&arrivals(&mut s, json!({"cursor": start["cursor"]}))).len(), 1);
}

#[test]
fn what_blocked_senders_and_rules_took_is_not_fed() {
    let mut s = sample_session("arrivals-filtered");
    s.prefs.blocked_senders.insert("spam@junk.example".into());
    s.rules.push(Rule {
        name: "Invoices".into(),
        enabled: true,
        account: None,
        filter: Condition::all(vec![Condition::subject("invoice")]),
        actions: vec![RuleAction::MoveTo("Projects".into())],
        stop: true,
        sent: false,
    });
    let start = arrivals(&mut s, json!({}));
    arrive(&mut s, "Spam <spam@junk.example>", "Win a prize");
    arrive(&mut s, "Shop <shop@friends.example>", "Your invoice");
    let left = arrive(&mut s, "Ana Lima <ana@friends.example>", "Rushes are up");
    let told = arrivals(&mut s, json!({"cursor": start["cursor"]}));
    assert_eq!(keys(&told), [left.to_id()], "{told}");
}

#[test]
fn another_sessions_cursor_is_reset_and_caught_up_since_a_time() {
    let mut s = sample_session("arrivals-reset");
    let start = arrivals(&mut s, json!({}));
    let came = arrive(&mut s, "Ana Lima <ana@friends.example>", "Rushes are up");
    let (epoch, _) = start["cursor"].as_str().unwrap().split_once('.').unwrap();
    let other = format!("{}.0", epoch.parse::<i64>().unwrap() + 1);

    let reset = arrivals(&mut s, json!({"cursor": other}));
    assert_eq!((&reset["reset"], keys(&reset).len()), (&json!(true), 0), "no time said, nothing found: {reset}");
    let caught = arrivals(&mut s, json!({"cursor": other, "since": NOW - 60}));
    assert_eq!(reset["cursor"], caught["cursor"]);
    assert_eq!((&caught["reset"], keys(&caught)), (&json!(true), vec![came.to_id()]), "{caught}");
    // Following the cursor it gave: nothing again.
    let after = arrivals(&mut s, json!({"cursor": caught["cursor"]}));
    assert_eq!((&after["reset"], keys(&after).len()), (&json!(false), 0), "{after}");

    // MailCraft closed: no live feed, the Inboxes only.
    let here = s.agent_read_here("mail_arrivals", &json!({"cursor": start["cursor"], "since": NOW - 60})).unwrap();
    assert_eq!((&here["live"], keys(&here)), (&json!(false), vec![came.to_id()]), "{here}");
    assert!(here.get("cursor").is_none(), "{here}");
}

#[test]
fn the_feed_keeps_the_newest_and_says_when_it_let_some_go() {
    let mut s = sample_session("arrivals-ring");
    let start = arrivals(&mut s, json!({}));
    let key = arrive(&mut s, "Ana Lima <ana@friends.example>", "Rushes are up");
    // As many again as the feed keeps (1,000).
    let many = vec![key.clone(); 1_000];
    s.arrivals.arrived(&many);
    let lost = arrivals(&mut s, json!({"cursor": start["cursor"]}));
    assert_eq!((&lost["reset"], keys(&lost).len(), &lost["more"]), (&json!(true), 50, &json!(true)), "{lost}");
}

#[test]
fn a_junk_cursor_is_refused() {
    let mut s = sample_session("arrivals-junk");
    let head = arrivals(&mut s, json!({}))["cursor"].as_str().unwrap().to_string();
    let (epoch, _) = head.split_once('.').unwrap();
    let ahead = format!("{epoch}.99");
    let long = "9".repeat(10_000);
    for junk in [json!(5), json!(""), json!("."), json!("abc"), json!("1.2.3"), json!("-1.-1"), json!(ahead), json!(long), json!([1])] {
        assert!(s.agent_read("mail_arrivals", &json!({"cursor": junk})).is_err(), "{junk}");
    }
    for since in [json!("yesterday"), json!(1.5), json!({})] {
        assert!(s.agent_read("mail_arrivals", &json!({"since": since})).is_err(), "{since}");
    }
    // Numbers past what's sane are taken as limits, not failed on.
    let v = s.agent_read("mail_arrivals", &json!({"since": i64::MIN, "limit": u64::MAX})).unwrap();
    assert!(keys(&v).len() <= 50, "{v}");
}
