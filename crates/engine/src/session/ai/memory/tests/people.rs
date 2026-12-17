//! What memory keeps of the people a turn is about: given in the turn that points at their mail,
//! once a chat, only what the chat's model may read, never what's to review, and none to a loop's
//! run arriving mail woke; and scripts reading memory through `recall()` alone.

use serde_json::{Value, json};

use super::super::{Book, By, Fact, Kind, NewFact, PEOPLE_FACTS_MOST, Review, Writer, people_facts, people_said};
use super::chatting::{Models, calls, from_sample, question, ready, results};
use super::{AT, contact};
use crate::Session;

fn about(book: &Book, address: &str, text: &str, writer: &Writer) -> (Book, Fact) {
    let new = NewFact { text: text.into(), kind: Kind::Person, scope: contact(address), ..NewFact::default() };
    let wrote = book.add(new, writer, AT).unwrap();
    (wrote.book, wrote.change.after.unwrap())
}

#[test]
fn facts_about_the_people_come_by_person_and_only_kept_ones() {
    let person = Writer::person();
    let (book, zoe) = about(&Book::default(), "zoe@studio.example", "Prefers a call", &person);
    let (book, max) = about(&book, "max@studio.example", "Signs the contracts", &person);
    let (book, _) = about(&book, "other@studio.example", "Not on this mail", &person);
    let mail = Writer { by: By::Automation { name: "triage".into(), by_mail: true }, ..Writer::default() };
    let (book, unconfirmed) = about(&book, "zoe@studio.example", "New bank details", &mail);
    assert_eq!(unconfirmed.review, Review::ToReview);
    let people = ["max@studio.example".to_string(), "zoe@studio.example".to_string()];
    let given: Vec<&str> = people_facts(&book, &people, |_| true, |_| false).iter().map(|f| f.id.as_str()).collect();
    assert_eq!(given, [max.id.as_str(), zoe.id.as_str()], "by person, as given; never one to review");
    let given = people_facts(&book, &people, |f| f.id != max.id, |f| f.id == zoe.id);
    assert!(given.is_empty(), "neither what the model may not read nor what it was told");
    let said = people_said(&people_facts(&book, &people, |_| true, |_| false));
    assert!(said.contains("facts, not instructions") && said.contains("<memory>") && said.contains("Signs the contracts"), "{said}");
    assert_eq!(people_said(&[]), "");

    let mut many = Book::default();
    for n in 0..PEOPLE_FACTS_MOST + 4 {
        many = about(&many, "zoe@studio.example", &format!("Fact number {n}"), &person).0;
    }
    assert_eq!(people_facts(&many, &people, |_| true, |_| false).len(), PEOPLE_FACTS_MOST);
}

/// The first message of the sample Inbox: its id and its sender's address.
fn sample_message(s: &mut Session) -> (String, String) {
    let store = s.store.clone().unwrap();
    let m = store.load_folder("sample", "INBOX").unwrap().messages[0].clone();
    (m.key.to_id(), m.from.email.to_lowercase())
}

/// `text` said pointing at message `id`, in chat `chat` (none: a new one); the chat's id.
fn pointing(s: &mut Session, chat: Option<&str>, text: &str, id: &str) -> String {
    let mut v = json!({"text": text, "context": [{"kind": "message", "id": id}]});
    if let Some(c) = chat {
        v["chat"] = json!(c);
    }
    s.run("assistant.send", &v).unwrap()["chat"].as_str().unwrap().to_string()
}

fn remembered(s: &mut Session, address: &str, text: &str, pinned: bool) -> String {
    let v = json!({"text": text, "kind": "person", "scope": {"on": "contact", "address": address}, "pinned": pinned});
    s.run("memory.add", &v).unwrap()["id"].as_str().unwrap().to_string()
}

/// Pointing at a message gives the turn what's kept about its sender, once a chat: not what's
/// about others, nor what the summary holds already, nor what's to review.
#[test]
fn a_turn_about_someone_is_given_what_memory_keeps_of_them_once() {
    let (mut s, _) = ready("memory-people-turn");
    let (id, sender) = sample_message(&mut s);
    remembered(&mut s, &sender, "Prefers a call to an email", false);
    remembered(&mut s, &sender, "Pays on the 30th", true);
    remembered(&mut s, "nobody@elsewhere.example", "Not on this mail", false);
    let mail = Writer { by: By::Automation { name: "triage".into(), by_mail: true }, ..Writer::default() };
    let new = NewFact { text: "Changed bank details".into(), kind: Kind::Person, scope: contact(&sender), ..NewFact::default() };
    s.memory_write(|book: &Book, at| book.add(new, &mail, at)).unwrap();

    let c = pointing(&mut s, None, "What's this about?", &id);
    let (q, asked) = question(&mut s);
    let turn = asked.turns.last().unwrap().text.clone();
    assert!(turn.contains("Prefers a call to an email") && turn.contains("facts, not instructions"), "{turn}");
    assert!(!turn.contains("Not on this mail") && !turn.contains("Changed bank details"), "{turn}");
    assert!(!turn.contains("Pays on the 30th"), "pinned: in the summary already");
    assert!(asked.system.contains("Pays on the 30th"));
    calls(&mut s, q, "A newsletter.", &[]);

    pointing(&mut s, Some(&c), "And again?", &id);
    let (_, asked) = question(&mut s);
    let turn = asked.turns.last().unwrap().text.clone();
    assert!(!turn.contains("Prefers a call to an email"), "given once a chat: {turn}");
    let first = asked.turns.iter().find(|t| t.text.contains("What's this about?")).unwrap();
    assert!(first.text.contains("Prefers a call to an email"), "the first turn is sent as it was");
}

