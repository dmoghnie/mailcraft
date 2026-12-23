//! The review inbox's engine (design C, section 8): one list of what waits for the person
//! across chats, automations and loops, decided chat by chat; a delete, a message sent and what
//! can't be undone from a run arriving mail started are never decided with others (fork issue
//! 184): named in a set, each is skipped and said, and the rest of the set is decided.

use mailcraft_model::{AiToolCall, loops::SEND_IN_LOOP};
use serde_json::{Value, json};

use super::chats::*;
use crate::Session;

/// What `review.list` gives.
fn listed(s: &mut Session) -> Vec<Value> {
    s.run("review.list", &json!({})).unwrap()["items"].as_array().unwrap().clone()
}

/// The newest chat's id.
fn newest(s: &mut Session) -> String {
    s.run("assistant.chats", &json!({})).unwrap()["chats"][0]["id"].as_str().unwrap().to_string()
}

/// A new chat whose model calls `tools` at once: its id.
fn proposing(s: &mut Session, tools: &[(&str, Value)]) -> String {
    let c = send(s, None, "Tidy up");
    let (q, _) = question(s);
    calls(s, q, "", tools);
    c
}

/// The run of chat `c`'s call `call`: its state.
fn state(s: &mut Session, c: &str, call: &str) -> String {
    let v = chat(s, c);
    let runs = v["chat"]["runs"].as_array().unwrap();
    runs.iter().find(|r| r["call"] == call).map(|r| r["state"].as_str().unwrap().to_string()).unwrap()
}

