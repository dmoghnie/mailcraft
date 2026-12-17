//! Commitments: the model's answer read into [`Found`] as hostile, the schema it fills matching
//! that struct, a kept commitment made sound, and which question about mail goes next.

use proptest::prelude::*;
use serde_json::{Value, json};

use super::*;
use crate::dates;

fn item(who: &str, what: &str, due: Value) -> Value {
    json!({"who": who, "kind": "promise", "what": what, "due": due, "person": "Dana"})
}

#[test]
fn an_answer_is_read_into_what_was_found() {
    let answer = json!({"items": [
        item("them", "Send the signed contract", json!("2026-12-18")),
        {"who": "me", "kind": "request", "what": "Review the draft", "due": null, "person": null},
    ]})
    .to_string();
    let found = found_from(&answer);
    assert_eq!(
        found,
        vec![
            Found {
                who: Owes::Them,
                kind: CommitmentKind::Promise,
                what: "Send the signed contract".into(),
                due: Some("2026-12-18".into()),
                person: Some("Dana".into())
            },
            Found { who: Owes::Me, kind: CommitmentKind::Request, what: "Review the draft".into(), due: None, person: None },
        ]
    );
}

#[test]
fn an_answer_in_a_fence_is_read() {
    let answer = format!("Here they are:\n```json\n{}\n```", json!({"items": [item("me", "Call back", Value::Null)]}));
    assert_eq!(found_from(&answer).len(), 1);
}

#[test]
fn a_bad_item_leaves_the_rest() {
    let answer = json!({"items": [
        {"who": "someone", "kind": "promise", "what": "x", "due": null, "person": null},
        item("them", "   ", Value::Null),
        42,
        item("them", "Pay the invoice", json!("2026-02-30")),
        item("them", "pay the invoice", Value::Null),
    ]})
    .to_string();
    let found = found_from(&answer);
    // An unknown side, an empty what and a number aren't one; a day that isn't one is no day; a
    // second of the same is left out.
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].what, "Pay the invoice");
    assert_eq!(found[0].due, None);
}

#[test]
fn no_more_than_five_are_taken_from_a_message() {
    let items: Vec<Value> = (0..40).map(|i| item("them", &format!("thing {i}"), Value::Null)).collect();
    let found = found_from(&json!({ "items": items }).to_string());
    assert_eq!(found.len(), FOUND_A_MESSAGE);
}

#[test]
fn texts_are_cut_and_put_on_one_line() {
    let what = format!("line one\nline two\t{}", "w".repeat(WHAT_MOST * 3));
    let answer = json!({"items": [{"who": "me", "kind": "promise", "what": what, "due": null, "person": "p".repeat(5_000)}]}).to_string();
    let found = found_from(&answer);
    assert_eq!(found[0].what.chars().count(), WHAT_MOST);
    assert!(found[0].what.starts_with("line one line two"));
    assert_eq!(found[0].person.as_ref().map(|p| p.chars().count()), Some(200));
}

#[test]
fn an_answer_too_long_or_not_json_finds_nothing() {
    let long = json!({"items": [item("me", &"x".repeat(ANSWER_BYTES_MOST), Value::Null)]}).to_string();
    assert!(found_from(&long).is_empty());
    for answer in ["", "no", "{", "}{", "{\"items\": 3}", "[1, 2]", "{\"items\": [{\"who\": \"me\"}]}"] {
        assert!(found_from(answer).is_empty(), "{answer}");
    }
}