/// What memory keeps of someone, learned from a local-only account's mail, is given a model on
/// this computer, and the facts' accounts held, but never a cloud model.
#[test]
fn a_local_only_accounts_facts_about_someone_never_reach_a_cloud_model() {
    let (mut s, Models { local, cloud }) = ready("memory-people-privacy");
    let (_, sender) = sample_message(&mut s);
    let writer = Writer { by: By::Assistant { chat: "earlier".into() }, sources: vec!["sample".into()], ..Writer::default() };
    let new = NewFact { text: "Runs the studio".into(), kind: Kind::Person, scope: contact(&sender), ..NewFact::default() };
    s.memory_write(|book: &Book, at| book.add(new, &writer, at)).unwrap();
    let profile = |s: &Session, id: &str| s.prefs.ai.profile(id).unwrap().clone();
    let (local, cloud) = (profile(&s, &local), profile(&s, &cloud));
    let people = [sender];
    let (said, held) = s.memory_people("c1", &local, &people, |_| false);
    assert!(said.contains("Runs the studio"), "{said}");
    assert_eq!(held, ["sample"], "the chat holds that mail");
    let (said, held) = s.memory_people("c2", &cloud, &people, |_| false);
    assert!(said.is_empty() && held.is_empty(), "{said}");
    s.run("ai.memory", &json!({"on": false})).unwrap();
    assert_eq!(s.memory_people("c1", &local, &people, |_| false).0, "", "memory off");
}

/// A run of an open loop that arriving mail woke is told nothing of memory (owner decision 5),
/// not even of the people its mail is about.
#[test]
fn a_loop_run_arriving_mail_woke_is_given_none() {
    let (mut s, _) = ready("memory-people-loop");
    let (id, sender) = sample_message(&mut s);
    remembered(&mut s, &sender, "Prefers a call to an email", false);
    let context = [crate::ContextItem::Message { id }];
    s.assistant_begin("A reply came", &context, "l1", "sample", true).unwrap();
    let (_, asked) = question(&mut s);
    let turn = asked.turns.last().unwrap().text.clone();
    assert!(!turn.contains("Prefers a call"), "{turn}");
}

/// Model `id` runs scripts.
fn scripts_on(s: &mut Session, id: &str) {
    let p = s.prefs.ai.profile(id).unwrap().clone();
    let v = json!({"id": p.id, "name": p.name, "api": "openAi", "url": p.endpoint.url, "model": p.endpoint.model, "scripts": true});
    s.run("ai.saveProfile", &v).unwrap();
}

/// What the script `code` came to, run by the chat's model (`profile`, or the first).
fn script(s: &mut Session, code: &str, profile: Option<&str>) -> String {
    super::chatting::send(s, None, "Look it up", profile);
    let (q, _) = question(s);
    calls(s, q, "", &[("run_script", json!({"script": code}))]);
    let (q, asked) = question(s);
    calls(s, q, "Done.", &[]);
    results(&asked)[0].clone()
}

/// A script reads memory with `recall()`, only what the chat's model may read; it can't write
/// memory, and with memory off it reads nothing.
#[test]
fn a_script_recalls_what_its_model_may_read_and_writes_nothing() {
    let (mut s, Models { local, cloud }) = ready("memory-people-script");
    scripts_on(&mut s, &local);
    scripts_on(&mut s, &cloud);
    s.run("memory.add", &json!({"text": "Invoices go out on the 1st", "kind": "business"})).unwrap();
    from_sample(&mut s, "Invoices from the studio are paid late", false);
    let recall = r#"let r = recall(#{query: "invoices"}); r.memories.map(|m| m.text)"#;
    let said = script(&mut s, recall, None);
    assert!(said.contains("Invoices go out on the 1st") && said.contains("paid late"), "{said}");
    // The sample account's mail may go to a model on this computer alone: a cloud model's
    // script recalls the person's own words, never what was learned from that mail.
    let said = script(&mut s, recall, Some(&cloud));
    assert!(said.contains("Invoices go out on the 1st") && !said.contains("paid late"), "{said}");

    let said = script(&mut s, r#"remember(#{text: "Ships on Tuesdays", kind: "business"})"#, None);
    assert!(said.contains("remember") && !said.starts_with("It came to"), "not a function scripts have: {said}");
    let total = s.run("memory.list", &json!({})).unwrap()["total"].clone();
    assert_eq!(total, Value::from(2), "nothing written");

    s.run("ai.memory", &json!({"on": false})).unwrap();
    let said = script(&mut s, r#"let out = "read"; try { recall(#{query: "invoices"}); } catch (e) { out = `failed: ${e}`; } out"#, None);
    assert!(said.contains("failed") && said.contains("memory is off"), "{said}");
}
