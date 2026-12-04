//! What the person says while the model answers: held with the chat, it steers the answer at its
//! next step, or, queued, is said once it has answered; taken back or said now from where it
//! waits; never said after a stop.

use super::*;

/// Say `text` in chat `c`, queued for after the answer or not.
fn say(s: &mut Session, c: &str, text: &str, queue: bool) {
    s.run("assistant.send", &json!({"chat": c, "text": text, "queue": queue})).unwrap();
}

/// Whether what the model was sent of a turn is `text` (after the time it was said).
fn said(sent: &str, text: &str) -> bool {
    sent.ends_with(&format!("\n\n{text}"))
}

fn pending(s: &mut Session, c: &str) -> Vec<(String, bool)> {
    let held = chat(s, c)["chat"]["pending"].as_array().cloned().unwrap_or_default();
    held.iter().map(|p| (p["text"].as_str().unwrap_or_default().to_string(), p["queued"].as_bool().unwrap_or(false))).collect()
}

/// Said while it answers, it waits for the answer's next step, then goes in with what the tools
/// gave: the model changes course without being stopped.
#[test]
fn said_while_it_answers_goes_in_at_its_next_step() {
    let mut s = ready("held-steer");
    let c = send(&mut s, None, "What came today?");
    let (q, _) = question(&mut s);
    say(&mut s, &c, "Only from Zoe", false);
    assert!(questions(&mut s).is_empty(), "nothing asked until the answer's next step");
    assert_eq!(pending(&mut s, &c), [("Only from Zoe".to_string(), false)]);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "today"}))]);
    let (_, asked) = question(&mut s);
    let last = asked.turns.last().unwrap();
    assert!(!last.results.is_empty(), "with what its tools gave");
    assert!(said(&last.text, "Only from Zoe"));
    assert!(pending(&mut s, &c).is_empty());
}

/// What steers and found no next step, as the answer ended, is said at once.
#[test]
fn what_steers_is_said_when_the_answer_ends_first() {
    let mut s = ready("held-steer-end");
    let c = send(&mut s, None, "What came today?");
    let (q, _) = question(&mut s);
    say(&mut s, &c, "And yesterday", false);
    say(&mut s, &c, "Briefly", false);
    answer(&mut s, q, "Two messages.");
    let (_, asked) = question(&mut s);
    let last = asked.turns.last().unwrap();
    assert!(last.results.is_empty());
    assert!(said(&last.text, "And yesterday\n\nBriefly"), "said together");
    assert!(pending(&mut s, &c).is_empty());
}

/// Queued, it waits for the whole answer, its steps too, and each is said in turn.
#[test]
fn queued_is_said_after_the_answer_one_at_a_time() {
    let mut s = ready("held-queue");
    let c = send(&mut s, None, "What came today?");
    let (q, _) = question(&mut s);
    say(&mut s, &c, "Then archive them", true);
    say(&mut s, &c, "Then tell me tomorrow's", true);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "today"}))]);
    let (q, asked) = question(&mut s);
    assert!(asked.turns.last().unwrap().text.is_empty(), "not at its steps");
    answer(&mut s, q, "Two messages.");
    let (q, asked) = question(&mut s);
    assert!(said(&asked.turns.last().unwrap().text, "Then archive them"));
    assert_eq!(pending(&mut s, &c), [("Then tell me tomorrow's".to_string(), true)]);
    answer(&mut s, q, "Done.");
    let (q, asked) = question(&mut s);
    assert!(said(&asked.turns.last().unwrap().text, "Then tell me tomorrow's"));
    answer(&mut s, q, "Nothing tomorrow.");
    assert!(questions(&mut s).is_empty());
}

/// Taken back, it isn't said and is given back to change; said now, a queued one steers while it
/// answers.
#[test]
fn held_things_are_taken_back_or_said_now() {
    let mut s = ready("held-unqueue");
    let c = send(&mut s, None, "What came today?");
    let (q, _) = question(&mut s);
    say(&mut s, &c, "First", true);
    say(&mut s, &c, "Second", true);
    let taken = s.run("assistant.unqueue", &json!({"chat": c, "index": 0})).unwrap();
    assert_eq!(taken["text"], "First");
    let sent = s.run("assistant.sendNow", &json!({"chat": c, "index": 0})).unwrap();
    assert_eq!(sent["sent"], false, "it answers: it steers");
    assert_eq!(pending(&mut s, &c), [("Second".to_string(), false)]);
    for bad in [json!({"chat": c, "index": 5}), json!({"chat": c}), json!({"chat": c, "index": -1}), json!({"chat": "nope", "index": 0})] {
        assert!(s.run("assistant.unqueue", &bad).is_err(), "{bad}");
        assert!(s.run("assistant.sendNow", &bad).is_err(), "{bad}");
    }
    calls(&mut s, q, "", &[("find_messages", json!({"query": "today"}))]);
    let (_, asked) = question(&mut s);
    assert!(said(&asked.turns.last().unwrap().text, "Second"));
}

/// Stopped, or failed, nothing held is said: it waits for the person, who can say it now.
#[test]
fn nothing_held_is_said_after_a_stop() {
    let mut s = ready("held-stop");
    let c = send(&mut s, None, "What came today?");
    question(&mut s);
    say(&mut s, &c, "Only from Zoe", false);
    say(&mut s, &c, "Then archive them", true);
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    assert!(questions(&mut s).is_empty());
    assert_eq!(pending(&mut s, &c).len(), 2, "kept");
    let sent = s.run("assistant.sendNow", &json!({"chat": c, "index": 1})).unwrap();
    assert_eq!(sent["sent"], true, "said at once");
    let (q, asked) = question(&mut s);
    assert!(said(&asked.turns.last().unwrap().text, "Then archive them"));
    fail(&mut s, q, "the model's server: HTTP 503");
    assert!(questions(&mut s).is_empty(), "not after an error");
    assert_eq!(pending(&mut s, &c), [("Only from Zoe".to_string(), false)]);
}

/// A model isn't chosen while it answers, and no more than a chat's limit waits.
#[test]
fn what_is_held_is_bounded() {
    let mut s = ready("held-bounded");
    let c = send(&mut s, None, "What came today?");
    question(&mut s);
    let e = s.run("assistant.send", &json!({"chat": c, "text": "x", "profile": ""})).unwrap_err().to_string();
    assert!(e.contains("once it has answered"), "{e}");
    for n in 0..20 {
        say(&mut s, &c, &format!("{n}"), true);
    }
    let e = s.run("assistant.send", &json!({"chat": c, "text": "one more", "queue": true})).unwrap_err().to_string();
    assert!(e.contains("at most 20"), "{e}");
}