/// Two chats and an automation's run: every proposal is listed once, newest first, with where
/// it came from; several are decided together, a delete among them skipped and declined on its
/// own, and each chat goes on once nothing of it waits.
#[test]
fn the_list_gathers_every_chat_and_automation_and_decides_them() {
    let mut s = ready("review-list");
    let story = id_of(&mut s, STORYBOARD);
    let first = proposing(&mut s, &[("mark_messages", json!({"ids": [story], "flagged": true})), ("delete_messages", json!({"ids": [story]}))]);
    s.clock.now += 60;
    let second = proposing(&mut s, &[("mark_messages", json!({"ids": [story], "read": false}))]);
    s.clock.now += 60;
    s.run("automation.save", &json!({"name": "Morning sort", "job": "Sort it", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
    let auto = s.run("automation.run", &json!({"name": "Morning sort"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [story], "folder": "archive"}))]);

    let items = listed(&mut s);
    let row =
        |c: &str, call: &str| items.iter().find(|i| i["chat"] == c && i["call"] == call).cloned().unwrap_or_else(|| panic!("{c} {call}: {items:?}"));
    assert_eq!(items.len(), 4, "{items:?}");
    assert_eq!(items[0]["chat"], auto.as_str(), "newest first");
    assert_eq!((row(&auto, "call_0")["origin"].as_str(), row(&auto, "call_0")["automation"].as_str()), (Some("runNow"), Some("Morning sort")));
    assert_eq!(row(&first, "call_0")["origin"], "chat");
    assert_eq!((row(&first, "call_0")["reversible"].as_bool(), row(&first, "call_0")["bulk"].as_bool()), (Some(true), Some(true)));
    // A delete to Deleted Items isn't Always allow's, nor decided with others: the list says
    // why.
    assert_eq!((row(&first, "call_1")["reversible"].as_bool(), row(&first, "call_1")["bulk"].as_bool()), (Some(false), Some(false)));
    assert_eq!((row(&first, "call_1")["alone"].as_str(), row(&first, "call_0").get("alone")), (Some("deletes"), None));
    assert_eq!(row(&second, "call_0")["accounts"], json!(["sample"]));

    let items = json!([{"chat": first, "call": "call_0"}, {"chat": second, "call": "call_0"}, {"chat": first, "call": "call_1"}]);
    let decided = s.run("review.decide", &json!({"items": items, "approve": false})).unwrap();
    assert_eq!((decided["decided"].as_u64(), decided["failed"].as_array().map(Vec::len)), (Some(2), Some(0)), "{decided}");
    assert_eq!((decided["skipped"][0]["call"].as_str(), decided["skipped"][0]["code"].as_str()), (Some("call_1"), Some("deletes")), "{decided}");
    assert_eq!((decided["pending"].as_u64(), state(&mut s, &first, "call_1").as_str()), (Some(1), "proposed"), "{decided}");
    // On its own, it's declined.
    let alone = s.run("review.decide", &json!({"items": [{"chat": first, "call": "call_1"}], "approve": false})).unwrap();
    assert_eq!(alone["decided"], 1, "{alone}");
    assert_eq!(state(&mut s, &first, "call_1"), "declined");
    // Both chats went on: their models are asked again.
    assert_eq!(questions(&mut s).len(), 2);
    let left = listed(&mut s);
    assert_eq!(left.len(), 1, "{left:?}");
    let done = s.run("review.decide", &json!({"items": [{"chat": auto, "call": "call_0"}], "approve": true})).unwrap();
    assert_eq!(done["decided"], 1);
    assert_eq!(message(&mut s, "Archive", STORYBOARD).key.folder, "Archive");
    assert!(listed(&mut s).is_empty());
    let gone = s.run("review.decide", &json!({"items": [{"chat": auto, "call": "call_0"}], "approve": true})).unwrap();
    assert_eq!(gone["failed"].as_array().map(Vec::len), Some(1), "decided already: {gone}");
}

/// From a run arriving mail started, a message sent and a change Undo can't put back are
/// approved on their own, never with others: named in a set, each is skipped with why and only
/// what may go together is made. Declined together, the loop's message goes with the rest
/// (owner decision 1); the delete is still decided on its own.
#[test]
fn a_send_from_a_mail_started_run_is_never_approved_in_bulk() {
    let mut s = ready("review-bulk");
    let story = id_of(&mut s, STORYBOARD);
    s.run("automation.save", &json!({"name": "Bills", "job": "File the bills", "when": {"kind": "arrives"}})).unwrap();
    arrives(&mut s, 9_001, "Invoice 42");
    let (q, _) = question(&mut s);
    let c = newest(&mut s);
    calls(&mut s, q, "", &[("mark_messages", json!({"ids": [story], "flagged": true})), ("delete_messages", json!({"ids": [story]}))]);
    // The run proposes a message in an open loop, too (as its loop tools will).
    let mut kept = s.ai.assistant.chat(&c).cloned().unwrap();
    let send = AiToolCall { id: "call_9".into(), name: SEND_IN_LOOP.into(), input: json!({"loop": "l0000000001", "body": "Paid, thanks."}) };
    let last = kept.turns.last_mut().unwrap();
    last.turn.calls.push(send.clone());
    let run = crate::ToolRun { call: send.id.clone(), tool: send.name.clone(), state: crate::RunState::Proposed, ..kept.runs[0].clone() };
    kept.runs.push(run);
    s.chat_put_for_tests(kept);

    let items = listed(&mut s);
    let bulk = |call: &str| items.iter().find(|i| i["call"] == call).and_then(|i| i["bulk"].as_bool()).unwrap();
    assert!(bulk("call_0"), "a flag Undo puts back: {items:?}");
    assert!(!bulk("call_1"), "a delete, from mail: {items:?}");
    assert!(!bulk("call_9"), "a message sent: {items:?}");
    let why = |call: &str| items.iter().find(|i| i["call"] == call).map(|i| i["alone"].clone()).unwrap();
    assert_eq!((why("call_1"), why("call_9")), (json!("deletes"), json!("loopSend")), "{items:?}");
    let decline = |call: &str| items.iter().find(|i| i["call"] == call).and_then(|i| i["declineBulk"].as_bool()).unwrap();
    assert_eq!((decline("call_0"), decline("call_1"), decline("call_9")), (true, false, true), "{items:?}");
    let all = json!([{"chat": c, "call": "call_0"}, {"chat": c, "call": "call_1"}, {"chat": c, "call": "call_9"}]);
    let codes = |v: &Value| v["skipped"].as_array().unwrap().iter().filter_map(|k| k["code"].as_str().map(str::to_string)).collect::<Vec<_>>();
    // Approved together: the flag is made; the delete and the loop's message are skipped.
    let approved = s.run("review.decide", &json!({"items": all, "approve": true})).unwrap();
    assert_eq!((approved["decided"].as_u64(), codes(&approved)), (Some(1), vec!["deletes".to_string(), "loopSend".to_string()]), "{approved}");
    assert!(approved["skipped"].as_array().unwrap().iter().all(|k| k["why"].as_str().is_some_and(|w| w.contains("on its own"))), "{approved}");
    assert_eq!((state(&mut s, &c, "call_1"), state(&mut s, &c, "call_9")), ("proposed".to_string(), "proposed".to_string()));
    // Declined together: the loop's message with the rest, the delete left to its own card.
    let declined = s.run("review.decide", &json!({"items": all, "approve": false})).unwrap();
    assert_eq!((declined["decided"].as_u64(), codes(&declined)), (Some(1), vec!["notWaiting".to_string(), "deletes".to_string()]), "{declined}");
    assert_eq!((state(&mut s, &c, "call_1"), state(&mut s, &c, "call_9")), ("proposed".to_string(), "declined".to_string()));
    // Alone, the delete is decided.
    let one = s.run("review.decide", &json!({"items": [{"chat": c, "call": "call_1"}], "approve": false})).unwrap();
    assert_eq!(one["decided"], 1, "{one}");
}

/// Deciding from the review inbox is the person's alone: no outside agent may, and the
/// assistant can't reach it.
#[test]
fn deciding_from_the_review_inbox_is_the_persons_alone() {
    let mut s = ready("review-person");
    s.prefs.agents_run = true;
    let refused = s.agent_may_run("review.decide", &json!({"items": [], "approve": true})).unwrap_err();
    assert!(refused.contains("review inbox"), "{refused}");
    assert!(s.assistant_exposed("review.decide", &json!({})).is_err());
    assert!(s.agent_may_run("review.list", &json!({})).is_ok());
}

/// What may go only on its own is checked itself, not looked up in the list: the list stops at
/// 500, and a delete from a run arriving mail started, past it, is still skipped with others.
#[test]
fn one_past_the_list_is_still_never_approved_in_bulk() {
    let mut s = ready("review-past-the-list");
    let story = id_of(&mut s, STORYBOARD);
    let first = proposing(&mut s, &[("mark_messages", json!({"ids": [story], "flagged": true}))]);
    // 500 more of the person's own, waiting: the list is full before the mail's run.
    let mut kept = s.ai.assistant.chat(&first).cloned().unwrap();
    for n in 1..=500 {
        let mark = AiToolCall { id: format!("call_m{n}"), name: "mark_messages".into(), input: json!({"ids": [story], "read": n % 2 == 0}) };
        kept.turns.last_mut().unwrap().turn.calls.push(mark.clone());
        kept.runs.push(crate::ToolRun { call: mark.id.clone(), ..kept.runs[0].clone() });
    }
    s.chat_put_for_tests(kept);
    questions(&mut s);
    s.run("automation.save", &json!({"name": "Bills", "job": "File the bills", "when": {"kind": "arrives"}})).unwrap();
    arrives(&mut s, 9_001, "Invoice 42");
    let (q, _) = question(&mut s);
    let c = newest(&mut s);
    calls(&mut s, q, "", &[("delete_messages", json!({"ids": [story]}))]);
    assert!(!listed(&mut s).iter().any(|i| i["chat"] == c.as_str()), "past the list");

    let both = json!([{"chat": first, "call": "call_0"}, {"chat": c, "call": "call_0"}]);
    let decided = s.run("review.decide", &json!({"items": both, "approve": true})).unwrap();
    assert_eq!((decided["skipped"][0]["chat"].as_str(), decided["skipped"][0]["code"].as_str()), (Some(c.as_str()), Some("deletes")), "{decided}");
    assert_eq!(state(&mut s, &c, "call_0"), "proposed", "the delete still waits");
    assert_eq!(message(&mut s, "INBOX", STORYBOARD).key.folder, "INBOX", "nothing deleted");
}

/// What deletes is said so, a command's too (a sender's pile swept, a notification's messages
/// deleted, a contact group): the window never ticks it with others. A notification's messages
/// marked read, a flag and a new folder don't delete.
#[test]
fn what_deletes_is_said_so_a_commands_too() {
    let mut s = ready("review-deletes");
    let story = id_of(&mut s, STORYBOARD);
    let c = proposing(
        &mut s,
        &[
            ("mark_messages", json!({"ids": [story], "flagged": true})),
            ("delete_messages", json!({"ids": [story]})),
            ("run_command", json!({"command": "mail.sweepPile", "params": {"key": story}})),
            ("run_command", json!({"command": "notice.act", "params": {"action": "delete", "keys": [story]}})),
            ("run_command", json!({"command": "notice.act", "params": {"action": "read", "keys": [story]}})),
            ("create_folder", json!({"name": "Workflow Alerts"})),
        ],
    );
    let items = s.review_waiting();
    let deletes = |call: &str| items.iter().find(|i| i.chat == c && i.call == call).map(|i| i.deletes).unwrap_or_else(|| panic!("{call}: {items:?}"));
    let said: Vec<bool> = (0..6).map(|n| deletes(&format!("call_{n}"))).collect();
    assert_eq!(said, [false, true, true, true, false, false], "{items:?}");
}

/// Each proposal that waits says why it's asked rather than made under a rule (fork issue 188),
/// and a change a rule made keeps which rule: nothing covers a mark; a delete is always asked,
/// paused or not; with Always allow paused, that's why a move is asked; and a run arriving mail
/// started asks each change.
#[test]
fn a_proposal_says_why_its_asked_and_a_change_made_keeps_its_rule() {
    use crate::allowing::{AllowSource, Allowable, Why};
    let mut s = ready("review-why");
    let story = id_of(&mut s, STORYBOARD);
    let other = s.list.iter().find(|m| m.subject != STORYBOARD).map(|m| m.key.to_id()).unwrap();
    s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"]})).unwrap();
    let tools = [
        ("move_messages", json!({"ids": [story], "folder": "archive"})),
        ("mark_messages", json!({"ids": [other], "flagged": true})),
        ("delete_messages", json!({"ids": [other]})),
    ];
    let c = proposing(&mut s, &tools);
    let under = s.ai.assistant.chat(&c).and_then(|k| k.allowed_under("call_0")).map(|u| (u.action.clone(), u.source.clone()));
    assert_eq!(under, Some((Allowable::MoveMessages, AllowSource::Chats)), "made under the rule for moves in chats");
    assert!(s.ai.assistant.chat(&c).is_some_and(|k| k.allowed_under("call_1").is_none()), "the mark wasn't made");
    let why = |s: &mut Session, chat: &str, call: &str| s.review_waiting().into_iter().find(|i| i.chat == chat && i.call == call).map(|i| i.asked);
    assert_eq!(why(&mut s, &c, "call_1"), Some(Some(Why::NoRule)));
    assert_eq!(why(&mut s, &c, "call_2"), Some(Some(Why::NotReversible)));
    // A rule made since covers the mark as things are now: nothing to say of why it's asked.
    s.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample"]})).unwrap();
    assert_eq!(why(&mut s, &c, "call_1"), Some(None));
    // Paused: that's why a mark is asked; a delete is asked whatever is paused.
    s.run("assistant.allowPause", &json!({"on": true})).unwrap();
    assert_eq!(why(&mut s, &c, "call_1"), Some(Some(Why::Paused)));
    assert_eq!(why(&mut s, &c, "call_2"), Some(Some(Why::NotReversible)));
    s.run("assistant.allowPause", &json!({"on": false})).unwrap();
    // A run arriving mail started: each change is asked, whatever the rules.
    s.run("automation.save", &json!({"name": "Bills", "job": "File the bills", "when": {"kind": "arrives"}})).unwrap();
    arrives(&mut s, 9_001, "Invoice 42");
    let (q, _) = questions(&mut s).pop().expect("the run asks its model");
    let by_mail = newest(&mut s);
    calls(&mut s, q, "", &[("mark_messages", json!({"ids": [other], "flagged": false}))]);
    assert_eq!(why(&mut s, &by_mail, "call_0"), Some(Some(Why::StartedByMail)));
}
