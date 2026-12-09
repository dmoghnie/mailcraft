//! A digest of one account's mail: asked for, or made by itself as chosen; the other accounts'
//! mail left out of it, and an account that isn't there refused.

use super::*;
use mailcraft_model::Folder;

/// A message about `subject` arriving now in the Inbox of `account`, as uid `uid`.
fn arrives_in(s: &mut Session, account: &str, uid: u32, subject: &str) -> MessageKey {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    (m.key.account, m.key.folder, m.key.uid) = (account.into(), "INBOX".into(), uid);
    m.subject = subject.into();
    m.message_id = format!("<digest-{account}-{uid}@x.example>");
    (m.flags.seen, m.bulk, m.date, m.received, m.preview) = (false, false, s.clock.now, s.clock.now, format!("About {subject}"));
    file_in(s, m, None)
}

/// A second account, on a server, with an Inbox, whose mail may go to local models.
fn second_account(s: &mut Session) -> String {
    let id = s.run("account.add", &json!({"email": "riley@home.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox =
        Folder { account: id.clone(), path: "INBOX".into(), delimiter: Some('/'), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox] });
    s.run("ai.allow", &json!({"account": id, "reach": "local"})).unwrap();
    s.take_jobs();
    id
}

/// The question a digest asked for with `params` puts to the model.
fn question(s: &mut Session, params: Value) -> String {
    s.run("mail.digest", &params).unwrap();
    let (_, _, _, chat) = asked(s).pop().expect("a question");
    chat.turns[0].text.clone()
}

#[test]
fn a_digest_of_one_account_holds_only_its_mail() {
    let mut s = ready("ai-digest-one-account");
    let home = second_account(&mut s);
    arrives_in(&mut s, "sample", 810, "Sign the contract");
    arrives_in(&mut s, &home, 1, "Weekend plans");
    s.take_jobs();

    let both = question(&mut s, json!({}));
    assert!(both.contains("Subject: Sign the contract") && both.contains("Subject: Weekend plans"), "every account's: {both}");

    let one = question(&mut s, json!({"account": home}));
    assert!(one.contains("Subject: Weekend plans") && !one.contains("Sign the contract"), "that account's alone: {one}");
    assert_eq!(shown(&mut s)["account"], home.as_str(), "the digest says whose mail it went over");

    let other = question(&mut s, json!({"account": "sample", "hours": 12}));
    assert!(other.contains("Subject: Sign the contract") && !other.contains("Weekend plans"), "{other}");

    // Null is every account's; an account that isn't there is refused.
    let null = question(&mut s, json!({"account": null}));
    assert!(null.contains("Sign the contract") && null.contains("Weekend plans"), "{null}");
    assert!(matches!(s.run("mail.digest", &json!({"account": "gone"})), Err(CmdError::Params(_))));
    assert!(asked(&mut s).is_empty());
}

#[test]
fn the_account_chosen_for_the_digest_is_kept_and_used_by_itself() {
    let mut s = ready("ai-digest-account-chosen");
    let home = second_account(&mut s);
    assert!(matches!(s.run("ai.digestWhen", &json!({"when": "mornings", "account": "gone"})), Err(CmdError::Params(_))));
    assert_eq!(s.prefs.ai.digest_account, None, "nothing saved from a refused choice");
    let v = s.run("ai.digestWhen", &json!({"when": "mornings", "account": home})).unwrap();
    assert_eq!(v["account"], home.as_str(), "{v}");
    assert_eq!(s.prefs.ai.digest_account.as_deref(), Some(home.as_str()));

    // The next Monday at 08:30, with mail in both Inboxes since 07:00.
    let today = s.clock.local_day(s.clock.now);
    let monday = today + i64::from((7 - mailcraft_model::dates::weekday_index(today)) % 7);
    s.clock.now = s.clock.midnight(monday) + 7 * 3600;
    arrives_in(&mut s, "sample", 820, "Sign the contract");
    arrives_in(&mut s, &home, 2, "Weekend plans");
    s.take_jobs();
    s.clock.now += 90 * 60;
    s.tick();
    let (_, _, _, chat) = asked(&mut s).pop().expect("made by itself");
    let q = &chat.turns[0].text;
    assert!(q.contains("Subject: Weekend plans") && !q.contains("Sign the contract"), "the chosen account's alone: {q}");

    // Every account again: absent is every account's.
    s.run("ai.digestWhen", &json!({"when": "mornings"})).unwrap();
    assert_eq!(s.prefs.ai.digest_account, None);
}
