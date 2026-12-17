//! The summary of memory each chat's model is told: the pinned facts it may read, the same byte
//! for byte at each step (so a server's prompt cache holds) while the assistant writes, and made
//! again once the person changes memory or what the model may read changes; a model a chat falls
//! back to gets one of its own; none while memory is off.

use serde_json::json;

use super::super::summary_of;
use super::super::{Book, Fact, Kind};
use super::chatting::{calls, fails, from_sample, question, ready, said_by_person, send};

/// What a request starts with, as the server keeps it: its instructions and its tools.
fn start(asked: &mailcraft_model::AiChat) -> (String, String) {
    (asked.system.clone(), serde_json::to_string(&asked.tools).unwrap())
}

/// The assistant pinning a fact, or changing one, mid-reply leaves the instructions as they
/// were, byte for byte, at each step and in the next question; the person deleting a pinned fact
/// makes them again, without it and with what the assistant pinned since.
#[test]
fn the_start_of_each_question_stays_the_same_while_the_assistant_writes() {
    let (mut s, _) = ready("memory-summary-stable");
    let pinned = said_by_person(&mut s, "Ships on Tuesdays", true);
    let c = send(&mut s, None, "Remember that Zoe prefers calls", None);
    let (q, first) = question(&mut s);
    assert!(first.system.contains(&format!("- {pinned} (business): Ships on Tuesdays")), "{}", first.system);
    calls(
        &mut s,
        q,
        "",
        &[
            ("remember", json!({"text": "Zoe prefers calls", "kind": "person", "pin": true})),
            ("update_memory", json!({"id": pinned, "text": "Ships on Wednesdays"})),
        ],
    );
    let (q, second) = question(&mut s);
    assert_eq!(start(&second), start(&first), "the same start, step after step");
    calls(&mut s, q, "Noted.", &[]);
    send(&mut s, Some(&c), "Thanks", None);
    let (q, third) = question(&mut s);
    assert_eq!(start(&third), start(&first), "and in the next question");
    calls(&mut s, q, "You're welcome.", &[]);

    s.run("memory.delete", &json!({"id": pinned})).unwrap();
    send(&mut s, Some(&c), "What's pinned now?", None);
    let (_, fourth) = question(&mut s);
    assert!(!fourth.system.contains("Ships on"), "{}", fourth.system);
    assert!(fourth.system.contains("Zoe prefers calls"), "{}", fourth.system);
}

/// A pinned fact from the sample account, whose mail may go only to a model on this computer,
/// is in that model's summary and never in a cloud model's; once the account's mail may no
/// longer go to any model, a chat told it before is told without it at its next question.
#[test]
fn a_local_only_accounts_fact_is_in_a_local_models_summary_alone() {
    let (mut s, m) = ready("memory-summary-privacy");
    from_sample(&mut s, "Pricing: 40 an hour", true);
    said_by_person(&mut s, "Closed in August", true);
    let local = send(&mut s, None, "Hello", Some(&m.local));
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("Pricing: 40 an hour") && asked.system.contains("Closed in August"), "{}", asked.system);
    calls(&mut s, q, "Hi.", &[]);
    send(&mut s, None, "Hello", Some(&m.cloud));
    let (q, asked) = question(&mut s);
    assert!(!asked.system.contains("Pricing") && asked.system.contains("Closed in August"), "{}", asked.system);
    calls(&mut s, q, "Hi.", &[]);

    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    send(&mut s, Some(&local), "Again", None);
    let (_, asked) = question(&mut s);
    assert!(!asked.system.contains("Pricing") && asked.system.contains("Closed in August"), "privacy wins over the cache: {}", asked.system);
}

/// A chat's model failing, the one it falls back to (in the cloud) is sent a summary made for
/// it: without the local-only account's fact.
#[test]
fn a_model_fallen_back_to_gets_its_own_summary() {
    let (mut s, m) = ready("memory-summary-fallback");
    let p = json!({"id": m.local, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2", "fallback": m.cloud});
    s.run("ai.saveProfile", &p).unwrap();
    s.take_jobs();
    from_sample(&mut s, "Pricing: 40 an hour", true);
    send(&mut s, None, "Hello", None);
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("Pricing: 40 an hour"));
    fails(&mut s, q);
    let (_, fallen) = question(&mut s);
    assert!(!fallen.system.contains("Pricing"), "{}", fallen.system);
    assert!(fallen.system.contains("<memory>"), "a summary all the same");
}

/// Turned off, memory is neither in the instructions nor among the tools.
#[test]
fn off_memory_is_neither_told_nor_offered() {
    let (mut s, _) = ready("memory-summary-off");
    said_by_person(&mut s, "Ships on Tuesdays", true);
    s.run("ai.memory", &json!({"on": false})).unwrap();
    send(&mut s, None, "Hello", None);
    let (_, asked) = question(&mut s);
    assert!(!asked.system.contains("<memory>") && !asked.system.contains("Ships on"));
    assert!(!asked.tools.iter().any(|t| ["recall", "remember", "update_memory", "forget_memory"].contains(&t.name.as_str())));
}

/// The summary keeps to its most, says how many more recall finds, and holds only what's pinned
/// and kept.
#[test]
fn the_summary_keeps_to_its_most() {
    let fact = |n: usize, pinned: bool| Fact {
        id: format!("k{n:010}"),
        kind: Kind::Business,
        text: format!("Fact {n} {}", "x".repeat(200)),
        pinned,
        created: i64::try_from(n).unwrap(),
        rev: 1,
        ..Fact::default()
    };
    let book = Book { facts: (0..40).map(|n| (format!("k{n:010}"), fact(n, n % 2 == 0))).collect(), ..Book::default() };
    let said = summary_of(&book, |_| true);
    let notes = said.split("<memory>").nth(1).unwrap().split("</memory>").next().unwrap();
    assert!(notes.chars().count() <= super::super::SUMMARY_MOST + 2);
    assert!(notes.contains("Fact 0 ") && !notes.contains("Fact 1 "), "pinned alone, the oldest first");
    let shown = notes.lines().filter(|l| l.starts_with("- ")).count();
    assert!(said.contains(&format!("{} more: use recall.", 40 - shown)), "{said}");
}
