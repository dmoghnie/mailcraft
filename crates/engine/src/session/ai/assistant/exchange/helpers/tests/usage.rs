//! What a reply used, as its usage detail says it (fork issue 193): a helper's tokens and cost
//! in its parent's once, the time it waited on the person apart from the time it worked, and a
//! model asked in place of another with why.

use super::*;
use crate::{CapStatus, FallbackCause, ModelFallback, RunUsage};

/// The model answers question `id` with `text` and the calls of `tools`, having read `read`
/// tokens and written 10.
fn reads(s: &mut Session, id: u64, text: &str, tools: &[(&str, Value)], read: u64) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let a = AiAnswer { text: text.into(), calls, input_tokens: Some(read), output_tokens: Some(10), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

/// What chat `id`'s latest reply used.
fn used(s: &Session, id: &str) -> RunUsage {
    s.run_usage(&s.ai_traces(Some(id))[0])
}

/// A helper's tokens and cost are in its parent's reply once: the parent's usage is its own
/// and its helper's together and says how many helpers that includes; the helper's is its own,
/// held to its parent's limits.
#[test]
fn a_helpers_tokens_and_cost_are_in_its_parents_usage_once() {
    let (mut s, m, _) = ready("usage-helpers");
    // A millionth a token read, and a reply allowed a whole unit.
    let mut p = s.prefs.ai.profile(&m.local).unwrap().clone();
    p.prices = serde_json::from_value(json!({"read": 1_000_000, "written": 0})).unwrap();
    p.spend_reply = Some(1_000_000);
    s.prefs.ai.profiles.retain(|x| x.id != m.local);
    s.prefs.ai.profiles.push(p);
    let c = send(&mut s, "Look into the storyboard");
    let (q, _) = question(&mut s);
    reads(&mut s, q, "", &[(DELEGATE, json!({"task": "Find the storyboard", "profile": m.local}))], 100);
    let h = s.ai.assistant.heads().find(|x| x.parent.as_deref() == Some(c.as_str())).map(|x| x.id.clone()).unwrap();
    let (q, _) = question(&mut s);
    reads(&mut s, q, "It's in the Inbox.", &[], 300);
    let (q, _) = question(&mut s);
    reads(&mut s, q, "Found it.", &[], 50);
    let (parent, helper) = (used(&s, &c), used(&s, &h));
    assert_eq!((helper.read, helper.cost, helper.helpers), (300, Some(300), 0), "the helper's own");
    assert_eq!(helper.cap, CapStatus::OfParent);
    assert_eq!((parent.read, parent.cost, parent.helpers), (450, Some(450), 1), "its own 150 and its helper's 300, once");
    assert_eq!(parent.cap, CapStatus::Within { most: 1_000_000 });
    assert_eq!((parent.profile.as_str(), parent.model.as_str(), parent.server.as_str()), ("Local", "llama3.2", "localhost:11434"));
}

/// The time a reply waits on the person to decide what it proposed is apart from the time it
/// works: counted as it goes while it waits, and kept once they decided.
#[test]
fn the_time_a_reply_waits_on_the_person_is_apart_from_the_time_it_works() {
    let (mut s, _, _) = ready("usage-waiting");
    let key = s.list.first().map(|x| x.key.to_id()).expect("the sample's mail");
    let began = s.clock.now;
    let c = send(&mut s, "Flag the first message");
    let (q, _) = question(&mut s);
    s.set_clock(began + 20, 0);
    calls(&mut s, q, "", &[("mark_messages", json!({"ids": [key], "flagged": true}))]);
    assert!(chat_of(&mut s, &c).waits_on_person(), "it proposes the change");
    // A minute before the person decides: counted while it waits.
    s.set_clock(began + 80, 0);
    let waiting = used(&s, &c);
    assert_eq!((waiting.active, waiting.waited), (20, 60));
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true})).unwrap();
    let (q, _) = question(&mut s);
    s.set_clock(began + 90, 0);
    answer(&mut s, q, "Flagged.");
    let done = used(&s, &c);
    assert_eq!((done.active, done.waited), (30, 60), "the minute it waited isn't time it worked");
}

/// A model asked in place of the one the chat would ask is recorded with why: the first one's
/// question failed, or it had used its budget.
#[test]
fn a_model_asked_in_place_of_another_is_recorded_with_why() {
    let (mut s, m, _) = ready("usage-fallback");
    let spare = json!({"name": "Spare", "api": "openAi", "url": "http://localhost:8080/v1/", "model": "small"});
    let spare = s.run("ai.saveProfile", &spare).unwrap()["id"].as_str().unwrap().to_string();
    let local =
        json!({"id": m.local, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2", "fallback": spare, "budget": 1_000});
    s.run("ai.saveProfile", &local).unwrap();
    s.take_jobs();
    // Its question fails: the model it falls back to is asked.
    let c = send(&mut s, "Hello");
    let (q, _) = question(&mut s);
    fail(&mut s, q, "connection refused");
    let (q, _) = question(&mut s);
    reads(&mut s, q, "Hi.", &[], 2_000);
    let failed = used(&s, &c);
    assert_eq!(failed.fallbacks, [ModelFallback { from: "Local".into(), to: "Spare".into(), cause: FallbackCause::Failed }]);
    assert_eq!((failed.profile.as_str(), failed.server.as_str()), ("Spare", "localhost:8080"), "the one that answered");
    // Its own model answers the next chat, and uses its budget up.
    s.take_jobs();
    let c = send(&mut s, "Hello again");
    let (q, _) = question(&mut s);
    reads(&mut s, q, "Hi.", &[], 1_500);
    assert!(used(&s, &c).fallbacks.is_empty(), "its own model");
    // Past its budget: the chat after that asks the fallback from the start.
    s.take_jobs();
    let c = send(&mut s, "And again");
    let (q, _) = question(&mut s);
    reads(&mut s, q, "Hi.", &[], 10);
    assert_eq!(used(&s, &c).fallbacks, [ModelFallback { from: "Local".into(), to: "Spare".into(), cause: FallbackCause::OverBudget }]);
}
