//! How each reply went, kept apart from the chat: its questions, steps, tools and tokens, how
//! it ended, never what was said. A reply stops at its tokens or its time as at its steps; time
//! waiting for the person doesn't count. Its time is its model's profile's: as the person set
//! it, else longer for a model on this computer than for a cloud provider's.

use super::*;
use crate::{AiProfile, REPLY_SECONDS_LOCAL, REPLY_SECONDS_MOST, REPLY_TOKENS_MOST};

mod limits;
mod plan;

fn replies(s: &mut Session, chat: Option<&str>) -> Vec<Value> {
    let v = match chat {
        Some(c) => json!({"chat": c}),
        None => json!({}),
    };
    s.run("assistant.trace", &v).unwrap()["replies"].as_array().cloned().unwrap_or_default()
}

/// The model sums up, asked to as its reply reached a limit (told so after what its last calls
/// came to); its server counted nothing of it.
pub(super) fn sums_up(s: &mut Session) {
    let (q, asked) = question(s);
    let told = &asked.turns.last().unwrap().results.last().unwrap().content;
    assert!(told.contains("No more tools run in this reply"), "{told}");
    let a = AiAnswer { text: "Summed up: what's left is said.".into(), input_tokens: Some(0), output_tokens: Some(0), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(a), error: None } });
}

/// The model answers question `id` with a call of `tool`, said to have read `read` tokens.
fn calls_reading(s: &mut Session, id: u64, tool: (&str, Value), read: u64) {
    let call = AiToolCall { id: format!("call_r{id}"), name: tool.0.into(), input: tool.1 };
    let a = AiAnswer { calls: vec![call], input_tokens: Some(read), output_tokens: Some(10), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

#[test]
fn each_reply_is_kept_as_it_went_without_what_was_said() {
    let mut s = ready("assistant-trace");
    let c = send(&mut s, None, "What does Zoe want for Thursday?");
    let (q, _) = question(&mut s);
    assert_eq!(replies(&mut s, Some(&c))[0]["end"], "going");
    calls(&mut s, q, "Let me look.", &[("find_messages", json!({"query": "from:zoe storyboard"})), ("list_folders", json!({}))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "She wants the revised frames for scenes 4 to 7.");
    let r = &replies(&mut s, Some(&c))[0];
    assert_eq!((r["end"].as_str(), r["asks"].as_u64(), r["steps"].as_u64()), (Some("answered"), Some(2), Some(1)), "{r}");
    assert_eq!(r["tools"], json!([{"tool": "find_messages", "state": "ran"}, {"tool": "list_folders", "state": "ran"}]));
    assert_eq!((r["profile"].as_str(), r["chat"].as_str()), (Some("Local"), Some(c.as_str())));
    assert!(r["read"].as_u64() > Some(0) && r["written"].as_u64() > Some(0), "estimated where the server didn't count: {r}");
    assert!(r["ended"].as_i64() >= r["began"].as_i64());

    // A second reply in the chat, failed; another chat's apart.
    send(&mut s, Some(&c), "And Sam?");
    let (q, _) = question(&mut s);
    fail(&mut s, q, "the server went away");
    let other = send(&mut s, None, "Anything from Ana?");
    question(&mut s);
    assert_eq!(replies(&mut s, Some(&c)).iter().map(|r| r["end"].clone()).collect::<Vec<_>>(), [json!("failed"), json!("answered")], "newest first");
    assert_eq!(replies(&mut s, None).len(), 3);
    assert_eq!(replies(&mut s, Some(&other)).len(), 1);

    // Kept across runs, with nothing said in it; one going when MailCraft closed went no further.
    s.take_jobs();
    let kept = std::fs::read_to_string(s.store.as_ref().unwrap().root().join("ai-trace.json")).unwrap();
    for said in ["Zoe", "Thursday", "frames", "Sam", "Ana", "storyboard", "went away"] {
        assert!(!kept.contains(said), "{said} kept: {kept}");
    }
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    let r = replies(&mut again, None);
    assert_eq!(r.iter().map(|r| r["end"].clone()).collect::<Vec<_>>(), [json!("left"), json!("failed"), json!("answered")]);
    assert_eq!(r[2]["tools"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_reply_stops_at_its_tokens_or_its_time_and_the_person_waiting_doesnt_count() {
    let mut s = ready("assistant-limits");
    // A server counting millions of tokens read makes every estimate after it three times
    // larger: room for that, so the reply stops at its tokens, not at its model's context.
    let id = s.prefs.ai.profiles[0].id.clone();
    let v = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2", "context": 131_072});
    s.run("ai.saveProfile", &v).unwrap();
    s.take_jobs();
    let c = send(&mut s, None, "Look around");
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), REPLY_TOKENS_MOST - 20);
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), 100);
    sums_up(&mut s);
    assert!(questions(&mut s).is_empty(), "stopped");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().unwrap().contains(&format!("stopped after using {REPLY_TOKENS_MOST} tokens")), "{v}");
    let r = &replies(&mut s, Some(&c))[0];
    assert_eq!((r["end"].as_str(), r["limit"].as_str(), r["read"].as_u64()), (Some("limit"), Some("tokens"), Some(REPLY_TOKENS_MOST + 80)), "{r}");
    assert_eq!(r["tools"][1]["state"], "failed", "the call past it isn't made");

    // Told to go on, a new reply begins, with tokens of its own.
    send(&mut s, Some(&c), "Go on");
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), 100);
    question(&mut s);
    assert_eq!(replies(&mut s, Some(&c))[0]["end"], "going");

    // A change waits for the person as long as they like; past the time by itself, it stops.
    let c = send(&mut s, None, "Archive Zoe's storyboard mail");
    let story = id_of(&s, STORYBOARD);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [story], "folder": "archive"}))]);
    let now = s.clock.now + 2 * REPLY_SECONDS_LOCAL;
    s.set_clock(now, 0);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (q, _) = question(&mut s);
    s.set_clock(now + REPLY_SECONDS_LOCAL + 1, 0);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    sums_up(&mut s);
    assert!(questions(&mut s).is_empty(), "stopped");
    let r = &replies(&mut s, Some(&c))[0];
    assert_eq!((r["end"].as_str(), r["limit"].as_str(), r["steps"].as_u64()), (Some("limit"), Some("time"), Some(3)), "{r}");
    assert_eq!(r["tools"][0], json!({"tool": "move_messages", "state": "done"}));
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().unwrap().contains(&format!("stopped after {} minutes", REPLY_SECONDS_LOCAL / 60)), "{v}");

    // Stopped by the person, it says so.
    let c = send(&mut s, None, "Look around");
    question(&mut s);
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    assert_eq!(replies(&mut s, Some(&c))[0]["end"], "stopped");
}

