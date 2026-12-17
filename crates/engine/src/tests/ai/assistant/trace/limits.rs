//! A reply's limits, as its model knows them: said in its system prompt, said with what the
//! tools give back once one nears, and at one, its model asked once more to sum up rather than
//! cut off mid-thought.

use super::*;

/// What the tools gave back last in `asked`.
fn last_result(asked: &mailcraft_model::AiChat) -> String {
    asked.turns.last().and_then(|t| t.results.last()).map(|r| r.content.clone()).unwrap_or_default()
}

/// The system prompt says the limits of a reply, the same each time; as the steps run out, what
/// the tools give back says how many are left, after what they gave, the turns before as they
/// were sent.
#[test]
fn the_model_is_told_its_limits_and_how_much_is_left_as_one_nears() {
    let mut s = ready("assistant-limits-told");
    send(&mut s, None, "Look around");
    let (mut q, first) = question(&mut s);
    let limits = format!("Each reply to what the person says takes at most {} steps", crate::STEPS_MOST);
    assert!(first.system.contains(&limits) && first.system.contains(&format!("{} minutes", REPLY_SECONDS_LOCAL / 60)), "{}", first.system);
    let mut before = first;
    for n in 1..=crate::STEPS_MOST {
        calls(&mut s, q, "", &[("list_folders", json!({"account": format!("a{n}")}))]);
        let (next, asked) = question(&mut s);
        let left = crate::STEPS_MOST - n;
        let said = last_result(&asked);
        if left > 4 {
            assert!(!said.contains("[MailCraft:"), "{n}: nothing said yet: {said}");
        } else {
            assert!(said.contains("this reply nears its limits") && said.contains("Finish what's in hand"), "{n}: {said}");
        }
        if left == 4 {
            assert!(said.contains("4 more steps that call tools"), "{said}");
        }
        if left == 0 {
            assert!(said.contains("no more steps that call tools"), "{said}");
        }
        // What was sent before is sent again as it was: only what's new carries the note.
        assert_eq!(asked.system, before.system);
        assert_eq!(asked.turns[..before.turns.len()], before.turns[..], "{n}");
        (q, before) = (next, asked);
    }
}

/// Its time and its tokens nearing are said too, with what's left of each.
#[test]
fn time_and_tokens_nearing_are_said() {
    let mut s = ready("assistant-limits-near");
    // A model that takes in what's counted, so the count nears the reply's tokens and not the
    // model's context (which a count that large would otherwise fill).
    let roomy = json!({"id": "p1", "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "m", "context": REPLY_TOKENS_MOST * 2, "maxTokens": 512});
    s.run("ai.saveProfile", &roomy).unwrap();
    send(&mut s, None, "Look around");
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), REPLY_TOKENS_MOST * 4 / 5);
    let (q, asked) = question(&mut s);
    let said = last_result(&asked);
    assert!(said.contains("about ") && said.contains(" tokens"), "{said}");
    assert!(!said.contains("minutes"), "{said}");
    s.set_clock(s.clock.now + REPLY_SECONDS_LOCAL * 4 / 5, 0);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (_, asked) = question(&mut s);
    let said = last_result(&asked);
    assert!(said.contains(&format!("about {} minutes", REPLY_SECONDS_LOCAL / 5 / 60)), "{said}");
}

/// At its steps, the calls past them aren't made and its model is asked once to sum up; calling
/// a tool again then, it stops, those calls not made either.
#[test]
fn at_a_limit_the_model_sums_up_once_and_calls_no_more_tools() {
    let mut s = ready("assistant-limits-wrap");
    let c = send(&mut s, None, "Look around");
    let mut tools = Vec::new();
    for n in 0..=crate::STEPS_MOST {
        let (q, asked) = question(&mut s);
        tools = asked.tools;
        calls(&mut s, q, "", &[("list_folders", json!({"account": format!("a{n}")}))]);
    }
    let (q, asked) = question(&mut s);
    let said = last_result(&asked);
    assert!(said.contains("not run: this reply stopped after 24 steps") && said.contains("No more tools run in this reply"), "{said}");
    assert!(asked.tools == tools, "the same tools: what was read before is read again as it was");
    assert!(chat(&mut s, &c)["chat"]["error"].is_null(), "still going: {}", chat(&mut s, &c));
    calls(&mut s, q, "Let me look once more.", &[("find_messages", json!({"query": "storyboard"}))]);
    assert!(questions(&mut s).is_empty(), "stopped");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().unwrap().contains("stopped after 24 steps"), "{v}");
    let runs = v["chat"]["runs"].as_array().unwrap();
    assert_eq!(runs.last().unwrap()["state"], "failed", "not made: {v}");
    let r = &replies(&mut s, Some(&c))[0];
    assert_eq!((r["end"].as_str(), r["limit"].as_str()), (Some("limit"), Some("steps")), "{r}");
}

