//! What a chat sends its model: the same each time but for what's new, so a server can reuse
//! what it read of it before.

use super::*;

mod contracts;
mod held;
mod versions;

/// The system prompt stays the same as the minutes pass; the time goes with what the person
/// says, each turn with its own.
#[test]
fn the_system_prompt_stays_the_same_as_time_passes() {
    let mut s = ready("sent-time");
    let id = send(&mut s, None, "What came today?");
    let (q, first) = question(&mut s);
    calls(&mut s, q, "Nothing yet.", &[]);
    let at_first = s.clock.now;
    s.clock.now += 90;
    send(&mut s, Some(&id), "And now?");
    let (_, second) = question(&mut s);
    assert_eq!(first.system, second.system);
    let when = |at| format!("(Sent {})\n\n", mailcraft_model::dates::full_time(at, &s.clock));
    assert_eq!(first.turns[0].text, format!("{}What came today?", when(at_first)));
    assert_eq!(second.turns[0].text, first.turns[0].text, "a turn is sent as it was");
    assert_eq!(second.turns[2].text, format!("{}And now?", when(s.clock.now)));
}

/// The model's thinking, as its server gave it with a call, goes back with that turn at the
/// next step unchanged: a model that thinks between its tool calls goes on from it.
#[test]
fn the_models_thinking_goes_back_with_its_turn() {
    let mut s = ready("assistant-thoughts");
    send(&mut s, None, "Which folders are there?");
    let (q, _) = question(&mut s);
    let thought = mailcraft_model::AiThought { at: 0, thinking: "List them.".into(), signature: "sig".into(), ..Default::default() };
    let call = AiToolCall { id: "call_0".into(), name: "list_folders".into(), input: json!({}) };
    let a = AiAnswer { calls: vec![call], thinking: "List them.".into(), thoughts: vec![thought.clone()], ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(a), error: None } });
    let (_, next) = question(&mut s);
    let said = next.turns.iter().find(|t| !t.calls.is_empty()).expect("the turn that called");
    assert_eq!(said.thoughts, [thought]);
}