/// The time a reply may take is set on its model's profile; not set, a model on this computer
/// or its network has longer than a cloud provider's. Minutes past a day, or none, are refused.
#[test]
fn a_replys_time_is_its_models_own_and_longer_for_a_local_one() {
    let mut s = ready("assistant-reply-time");
    let id = s.prefs.ai.profiles[0].id.clone();
    let profile = |s: &Session| s.prefs.ai.profiles.iter().find(|p| p.id == id).cloned().unwrap();
    assert_eq!(profile(&s).reply_seconds(), REPLY_SECONDS_LOCAL);
    let cloud =
        AiProfile { endpoint: mailcraft_model::AiEndpoint { url: "https://api.example.com/v1".into(), ..profile(&s).endpoint }, ..profile(&s) };
    assert_eq!(cloud.reply_seconds(), REPLY_SECONDS_MOST);

    let saved = |minutes: Value| json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2", "replyMinutes": minutes});
    for bad in [json!(0), json!(24 * 60 + 1), json!("ten"), json!(-5)] {
        assert!(matches!(s.run("ai.saveProfile", &saved(bad.clone())), Err(CmdError::Params(_))), "{bad}");
    }
    s.run("ai.saveProfile", &saved(json!(5))).unwrap();
    assert_eq!(profile(&s).reply_seconds(), 5 * 60);
    assert_eq!(s.run("ai.settings", &json!({})).unwrap()["profiles"][0]["replyMinutes"], 5);

    // Past its five minutes by itself, the reply stops, saying so.
    let c = send(&mut s, None, "Look around");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (q, _) = question(&mut s);
    s.set_clock(s.clock.now + 5 * 60 + 1, 0);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    sums_up(&mut s);
    assert!(questions(&mut s).is_empty(), "stopped");
    assert_eq!(replies(&mut s, Some(&c))[0]["limit"], "time");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().unwrap().contains("stopped after 5 minutes"), "{v}");

    // Cleared, it's the local model's again.
    s.run("ai.saveProfile", &saved(Value::Null)).unwrap();
    assert_eq!((profile(&s).reply_minutes, profile(&s).reply_seconds()), (None, REPLY_SECONDS_LOCAL));
}

/// A priced model's answers are counted in the reply's record; past what its profile allows a
/// reply, the reply stops at once, saying so (summing up would cost more), and the next reply
/// starts its count again.
#[test]
fn a_reply_stops_at_what_its_model_may_cost_for_one() {
    let mut s = ready("assistant-spending");
    let id = s.prefs.ai.profiles[0].id.clone();
    let priced = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2",
        "prices": {"read": 1_000_000, "written": 0}, "spendReply": 1_000});
    s.run("ai.saveProfile", &priced).unwrap();
    let c = send(&mut s, None, "Look around");
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), 600);
    let (q, _) = question(&mut s);
    assert_eq!(replies(&mut s, Some(&c))[0]["cost"], 600, "a millionth a token read");
    calls_reading(&mut s, q, ("list_folders", json!({})), 400);
    assert!(questions(&mut s).is_empty(), "stopped");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().unwrap().contains("stopped after costing what its model may cost for one reply"), "{v}");
    let r = &replies(&mut s, Some(&c))[0];
    assert_eq!((r["end"].as_str(), r["limit"].as_str(), r["cost"].as_u64()), (Some("limit"), Some("money"), Some(1_000)), "{r}");

    // Told to go on, a new reply begins with a cost of its own.
    send(&mut s, Some(&c), "Go on");
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), 600);
    question(&mut s);
    assert_eq!((replies(&mut s, Some(&c))[0]["end"].as_str(), replies(&mut s, Some(&c))[0]["cost"].as_u64()), (Some("going"), Some(600)));
    assert_eq!(s.ai_cost(&id), 1_600, "the month's count goes on");
}
