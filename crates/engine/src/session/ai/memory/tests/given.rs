//! What an answer keeps of memory (fork issue 190): the facts its model was given for it, the
//! pinned ones its instructions held and those it recalled, by id; and a chat the person left
//! memory out of, told none of it, with none of its tools, writing none.

use serde_json::json;

use super::chatting::{calls, chat, question, ready, results, said_by_person, send};

/// The last turn of chat `c`, as `assistant.chat` gives it.
fn last_turn(s: &mut crate::Session, c: &str) -> serde_json::Value {
    chat(s, c)["turns"].as_array().and_then(|t| t.last()).cloned().unwrap_or_default()
}

/// An answer keeps the facts its model was given: the pinned one its instructions held first,
/// then the one it recalled, and not one it was never given. The step that only called a tool
/// keeps none: the facts are the answer's.
#[test]
fn an_answer_keeps_the_facts_its_model_was_given() {
    let (mut s, _) = ready("memory-given-answer");
    let pinned = said_by_person(&mut s, "Ships on Tuesdays", true);
    let recalled = said_by_person(&mut s, "Zoe prefers calls", false);
    let never = said_by_person(&mut s, "Closed in August", false);
    let c = send(&mut s, None, "How does Zoe like to be reached?", None);
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("Ships on Tuesdays") && !asked.system.contains("Zoe prefers calls"), "{}", asked.system);
    calls(&mut s, q, "", &[("recall", json!({"query": "Zoe calls"}))]);
    assert!(last_turn(&mut s, &c).get("memory").is_none(), "a step that calls a tool isn't the answer");
    let (q, asked) = question(&mut s);
    let back = &results(&asked)[0];
    assert!(back.contains(&recalled) && !back.contains(&never), "{back}");
    calls(&mut s, q, "By phone.", &[]);
    assert_eq!(last_turn(&mut s, &c)["memory"], json!([pinned, recalled]));

    // The next reply recalls nothing: its answer was given the pinned fact alone.
    send(&mut s, Some(&c), "Thanks", None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "You're welcome.", &[]);
    assert_eq!(last_turn(&mut s, &c)["memory"], json!([pinned]));

    // A fact forgotten since is still named by the answer it was given to: the window says so.
    s.run("memory.delete", &json!({"id": pinned})).unwrap();
    assert_eq!(last_turn(&mut s, &c)["memory"], json!([pinned]), "the answer keeps what it was given");
}

/// A chat begun with memory left out is told none of it and has none of its tools; a call made
/// anyway recalls nothing and writes nothing; its answer was given none. Used again
/// (`memory.leaveOut`), its model is told the pinned fact; left out once more, it isn't.
#[test]
fn memory_left_out_of_a_chat_is_neither_read_nor_written_there() {
    let (mut s, _) = ready("memory-given-left-out");
    let pinned = said_by_person(&mut s, "Ships on Tuesdays", true);
    let c = s.run("assistant.send", &json!({"text": "Hello", "memory": false})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, asked) = question(&mut s);
    assert!(!asked.system.contains("Ships on Tuesdays") && !asked.system.contains("<memory>"), "{}", asked.system);
    for tool in ["recall", "remember", "update_memory", "forget_memory"] {
        assert!(s.assistant_tool(&c, tool).is_none(), "{tool} isn't this chat's");
        assert!(!asked.tools.iter().any(|t| t.name == tool), "{tool} isn't told");
    }
    calls(&mut s, q, "", &[("recall", json!({"query": "ships"})), ("remember", json!({"text": "Likes tea", "kind": "preference"}))]);
    let (q, asked) = question(&mut s);
    let back = results(&asked);
    assert_eq!(back.len(), 2);
    assert!(back.iter().all(|r| r.contains("left out of this chat") && !r.contains("Tuesdays")), "{back:?}");
    calls(&mut s, q, "Hi.", &[]);
    assert_eq!(s.run("memory.list", &json!({})).unwrap()["total"], 1, "nothing was written");
    assert!(last_turn(&mut s, &c).get("memory").is_none(), "its answer was given none");

    // Only a new chat is begun without it: one begun already is changed by its own command.
    assert!(s.run("assistant.send", &json!({"chat": c, "text": "Again", "memory": false})).is_err());
    assert!(s.run("memory.leaveOut", &json!({"chat": c})).is_err(), "`out` is required");

    assert_eq!(s.run("memory.leaveOut", &json!({"chat": c, "out": false})).unwrap()["out"], false);
    send(&mut s, Some(&c), "Again", None);
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("Ships on Tuesdays"), "{}", asked.system);
    assert!(s.assistant_tool(&c, "recall").is_some());
    calls(&mut s, q, "Hi again.", &[]);
    assert_eq!(last_turn(&mut s, &c)["memory"], json!([pinned]));

    s.run("memory.leaveOut", &json!({"chat": c, "out": true})).unwrap();
    assert_eq!(chat(&mut s, &c)["memoryOut"], true);
    send(&mut s, Some(&c), "Once more", None);
    let (q, asked) = question(&mut s);
    assert!(!asked.system.contains("Ships on Tuesdays"), "{}", asked.system);
    calls(&mut s, q, "Hi.", &[]);
    assert!(last_turn(&mut s, &c).get("memory").is_none());
}

/// While a chat answers, memory isn't left out of it nor put back: what its model is told
/// stays the same through a reply.
#[test]
fn memory_is_not_left_out_of_a_chat_while_it_answers() {
    let (mut s, _) = ready("memory-given-busy");
    let c = send(&mut s, None, "Hello", None);
    let (q, _) = question(&mut s);
    assert!(s.run("memory.leaveOut", &json!({"chat": c, "out": true})).is_err(), "it's answering");
    calls(&mut s, q, "Hi.", &[]);
    s.run("memory.leaveOut", &json!({"chat": c, "out": true})).unwrap();
    assert!(s.run("memory.leaveOut", &json!({"chat": "no-such-chat", "out": true})).is_err());
}
