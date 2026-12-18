//! What helpers spend: counted in the reply of the chat that started them and held to its limits
//! (its cost and its time), each one's reply listed in its parent's, and its questions recorded
//! as a helper's, under its parent's feature in Spending.

use super::*;
use crate::session::ai::budget::AiFeature;
use crate::session::ai::budget::UsageRange;

/// The model answers question `id` with `text` and the calls of `tools`, having read `read`
/// tokens and written 10.
fn reading(s: &mut Session, id: u64, text: &str, tools: &[(&str, Value)], read: u64) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let a = AiAnswer { text: text.into(), calls, input_tokens: Some(read), output_tokens: Some(10), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

/// Profile `id` priced at a millionth a token read, and allowed `most` millionths a reply.
fn priced(s: &mut Session, id: &str, most: u64) {
    let mut p = s.prefs.ai.profile(id).unwrap().clone();
    p.prices = serde_json::from_value(json!({"read": 1_000_000, "written": 0})).unwrap();
    p.spend_reply = Some(most);
    s.prefs.ai.profiles.retain(|x| x.id != id);
    s.prefs.ai.profiles.push(p);
}

/// The reply records of chat `id`, newest first.
fn traces(s: &Session, id: &str) -> Vec<ReplyTrace> {
    s.ai_traces(Some(id))
}

/// The helper chat chat `parent` started, by id.
fn helper_of_chat(s: &Session, parent: &str) -> String {
    s.ai.assistant.heads().find(|h| h.parent.as_deref() == Some(parent)).map(|h| h.id.clone()).unwrap()
}

/// What a helper costs is counted in its parent's reply: past what its parent's model may cost
/// for one, the helper stops at once, saying it's the assistant's limit, and the parent stops
/// there too, nothing more asked. Each reply lists the other.
#[test]
fn a_helpers_cost_stops_it_and_its_parent_at_the_parents_most() {
    let (mut s, m, _) = ready("helpers-cost");
    priced(&mut s, &m.local, 1_000);
    let c = send(&mut s, "Look into the storyboard");
    let (q, _) = question(&mut s);
    reading(&mut s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard", "profile": m.local}))], 100);
    let h = helper_of_chat(&s, &c);
    let (q, asked) = question(&mut s);
    assert!(asked.system.starts_with("You are a helper"));
    reading(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))], 1_000);
    assert!(questions(&mut s).is_empty(), "past the parent's cost: nothing more asked");
    let helper = chat_of(&mut s, &h);
    let e = helper.error.unwrap_or_default();
    assert!(e.contains("stopped after costing what the assistant's reply it works for may cost"), "{e}");
    let parent = chat_of(&mut s, &c);
    assert_eq!(parent.runs[0].state, RunState::Failed, "{}", parent.runs[0].result);
    assert!(parent.error.is_some_and(|e| e.contains("stopped after")));
    let p = &traces(&s, &c)[0];
    assert_eq!((p.end, p.limit, p.cost), (TraceEnd::Limit, Some(ReplyLimit::Money), Some(1_100)), "the helper's cost counts in the parent's");
    assert_eq!(p.helpers, std::slice::from_ref(&h));
    assert_eq!(p.read, 1_100);
    let t = &traces(&s, &h)[0];
    assert_eq!((t.parent.as_deref(), t.parent_call.as_deref()), (Some(c.as_str()), Some("call_0")));
    assert_eq!((t.end, t.limit, t.cost), (TraceEnd::Limit, Some(ReplyLimit::Money), Some(1_000)));
}

/// A helper's time is its parent's reply's: once that's past, the helper sums up what it found,
/// saying whose time ran out, and gives it back; its own profile's shorter time doesn't count.
#[test]
fn the_parents_time_ends_a_helper() {
    let (mut s, m, _) = ready("helpers-time");
    let c = send(&mut s, "Look into the storyboard");
    let (q, _) = question(&mut s);
    // The helper asks the cloud model (15 minutes a reply); its parent the local one (30).
    reading(&mut s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard", "profile": m.cloud}))], 100);
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("and 30 minutes, shared with the assistant"), "{}", asked.system);
    s.set_clock(s.clock.now + REPLY_SECONDS_MOST + 60, 0);
    reading(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))], 100);
    let (q, asked) = question(&mut s);
    let note = &asked.turns.last().unwrap().results[0].content;
    assert!(!note.contains("stopped after"), "its own profile's 15 minutes don't stop it: {note}");
    s.set_clock(s.clock.now + REPLY_SECONDS_LOCAL, 0);
    reading(&mut s, q, "", &[("find_messages", json!({"query": "frames"}))], 100);
    let (q, asked) = question(&mut s);
    let note = &asked.turns.last().unwrap().results[0].content;
    assert!(note.contains("stopped after 30 minutes, the time the assistant's reply it works for may take"), "{note}");
    reading(&mut s, q, "Nothing found in time.", &[], 100);
    let (_, back) = question(&mut s);
    let r = &back.turns.last().unwrap().results[0];
    assert!(
        r.content.contains("Nothing found in time.") && r.content.contains("It stopped: MailCraft's AI stopped after 30 minutes"),
        "{}",
        r.content
    );
    let h = helper_of_chat(&s, &c);
    assert_eq!(traces(&s, &h)[0].limit, Some(ReplyLimit::Time));
}

