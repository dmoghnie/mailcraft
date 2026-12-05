//! A chat's versions: what the person said, edited, or an answer asked for again, keeps what was
//! there as a version; ‹ 1/2 › switches between them, and only the one shown goes to the model.

use super::*;

/// The chat's turns' texts as the window keeps them (the time sent with what the person said
/// isn't there).
fn texts(s: &mut Session, c: &str) -> Vec<String> {
    let v = chat(s, c);
    v["chat"]["turns"].as_array().unwrap().iter().map(|t| t["text"].as_str().unwrap_or_default().to_string()).collect()
}

fn forks(s: &mut Session, c: &str) -> Vec<(u64, usize, u64)> {
    let v = chat(s, c);
    let all = v["chat"]["forks"].as_array().cloned().unwrap_or_default();
    all.iter().map(|f| (f["at"].as_u64().unwrap(), f["versions"].as_array().unwrap().len(), f["shown"].as_u64().unwrap_or(0))).collect()
}

/// A chat of two exchanges: "A" answered "a1", then "B" answered "b1".
fn two(s: &mut Session) -> String {
    let c = send(s, None, "A");
    let (q, _) = question(s);
    answer(s, q, "a1");
    send(s, Some(&c), "B");
    let (q, _) = question(s);
    answer(s, q, "b1");
    c
}

/// Edited, what the person said is answered again from there; what followed is a version to
/// switch back to, and back again.
#[test]
fn an_edit_keeps_what_followed_as_a_version() {
    let mut s = ready("versions-edit");
    let c = two(&mut s);
    s.run("assistant.edit", &json!({"chat": c, "turn": 0, "text": "A, but shorter"})).unwrap();
    let (q, asked) = question(&mut s);
    assert_eq!(asked.turns.len(), 1, "only the new version goes to the model");
    assert!(asked.turns[0].text.ends_with("A, but shorter"));
    answer(&mut s, q, "a2");
    assert_eq!(texts(&mut s, &c), ["A, but shorter", "a2"]);
    assert_eq!(forks(&mut s, &c), [(0, 2, 1)]);
    s.run("assistant.branch", &json!({"chat": c, "at": 0, "version": 0})).unwrap();
    assert_eq!(texts(&mut s, &c), ["A", "a1", "B", "b1"]);
    s.run("assistant.branch", &json!({"chat": c, "at": 0, "version": 1})).unwrap();
    assert_eq!(texts(&mut s, &c), ["A, but shorter", "a2"]);
    // Going on from a version that was switched to goes on from it.
    s.run("assistant.branch", &json!({"chat": c, "at": 0, "version": 0})).unwrap();
    send(&mut s, Some(&c), "C");
    let (_, asked) = question(&mut s);
    assert_eq!(asked.turns.len(), 5);
}

/// Asked for again, an answer is kept as a version, with the tools it ran; a version further on
/// travels with the one it's in.
#[test]
fn regenerate_keeps_the_answer_and_its_tools_as_a_version() {
    let mut s = ready("versions-regenerate");
    let c = send(&mut s, None, "What came today?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "today"}))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Two messages.");
    assert_eq!(chat(&mut s, &c)["chat"]["runs"].as_array().unwrap().len(), 1);
    s.run("assistant.regenerate", &json!({"chat": c})).unwrap();
    let (q, asked) = question(&mut s);
    assert_eq!(asked.turns.len(), 1, "asked as the person left it");
    assert!(chat(&mut s, &c)["chat"]["runs"].as_array().is_none_or(Vec::is_empty), "its tools went with it");
    answer(&mut s, q, "Seven messages.");
    assert_eq!(forks(&mut s, &c), [(1, 2, 1)]);
    // An edit before it: the answers' versions go with the version they're in.
    s.run("assistant.edit", &json!({"chat": c, "turn": 0, "text": "What came yesterday?"})).unwrap();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "None.");
    assert_eq!(forks(&mut s, &c), [(0, 2, 1)]);
    s.run("assistant.branch", &json!({"chat": c, "at": 0, "version": 0})).unwrap();
    assert_eq!(forks(&mut s, &c), [(0, 2, 0), (1, 2, 1)]);
    assert_eq!(texts(&mut s, &c).last().unwrap(), "Seven messages.");
    s.run("assistant.branch", &json!({"chat": c, "at": 1, "version": 0})).unwrap();
    assert_eq!(chat(&mut s, &c)["chat"]["runs"].as_array().unwrap().len(), 1, "back with its tools");
    assert_eq!(texts(&mut s, &c).last().unwrap(), "Two messages.");
}

/// Nothing changes while it answers, nor from junk; an edit that can't be sent leaves the chat as
/// it was.
#[test]
fn versions_refuse_what_cant_be_done() {
    let mut s = ready("versions-refused");
    let c = two(&mut s);
    send(&mut s, Some(&c), "C");
    let (q, _) = question(&mut s);
    let e = s.run("assistant.regenerate", &json!({"chat": c})).unwrap_err().to_string();
    assert!(e.contains("still answering"), "{e}");
    assert!(s.run("assistant.edit", &json!({"chat": c, "turn": 0, "text": "x"})).is_err());
    answer(&mut s, q, "c1");
    for bad in [
        json!({"chat": c, "turn": 1, "text": "x"}),
        json!({"chat": c, "turn": 99, "text": "x"}),
        json!({"chat": c, "turn": -1, "text": "x"}),
        json!({"chat": c, "text": "x"}),
        json!({"chat": "nope", "turn": 0, "text": "x"}),
    ] {
        assert!(s.run("assistant.edit", &bad).is_err(), "{bad}");
    }
    for bad in [json!({"chat": c, "at": 0, "version": 0}), json!({"chat": c, "at": 0}), json!({"chat": c})] {
        assert!(s.run("assistant.branch", &bad).is_err(), "{bad}");
    }
    let before = texts(&mut s, &c);
    assert!(s.run("assistant.edit", &json!({"chat": c, "turn": 0, "text": "  "})).is_err());
    assert_eq!(texts(&mut s, &c), before, "as it was");
    assert!(forks(&mut s, &c).is_empty());
    assert!(questions(&mut s).is_empty());
}