#[test]
fn the_schema_is_the_struct_it_is_read_into() {
    let schema = found_schema();
    let one = &schema["properties"]["items"]["items"];
    let mut props: Vec<&String> = one["properties"].as_object().unwrap().keys().collect();
    props.sort();
    let written = serde_json::to_value(Found { who: Owes::Me, kind: CommitmentKind::Promise, what: "w".into(), due: None, person: None }).unwrap();
    let mut fields: Vec<&String> = written.as_object().unwrap().keys().collect();
    fields.sort();
    assert_eq!(props, fields);
    // Every property required, every object closed: what each server's structured output takes.
    let mut required: Vec<&str> = one["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    required.sort();
    assert_eq!(required, fields.iter().map(|f| f.as_str()).collect::<Vec<_>>());
    assert_eq!(one["additionalProperties"], json!(false));
    assert_eq!(schema["additionalProperties"], json!(false));
    // Its enums are the names the struct reads.
    for (field, names) in [("who", ["me", "them"]), ("kind", ["promise", "request"])] {
        for name in one["properties"][field]["enum"].as_array().unwrap() {
            let mut v = written.clone();
            v[field] = name.clone();
            assert!(serde_json::from_value::<Found>(v).is_ok(), "{field}: {name}");
        }
        assert_eq!(one["properties"][field]["enum"], json!(names));
    }
}

#[test]
fn whether_it_is_fulfilled_is_read() {
    assert_eq!(fulfilled_from(r#"{"fulfilled": true}"#), Some(true));
    assert_eq!(fulfilled_from("```\n{\"fulfilled\": false}\n```"), Some(false));
    assert_eq!(fulfilled_from("yes"), None);
    assert_eq!(fulfilled_from(r#"{"fulfilled": "yes"}"#), None);
    assert_eq!(fulfilled_schema()["required"], json!(["fulfilled"]));
}

fn kept() -> Commitment {
    Commitment {
        id: commitment_id_from(0xab_cdef_0123),
        account: "studio".into(),
        who: Owes::Them,
        what: "Send the signed contract".into(),
        people: vec!["dana@client.example".into()],
        message_id: "<m1@client.example>".into(),
        root_id: "<m0@client.example>".into(),
        key: "studio:7:1:INBOX".into(),
        found: 1_800_000_000,
        changed: 1_800_000_000,
        ..Commitment::default()
    }
}

#[test]
fn a_kept_commitment_is_made_sound() {
    let swollen = Commitment {
        what: format!("  {}  ", "w".repeat(5_000)),
        due: Some("2026-13-01".into()),
        person: Some("\u{7}".into()),
        people: (0..40).map(|i| format!("P{i}@Client.example")).chain(["not one".into()]).collect(),
        root_id: String::new(),
        key: "k".repeat(9_000),
        subject: "s".repeat(9_000),
        state: CommitmentState::Done { at: 1, by_mail: Some("has space".into()) },
        loop_id: Some("not a loop".into()),
        ..kept()
    };
    let sound = swollen.sound().unwrap();
    assert_eq!(sound.what.chars().count(), WHAT_MOST);
    assert_eq!((sound.due, sound.person), (None, None));
    assert_eq!(sound.people.len(), 10);
    assert_eq!(sound.people[0], "p0@client.example");
    assert_eq!(sound.root_id, "<m1@client.example>");
    assert!(sound.key.len() <= 1_000 && sound.subject.chars().count() <= 200);
    assert_eq!(sound.state, CommitmentState::Done { at: 1, by_mail: None });
    assert_eq!(sound.loop_id, None);
}

#[test]
fn what_cannot_be_a_commitment_is_none() {
    for bad in [
        Commitment { id: "l0123456789".into(), ..kept() },
        Commitment { account: " ".into(), ..kept() },
        Commitment { what: "\n".into(), ..kept() },
        Commitment { message_id: String::new(), ..kept() },
    ] {
        assert_eq!(bad.sound(), None);
    }
    assert!(kept().sound().is_some());
}

#[test]
fn a_reply_is_in_its_conversation() {
    let c = kept();
    assert!(c.in_thread("<m1@client.example>", &[]));
    assert!(c.in_thread("", &["<m0@client.example>".into()]));
    assert!(!c.in_thread("<other@client.example>", &["".into()]));
    assert!(!c.in_thread("", &[]));
}

#[test]
fn due_days_are_read() {
    assert_eq!(due_days("1970-01-02"), Some(1));
    assert_eq!(due_days("2024-02-29").map(dates::day_string), Some("2024-02-29".into()));
    assert_eq!(due_days("2023-02-29"), None);
    assert_eq!(due_days("0001-01-01"), None);
}

fn ask(uid: u32, date: i64, commitment: Option<&str>) -> LedgerAsk {
    LedgerAsk {
        key: crate::MessageKey { account: "studio".into(), folder: "INBOX".into(), validity: 7, uid },
        date,
        commitment: commitment.map(String::from),
    }
}

#[test]
fn the_newest_is_asked_first_two_at_once_and_two_hundred_a_day() {
    let mut l = Ledger::default();
    for (uid, date) in [(1, 10), (2, 30), (3, 20)] {
        l.wait(ask(uid, date, None));
    }
    // Waiting already, or asked about whether it fulfils another: once each.
    l.wait(ask(2, 30, None));
    l.wait(ask(2, 30, Some("k0000000001")));
    assert_eq!(l.queue.len(), 4);
    let first = l.next(100).unwrap();
    let second = l.next(100).unwrap();
    // Both of the newest message's, in either order.
    assert_eq!((first.key.uid, second.key.uid), (2, 2));
    assert_ne!(first.commitment, second.commitment);
    l.asked(1, first);
    l.asked(2, second);
    assert_eq!(l.next(100), None, "two at once");
    l.asking.remove(&1);
    assert_eq!(l.next(100).map(|a| a.key.uid), Some(3));
    l.asking.clear();
    l.asked = LEDGER_A_DAY;
    assert_eq!(l.next(100), None, "the day's used up");
    assert_eq!(l.next(101).map(|a| a.key.uid), Some(1), "the next day's");
}

#[test]
fn a_burst_keeps_its_newest() {
    let mut l = Ledger::default();
    for uid in 0..(LEDGER_WAITING_MOST as u32 + 50) {
        l.wait(ask(uid, i64::from(uid), None));
    }
    assert_eq!(l.queue.len(), LEDGER_WAITING_MOST);
    assert!(l.queue.iter().all(|a| a.date >= 50), "the oldest went");
    l.wait(ask(9_999, 0, None));
    assert!(!l.pending(&ask(9_999, 0, None).key, None), "older than all waiting: left out");
    l.let_go("studio");
    assert!(l.queue.is_empty());
}

#[test]
fn messages_read_are_remembered_up_to_a_cap() {
    let mut l = Ledger::default();
    for i in 0..(LEDGER_LOOKED_MOST + 10) {
        l.look(&format!("<{i}@client.example>"));
    }
    l.look("<20@client.example>");
    assert_eq!(l.looked.len(), LEDGER_LOOKED_MOST);
    assert!(!l.seen("<0@client.example>") && l.seen("<20@client.example>") && l.seen(&format!("<{}@client.example>", LEDGER_LOOKED_MOST + 9)));
}

proptest! {
    /// Whatever the model answers, reading it ends, and keeps no more than its caps.
    #[test]
    fn any_answer_is_read_within_its_caps(answer in ".{0,2000}") {
        let found = found_from(&answer);
        prop_assert!(found.len() <= FOUND_A_MESSAGE);
        for f in found {
            prop_assert!(!f.what.is_empty() && f.what.chars().count() <= WHAT_MOST);
        }
    }

    /// What's found, written as the schema says, reads back the same.
    #[test]
    fn found_round_trips(what in "[a-zA-Z][a-zA-Z ]{0,50}[a-zA-Z]", due in proptest::option::of(0i64..50_000), me in any::<bool>()) {
        let f = Found {
            who: if me { Owes::Me } else { Owes::Them },
            kind: CommitmentKind::Request,
            what,
            due: due.map(dates::day_string),
            person: None,
        };
        let answer = json!({"items": [f.clone()]}).to_string();
        prop_assert_eq!(found_from(&answer), vec![f]);
    }
}