/// A helper stopped at its steps says its own: fewer than its parent's.
#[test]
fn a_helper_stopped_at_its_steps_says_its_own() {
    let (mut s, m, _) = ready("helpers-steps");
    let c = send(&mut s, "Look into the storyboard");
    let (q, _) = question(&mut s);
    reading(&mut s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard", "profile": m.local}))], 10);
    for n in 0..=HELPER_STEPS_MOST {
        let (q, _) = question(&mut s);
        reading(&mut s, q, "", &[("find_messages", json!({"query": format!("q{n}")}))], 10);
    }
    let (q, asked) = question(&mut s);
    let note = &asked.turns.last().unwrap().results[0].content;
    assert!(note.contains(&format!("stopped after {HELPER_STEPS_MOST} steps")), "{note}");
    reading(&mut s, q, "Found little.", &[], 10);
    let h = helper_of_chat(&s, &c);
    let e = chat_of(&mut s, &h).error.unwrap_or_default();
    assert!(e.contains(&format!("stopped after {HELPER_STEPS_MOST} steps")), "{e}");
}

/// A helper's questions are recorded as a helper's, with its own model, and counted in
/// Spending under its parent's feature: the person's chat, or an automation's.
#[test]
fn a_helpers_questions_are_recorded_as_a_helpers() {
    let (mut s, m, _) = ready("helpers-record");
    send(&mut s, "Look into the storyboard");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard"}))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Nothing.");
    let helper: Vec<_> = s.ai.log.iter().map(|(_, e)| e).filter(|e| e.purpose == "assistant helper").collect();
    assert_eq!(helper.len(), 1, "{:?}", s.ai.log);
    let cloud = s.prefs.ai.profile(&m.cloud).unwrap().name.clone();
    assert_eq!(helper[0].profile, cloud, "its own model");
    let report = s.ai_usage_report(UsageRange::Today);
    assert_eq!(report.features.get(&AiFeature::Chat).map(|u| u.asks), Some(2), "the chat's question and its helper's");
    assert_eq!(AiFeature::of_purpose("assistant helper"), AiFeature::Chat);
    assert_eq!(AiFeature::of_purpose("automation helper"), AiFeature::Automations);
    let auto = Chat { helper: Some(HelperOf::default()), automation_origin: Some(AutomationOrigin::Schedule), ..Chat::default() };
    assert_eq!(purpose_of(&auto, "assistant"), "automation helper");
}

/// A helper still waiting for a place when the reply that asked for it is past what it may cost
/// never starts: nothing more is asked of any model, its call says why, and the chat stops once
/// the helper at work has answered.
#[test]
fn a_helper_waiting_to_start_never_starts_past_the_parents_cost() {
    let (mut s, m, _) = ready("helpers-cost-queued");
    priced(&mut s, &m.local, 1_000);
    let c = send(&mut s, "Look three ways");
    let (q, _) = question(&mut s);
    let ask = |task: &str| (DELEGATE, json!({"task": task, "profile": m.local}));
    reading(&mut s, q, "", &[ask("First look"), ask("Second look"), ask("Third look")], 10);
    let asked = questions(&mut s);
    assert_eq!(asked.len(), 2, "two at work at once");
    reading(&mut s, asked[0].0, "", &[("find_messages", json!({"query": "storyboard"}))], 1_000);
    assert!(questions(&mut s).is_empty(), "past the chat's cost: the third never asks");
    reading(&mut s, asked[1].0, "Nothing in the second.", &[], 10);
    assert!(questions(&mut s).is_empty(), "nothing more asked");
    let parent = chat_of(&mut s, &c);
    let third = parent.runs.iter().find(|r| r.call == "call_2").unwrap();
    assert_eq!(third.state, RunState::Failed);
    assert!(third.result.contains("not started"), "{}", third.result);
    assert_eq!(s.ai.assistant.heads().filter(|h| h.parent.as_deref() == Some(c.as_str())).count(), 2, "no chat begun for it");
    let r = &traces(&s, &c)[0];
    assert_eq!((r.end, r.limit), (TraceEnd::Limit, Some(ReplyLimit::Money)));
}