/// Near what its model may cost for a reply, the model is told; past it, the reply stops at
/// once, nothing more asked.
#[test]
fn near_its_cost_the_model_is_told_and_past_it_nothing_more_is_asked() {
    let mut s = ready("assistant-limits-cost");
    let id = s.prefs.ai.profiles[0].id.clone();
    let priced = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2",
        "prices": {"read": 1_000_000, "written": 0}, "spendReply": 1_000});
    s.run("ai.saveProfile", &priced).unwrap();
    let c = send(&mut s, None, "Look around");
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("at most what its model may cost for one"), "{}", asked.system);
    calls_reading(&mut s, q, ("list_folders", json!({})), 800);
    let (q, asked) = question(&mut s);
    assert!(last_result(&asked).contains("little of what its model may cost for one reply"), "{}", last_result(&asked));
    calls_reading(&mut s, q, ("list_folders", json!({"account": "sample"})), 400);
    assert!(questions(&mut s).is_empty(), "stopped at once");
    assert_eq!(replies(&mut s, Some(&c))[0]["limit"], "money");
}

/// Past its tokens and past what its model may cost at once, nothing more is asked: summing up
/// would spend past the cost the person set.
#[test]
fn past_its_tokens_and_its_cost_at_once_it_doesnt_sum_up() {
    let mut s = ready("assistant-limits-both");
    let id = s.prefs.ai.profiles[0].id.clone();
    let priced = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2",
        "prices": {"read": 1_000_000, "written": 0}, "spendReply": 1_000});
    s.run("ai.saveProfile", &priced).unwrap();
    let c = send(&mut s, None, "Look around");
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({})), REPLY_TOKENS_MOST + 1);
    assert!(questions(&mut s).is_empty(), "stopped at once, not asked to sum up");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().is_some_and(|e| e.contains("stopped after")), "{v}");
    assert_eq!(replies(&mut s, Some(&c))[0]["end"], "limit");
}

/// Past its steps and past what its model may cost at once, nothing more is asked either.
#[test]
fn past_its_steps_and_its_cost_at_once_it_doesnt_sum_up() {
    let mut s = ready("assistant-limits-steps-cost");
    let id = s.prefs.ai.profiles[0].id.clone();
    let priced = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2",
        "prices": {"read": 1_000_000, "written": 0}, "spendReply": 1_000});
    s.run("ai.saveProfile", &priced).unwrap();
    let c = send(&mut s, None, "Look around");
    for n in 0..crate::STEPS_MOST {
        let (q, _) = question(&mut s);
        calls_reading(&mut s, q, ("list_folders", json!({"account": format!("a{n}")})), 1);
    }
    let (q, _) = question(&mut s);
    calls_reading(&mut s, q, ("list_folders", json!({"account": "last"})), 1_000);
    assert!(questions(&mut s).is_empty(), "stopped at once, not asked to sum up");
    assert_eq!(replies(&mut s, Some(&c))[0]["end"], "limit");
}

/// As a limit nears, what's left is said even when what the tools gave is cut to fit a small
/// model's context: what they gave is cut before the note, never the note.
#[test]
fn the_note_of_whats_left_outlasts_a_result_cut_to_fit() {
    use super::super::ledger::{chat_question, context_with_room};
    let mut s = ready("assistant-limits-cut");
    context_with_room(&mut s, 2500);
    send(&mut s, None, "Read everything");
    // Most of its time taken: what it reads next is more than the room.
    let (q, _) = chat_question(&mut s);
    s.set_clock(s.clock.now + REPLY_SECONDS_LOCAL * 4 / 5, 0);
    calls(&mut s, q, "", &[("find_messages", json!({"limit": 50})), ("find_messages", json!({"limit": 49}))]);
    let (_, asked) = chat_question(&mut s);
    let said = last_result(&asked);
    assert!(said.contains("[… cut here"), "cut to fit: {said}");
    assert!(said.ends_with("Finish what's in hand and answer, saying what's left to do.]"), "the note kept: {said}");
    assert!(said.contains(" minutes"), "{said}");
}
