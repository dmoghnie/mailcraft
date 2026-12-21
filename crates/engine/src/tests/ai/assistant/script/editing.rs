//! A chat editing a script it kept itself (issue #227): no `inspect-script` round trip while
//! what's kept is what it kept last, and a refusal once anyone else changed it.

use super::*;

/// The kept script named `name`, as `script.list` gives it.
fn kept(s: &mut Session, name: &str) -> Value {
    let all = s.run("script.list", &json!({})).unwrap();
    all["scripts"].as_array().unwrap().iter().find(|k| k["name"] == name).cloned().unwrap_or_else(|| panic!("{name} is kept"))
}

fn keep(code: &str) -> Value {
    json!({"name": "unread_count", "about": "How many messages are unread", "script": code})
}

fn edit(code: &str) -> Value {
    let mut v = keep(code);
    v["replace"] = json!(true);
    v
}

/// The model proposes `input` to `keep_script`: the question after it, when it was refused
/// (what it was told), or none when it waits for the person.
fn proposed(s: &mut Session, q: u64, input: Value) -> Option<(u64, String)> {
    calls(s, q, "", &[("keep_script", input)]);
    let mut asked = questions(s);
    let (q, asked) = asked.pop()?;
    let said = results(&asked).remove(0);
    assert!(said.error, "refused: {}", said.content);
    Some((q, said.content))
}

/// The person approves what chat `c` proposed: the question that follows.
fn approved(s: &mut Session, c: &str) -> u64 {
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    question(s).0
}

/// A chat that kept a script, the person having approved it: the session, the chat, and the
/// question its model is asked next.
fn kept_by_the_chat(name: &str) -> (Session, String, u64) {
    let mut s = ready(name);
    scripts_on(&mut s);
    let c = send(&mut s, None, "Keep a script that counts my unread mail");
    let (q, _) = question(&mut s);
    assert!(proposed(&mut s, q, keep("find_messages(#{query: \"is:unread\"}).total")).is_none(), "it waits for the person");
    let q = approved(&mut s, &c);
    (s, c, q)
}

/// An edit right after keeping needs no revision: the chat knows what it kept. Nor does the
/// next one, though the revision changed with the first; and a revision it read before its
/// own edits, now stale, is let pass.
#[test]
fn an_edit_right_after_keeping_needs_no_inspection() {
    let (mut s, c, q) = kept_by_the_chat("kept-own-edit");
    assert!(proposed(&mut s, q, edit("find_messages(#{query: \"is:unread\", limit: 1}).total")).is_none(), "proposed, not refused");
    let run = chat(&mut s, &c)["chat"]["runs"].as_array().unwrap().last().cloned().unwrap();
    assert_eq!((run["tool"].as_str(), run["state"].as_str()), (Some("keep_script"), Some("proposed")));
    assert_eq!(run["what"], "Update the script unread_count: How many messages are unread");
    let q = approved(&mut s, &c);
    assert_eq!(kept(&mut s, "unread_count")["code"], "find_messages(#{query: \"is:unread\", limit: 1}).total");
    // Again, with nothing read in between: the definition it knows is its own last edit.
    assert!(proposed(&mut s, q, edit("find_messages(#{query: \"is:unread\", limit: 2}).total")).is_none());
    let q = approved(&mut s, &c);
    // The revision of its first version, which two edits since made stale.
    let mut stale = edit("find_messages(#{query: \"is:unread\", limit: 3}).total");
    stale["revision"] = json!("0".repeat(64));
    assert!(proposed(&mut s, q, stale).is_none(), "its own script: the latest revision is used");
    approved(&mut s, &c);
    assert_eq!(kept(&mut s, "unread_count")["code"], "find_messages(#{query: \"is:unread\", limit: 3}).total");
}

/// Changed by someone else since the chat kept it (the person, in its editor), an edit is
/// refused, with or without the revision the chat knew: it reads the script again first.
#[test]
fn an_edit_of_a_script_someone_else_changed_is_refused() {
    let (mut s, c, q) = kept_by_the_chat("kept-concurrent-edit");
    let theirs = "find_messages(#{query: \"is:unread\", folder: \"inbox\"}).total";
    s.run("script.save", &json!({"name": "unread_count", "about": "How many messages are unread", "code": theirs})).unwrap();
    let (q, why) = proposed(&mut s, q, edit("1")).expect("refused");
    assert!(why.contains("Read the saved definition with inspect-script"), "{why}");
    let mut stale = edit("1");
    stale["revision"] = json!("0".repeat(64));
    let (q, why) = proposed(&mut s, q, stale).expect("refused");
    assert!(why.contains("The saved script changed or its revision is invalid"), "{why}");
    assert_eq!(kept(&mut s, "unread_count")["code"], theirs, "theirs is kept");
    // Read again, it's edited from what's there now.
    calls(&mut s, q, "", &[("inspect-script", json!({"name": "unread_count"}))]);
    let (q, asked) = question(&mut s);
    let read: Value = serde_json::from_str(&results(&asked)[0].content).unwrap();
    assert_eq!(read["definition"]["code"], theirs);
    let mut fresh = edit("2");
    fresh["revision"] = read["revision"].clone();
    assert!(proposed(&mut s, q, fresh).is_none());
    approved(&mut s, &c);
    assert_eq!(kept(&mut s, "unread_count")["code"], "2");
}

/// Changed by someone else between the chat's proposal and the person's approval, the edit
/// isn't made: theirs is kept.
#[test]
fn an_edit_overtaken_before_its_approval_is_not_made() {
    let (mut s, c, q) = kept_by_the_chat("kept-overtaken-edit");
    assert!(proposed(&mut s, q, edit("1")).is_none());
    s.run("script.save", &json!({"name": "unread_count", "about": "How many messages are unread", "code": "3"})).unwrap();
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert_eq!(kept(&mut s, "unread_count")["code"], "3");
    let run = chat(&mut s, &c)["chat"]["runs"].as_array().unwrap().last().cloned().unwrap();
    assert_eq!(run["state"], "failed", "{run}");
}

/// A script the chat didn't keep (MailCraft's own, another chat's) is still read first; and
/// one another chat kept is not this chat's own.
#[test]
fn a_script_the_chat_did_not_keep_is_read_first() {
    let (mut s, _, q) = kept_by_the_chat("kept-others-edit");
    let tidy = json!({"name": "tidy", "about": "Tidies", "script": "1", "replace": true});
    let (_, why) = proposed(&mut s, q, tidy).expect("refused");
    assert!(why.contains("Read the saved definition with inspect-script"), "{why}");
    send(&mut s, None, "Change the unread count");
    let other = questions(&mut s).pop().expect("the other chat's question").0;
    let (_, why) = proposed(&mut s, other, edit("1")).expect("refused");
    assert!(why.contains("Read the saved definition with inspect-script"), "another chat's: {why}");
}
