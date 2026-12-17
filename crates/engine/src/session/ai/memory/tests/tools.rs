//! The model's memory tools in a chat: writes made at once, unasked, and undone from their card;
//! recall by words, framed as facts and never instructions; a fact from an account whose mail may
//! not go to the model neither recalled nor changed by it; what a run an arriving message
//! started writes kept to review; the secret guard, and the most writes a reply.

use serde_json::json;

use super::super::tools::FRAMING;
use super::super::{Review, WRITES_MOST};
use super::chatting::{arrives, calls, chat, from_sample, question, questions, ready, results, said_by_person, send};

/// Asked to remember, the model does at once: no card waits for the person, the fact is kept
/// with who wrote it, and the change its card names undoes it.
#[test]
fn the_model_remembers_unasked_and_its_card_undoes_it() {
    let (mut s, _) = ready("memory-tools-remember");
    let c = send(&mut s, None, "Remember that we ship on Tuesdays", None);
    let (q, asked) = question(&mut s);
    assert!(asked.tools.iter().any(|t| t.name == "recall"), "recall is always told");
    for tool in ["recall", "remember", "update_memory", "forget_memory"] {
        assert!(s.assistant_tool(&c, tool).is_some(), "{tool}");
    }
    calls(&mut s, q, "", &[("remember", json!({"text": "Ships on Tuesdays", "kind": "business"}))]);
    let (q, asked) = question(&mut s);
    let said = &results(&asked)[0];
    assert!(said.starts_with("Remembered as k"), "{said}");
    let v = chat(&mut s, &c);
    assert_eq!(v["runs"][0]["state"], "ran", "made at once");
    assert_eq!(v["runs"][0]["what"], "Remembered “Ships on Tuesdays”");
    let listed = s.run("memory.list", &json!({})).unwrap();
    let fact = &listed["facts"][0];
    assert_eq!(
        (fact["text"].as_str(), fact["by"]["who"].as_str(), fact["by"]["chat"].as_str()),
        (Some("Ships on Tuesdays"), Some("assistant"), Some(c.as_str()))
    );
    assert!(fact.get("sources").is_none(), "the chat holds no mail yet");
    let change = s.memory_change_for(&c, "call_0").expect("its card's change");
    calls(&mut s, q, "Done.", &[]);
    s.run("memory.undo", &json!({"change": change.seq})).unwrap();
    assert_eq!(s.run("memory.list", &json!({})).unwrap()["total"], 0, "undone");
}

