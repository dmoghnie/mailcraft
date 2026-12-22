//! What a helper proposes goes to the person in the chat that started it: approved, declined or
//! always allowed there, undone there, listed there for review, and heard of by its model.

use super::*;

const STORYBOARD: &str = "Storyboard review on Thursday";

/// A chat whose model hands tidying to a helper on the local model, which finds the storyboard
/// review and then proposes `tool` with `input` (its `ids` and `reply_to` the message's name),
/// and answers: the chat's id, and the message's id.
fn helper_proposes(s: &mut Session, m: &Models, tool: &str, mut input: Value) -> (String, String) {
    let story = message(s, STORYBOARD);
    let name = crate::assistant_message_link(&story).replace(crate::ASSISTANT_LINK, "");
    for field in ["ids", "reply_to"] {
        match input.get(field) {
            Some(Value::Array(_)) => input[field] = json!([name]),
            Some(Value::String(_)) => input[field] = json!(name),
            _ => {}
        }
    }
    let c = send(s, "Tidy the storyboard mail");
    let (q, _) = question(s);
    calls(s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard review and tidy it", "profile": m.local}))]);
    let (q, _) = question(s);
    calls(s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (q, _) = question(s);
    calls(s, q, "", &[(tool, input)]);
    let (q, asked) = question(s);
    let heard = &asked.turns.last().unwrap().results[0].content;
    assert!(heard.contains("Proposed to the person through the assistant"), "the helper goes on: {heard}");
    answer(s, q, "I proposed it.");
    (c, story)
}

/// Whether the inbox lists a message with subject `subject`.
fn in_inbox(s: &mut Session, subject: &str) -> bool {
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.list.iter().any(|m| m.subject == subject)
}

/// A helper's move is the person's to approve in the chat that started it, named there by the
/// message's full id; approved, it's made, the chat's model hears so after the helper's answer,
/// and Undo in that chat puts it back. The review inbox lists it as the chat's.
#[test]
fn a_helpers_move_is_approved_in_the_parent_and_undone_there() {
    let (mut s, m, _) = ready("helpers-lift-move");
    let (c, story) = helper_proposes(&mut s, &m, "move_messages", json!({"ids": [], "folder": "archive"}));
    assert!(questions(&mut s).is_empty(), "the chat waits for the person");
    let parent = chat_of(&mut s, &c);
    assert!(parent.waits_on_person());
    let lifted = parent.runs.iter().find(|r| r.part_of.as_deref() == Some("call_0")).unwrap();
    assert!(lifted.call.starts_with("call_0#") && lifted.state == RunState::Proposed, "{}", lifted.call);
    let call = lifted.call.clone();
    assert_eq!(lifted.input["ids"], json!([story]), "named by its full id");
    assert_eq!(parent.runs[0].state, RunState::Ran, "the helper answered");
    let review = s.review_items(None);
    assert!(review.iter().any(|i| i.chat == c && i.call == call), "listed as the chat's");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(!in_inbox(&mut s, STORYBOARD), "moved");
    let (_, back) = question(&mut s);
    let r = &back.turns.last().unwrap().results[0];
    assert!(r.content.contains("I proposed it.") && r.content.contains("What it proposed:") && r.content.contains("approved"), "{}", r.content);
    let undone = s.run("assistant.undoMade", &json!({"chat": c, "call": call})).unwrap();
    assert_eq!(undone["undone"].as_array().map(Vec::len), Some(1), "{undone}");
    assert!(in_inbox(&mut s, STORYBOARD), "put back");
}

/// Declined in the chat that started it, a helper's change isn't made, and that chat's model
/// hears the person declined it.
#[test]
fn a_helpers_change_declined_is_heard_by_the_parent() {
    let (mut s, m, _) = ready("helpers-lift-decline");
    let (c, _) = helper_proposes(&mut s, &m, "mark_messages", json!({"ids": [], "flagged": true}));
    s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
    let (_, back) = question(&mut s);
    let r = &back.turns.last().unwrap().results[0].content;
    assert!(r.contains("the person declined"), "{r}");
}

/// A change the person always allows is made at once in the chat that started the helper, as
/// its own would be: nothing waits for them.
#[test]
fn a_helpers_change_always_allowed_is_made_unasked() {
    let (mut s, m, _) = ready("helpers-lift-always");
    s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"]})).unwrap();
    let (c, _) = helper_proposes(&mut s, &m, "move_messages", json!({"ids": [], "folder": "archive"}));
    let parent = chat_of(&mut s, &c);
    let lifted = parent.runs.iter().find(|r| r.part_of.is_some()).unwrap();
    assert!(lifted.state == RunState::Done && lifted.by_always, "{:?}", lifted.state);
    assert!(!parent.waits_on_person());
    let (_, back) = question(&mut s);
    assert!(back.turns.last().unwrap().results[0].content.contains("approved"));
    assert!(!in_inbox(&mut s, STORYBOARD));
}

/// A message a helper writes is a draft for the person to approve in the chat that started it.
#[test]
fn a_message_a_helper_writes_is_proposed_in_the_parent() {
    let (mut s, m, _) = ready("helpers-lift-write");
    let (c, story) = helper_proposes(&mut s, &m, "write_message", json!({"reply_to": "", "body": "Thanks, Zoe."}));
    let parent = chat_of(&mut s, &c);
    let lifted = parent.runs.iter().find(|r| r.part_of.is_some()).unwrap();
    assert_eq!((lifted.tool.as_str(), lifted.state), ("write_message", RunState::Proposed));
    assert_eq!(lifted.input["reply_to"], json!(story));
}

/// What a helper proposes names the mail it read: the chat it goes to holds that mail from then
/// on, as it would once the helper answered. Stopped before the helper answers, that chat still
/// says what was proposed (a subject of the local-only sample), so it's never asked of the cloud.
#[test]
fn a_helpers_proposal_puts_its_mail_in_the_parent() {
    let (mut s, m, _) = ready("helpers-lift-holds");
    let story = message(&s, STORYBOARD);
    let c = send(&mut s, "Tidy the storyboard mail");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard review and flag it", "profile": m.local}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("mark_messages", json!({"ids": [story], "flagged": true}))]);
    let parent = chat_of(&mut s, &c);
    assert!(parent.runs.iter().any(|r| r.part_of.is_some() && r.state == RunState::Proposed), "lifted");
    assert!(parent.accounts.contains(&"sample".to_string()), "{:?}", parent.accounts);
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    assert!(chat_of(&mut s, &c).accounts.contains(&"sample".to_string()));
    // The chat moved to the cloud model: its next question, which says what the helper
    // proposed, isn't asked there.
    s.take_jobs();
    s.run("assistant.model", &json!({"chat": c, "profile": m.cloud})).unwrap();
    let _ = s.run("assistant.send", &json!({"chat": c, "text": "Go on"}));
    for (_, q) in questions(&mut s) {
        let said: String = q.turns.iter().flat_map(|t| t.results.iter().map(|r| r.content.as_str()).chain([t.text.as_str()])).collect();
        assert!(!said.contains(STORYBOARD), "the sample's mail went to the cloud model: {said}");
    }
}