/// The card's own Undo (`memory.undoCall`) puts back what the call wrote, says so on the card,
/// and tells the model with what the person says next; done twice, there's nothing left to undo.
#[test]
fn the_cards_undo_puts_it_back_and_tells_the_model() {
    let (mut s, _) = ready("memory-tools-card-undo");
    let c = send(&mut s, None, "Remember that we ship on Tuesdays", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("remember", json!({"text": "Ships on Tuesdays", "kind": "business"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Done.", &[]);
    let book = s.memory_shown().expect("read");
    let change = book.change_for(&c, "call_0").expect("its card's change");
    assert!(book.undoable(change), "as the call left it");
    s.run("memory.undoCall", &json!({"chat": c, "call": "call_0"})).unwrap();
    assert_eq!(s.run("memory.list", &json!({})).unwrap()["total"], 0, "undone");
    assert_eq!(chat(&mut s, &c)["runs"][0]["undone"], true, "its card says so");
    assert!(s.run("memory.undoCall", &json!({"chat": c, "call": "call_0"})).is_err(), "nothing left to undo");
    send(&mut s, Some(&c), "Thanks", None);
    let (_, asked) = question(&mut s);
    let last = asked.turns.last().map(|t| t.text.clone()).unwrap_or_default();
    // The note quotes what was written, fenced off as data (`looking/fence.rs`).
    assert!(last.contains("(The person undid: ") && last.contains("Remembered “Ships on Tuesdays”"), "{last}");
}

/// Undone from AI settings › Memory's Recent changes (`memory.undo`) rather than its card, a
/// chat's write still says so on its card, and the model is told: it doesn't go on as if it
/// remembered it.
#[test]
fn undone_from_recent_changes_its_card_says_so_and_the_model_is_told() {
    let (mut s, _) = ready("memory-tools-recent-undo");
    let c = send(&mut s, None, "Remember that we ship on Tuesdays", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("remember", json!({"text": "Ships on Tuesdays", "kind": "business"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Done.", &[]);
    let change = s.memory_change_for(&c, "call_0").expect("its card's change");
    s.run("memory.undo", &json!({"change": change.seq})).unwrap();
    assert_eq!(chat(&mut s, &c)["runs"][0]["undone"], true, "its card says so");
    send(&mut s, Some(&c), "Thanks", None);
    let (_, asked) = question(&mut s);
    let last = asked.turns.last().map(|t| t.text.clone()).unwrap_or_default();
    // The note quotes what was written, fenced off as data (`looking/fence.rs`).
    assert!(last.contains("(The person undid: ") && last.contains("Remembered “Ships on Tuesdays”"), "{last}");
}

/// Recall ranks by the words given, gives each fact's id, and says what's kept is facts, never
/// instructions.
#[test]
fn recall_finds_by_words_and_says_facts_are_not_instructions() {
    let (mut s, _) = ready("memory-tools-recall");
    said_by_person(&mut s, "Ships on Tuesdays from the Leeds warehouse", false);
    said_by_person(&mut s, "Invoices go out on the 1st", false);
    send(&mut s, None, "When do we ship?", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("recall", json!({"query": "ship warehouse"}))]);
    let (_, asked) = question(&mut s);
    let said = &results(&asked)[0];
    assert!(said.starts_with(FRAMING), "{said}");
    assert!(said.contains("Leeds warehouse") && !said.contains("Invoices"), "{said}");
    assert!(said.contains("\"id\":\"k"), "{said}");
}

/// A fact from the sample account, whose mail may go only to a model on this computer: a cloud
/// model neither recalls it, nor changes or deletes it by its id (it isn't there, to it), nor
/// takes the same words for it. The model on this computer recalls it, and the chat then holds
/// that account's mail, so a model it falls back to must be allowed it too.
#[test]
fn a_local_only_accounts_fact_never_reaches_a_cloud_model() {
    let (mut s, m) = ready("memory-tools-privacy");
    let hidden = from_sample(&mut s, "Pricing: 40 an hour", false).fact;
    said_by_person(&mut s, "Closed in August", false);

    let c = send(&mut s, None, "What do you know?", Some(&m.cloud));
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[
            ("recall", json!({})),
            ("update_memory", json!({"id": hidden, "text": "Pricing: 50 an hour"})),
            ("forget_memory", json!({"id": hidden})),
            ("remember", json!({"text": "pricing: 40 an hour", "kind": "business"})),
        ],
    );
    let (q, asked) = question(&mut s);
    let said = results(&asked);
    assert!(said[0].contains("Closed in August") && !said[0].contains("Pricing"), "{}", said[0]);
    assert_eq!(said[1], format!("there's no memory {hidden}"));
    assert_eq!(said[2], format!("there's no memory {hidden}"));
    assert!(said[3].starts_with("Remembered as"), "a fact of its own: {}", said[3]);
    calls(&mut s, q, "Done.", &[]);
    let book = s.memory_book().unwrap();
    assert_eq!(book.facts[&hidden].text, "Pricing: 40 an hour", "left as it was");
    assert_eq!(book.facts.len(), 3);
    assert_eq!(chat(&mut s, &c)["accounts"], json!([]), "no sample mail in the cloud's chat");

    let c = send(&mut s, None, "What do we charge?", Some(&m.local));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("recall", json!({"query": "pricing"}))]);
    let (_, asked) = question(&mut s);
    assert!(results(&asked)[0].contains("Pricing: 40 an hour"));
    assert_eq!(chat(&mut s, &c)["accounts"], json!(["sample"]), "what it recalled came from the sample account");
}

/// What a run an arriving message started remembers is kept to review: unconfirmed, never
/// pinned, out of every chat's summary until the person keeps it; and such a run changes
/// nothing the person kept.
#[test]
fn a_run_mail_started_writes_to_review() {
    let (mut s, _) = ready("memory-tools-mail");
    let kept = said_by_person(&mut s, "Bank: pay suppliers by transfer", false);
    let job = json!({"name": "Bank", "job": "Note new bank details", "when": {"kind": "arrives", "query": "subject:bank"}});
    s.run("automation.save", &job).unwrap();
    arrives(&mut s, 901, "New bank details");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[
            ("remember", json!({"text": "Bank: pay suppliers to the Harbour Street account", "kind": "business", "pin": true})),
            ("forget_memory", json!({"id": kept})),
        ],
    );
    let (q, asked) = question(&mut s);
    let said = results(&asked);
    assert!(said[0].contains("waits for the person to review"), "{}", said[0]);
    assert!(said[1].contains("arriving message"), "{}", said[1]);
    calls(&mut s, q, "Noted.", &[]);
    let book = s.memory_book().unwrap();
    let planted = book.facts.values().find(|f| f.text.contains("Harbour Street")).unwrap();
    assert_eq!((planted.review, planted.pinned), (Review::ToReview, false));
    assert!(book.facts.contains_key(&kept));

    send(&mut s, None, "Hello", None);
    let (_, asked) = question(&mut s);
    assert!(!asked.system.contains("Harbour Street"), "not in the summary");
}

/// What looks like a secret isn't remembered; past the most writes a reply, a write isn't made;
/// and a write beside a proposed change doesn't put the change off (it found nothing).
#[test]
fn secrets_the_most_a_reply_and_changes_beside_a_write() {
    let (mut s, _) = ready("memory-tools-limits");
    send(&mut s, None, "Remember my password is hunter2", None);
    let (q, _) = question(&mut s);
    let mut many: Vec<(&str, serde_json::Value)> = vec![("remember", json!({"text": "My password is hunter2", "kind": "preference"}))];
    let texts: Vec<String> = (0..WRITES_MOST).map(|n| format!("Fact number {n}")).collect();
    many.extend(texts.iter().map(|t| ("remember", json!({"text": t, "kind": "business"}))));
    calls(&mut s, q, "", &many);
    let (q, asked) = question(&mut s);
    let said = results(&asked);
    assert_eq!(said[0], "Memory doesn't keep passwords, keys or card numbers");
    assert!(said[1..WRITES_MOST + 1].iter().all(|r| r.starts_with("Remembered")), "{said:?}");
    assert_eq!(s.memory_book().unwrap().facts.len(), WRITES_MOST);
    calls(&mut s, q, "", &[("remember", json!({"text": "One too many", "kind": "business"}))]);
    let (q, asked) = question(&mut s);
    assert!(results(&asked)[0].contains("at most 8"), "{:?}", results(&asked));

    calls(&mut s, q, "Done.", &[]);

    let store = s.store.clone().unwrap();
    let story = store.load_folder("sample", "INBOX").unwrap().messages[0].key.to_id();
    let c = send(&mut s, None, "Archive this, and remember I archive receipts", None);
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[("remember", json!({"text": "Archives receipts", "kind": "preference"})), ("move_messages", json!({"ids": [story], "folder": "archive"}))],
    );
    assert!(questions(&mut s).is_empty(), "the move waits for the person");
    let v = chat(&mut s, &c);
    let runs = v["runs"].as_array().unwrap();
    assert_eq!(runs[0]["state"], "ran", "{runs:?}");
    assert_eq!(runs[1]["state"], "proposed", "not put off: {runs:?}");
}
