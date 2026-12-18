//! Helpers end to end, against a model the tests answer for: a chat hands three parts of its work
//! to helpers at once, one narrowed to an account whose mail goes only to local models, which
//! takes it to the local model its cloud one falls back to; a helper proposes a move that the
//! person approves in the chat; what the helpers spend sums into the chat's reply, and the
//! chat's cost for a reply stops the last. Then MailCraft closing in the middle: the helpers are
//! lost, what they proposed is kept.

use super::*;
use crate::session::ai::budget::AiPrices;

const STORYBOARD: &str = "Storyboard review on Thursday";

/// Profile `id`, changed by `change`.
fn changed(s: &mut Session, id: &str, change: impl FnOnce(&mut AiProfile)) {
    let mut p = s.prefs.ai.profile(id).unwrap().clone();
    change(&mut p);
    s.prefs.ai.profiles.retain(|x| x.id != id);
    s.prefs.ai.profiles.push(p);
}

/// The questions queued, each with its id, the model it goes to and what it asks.
fn asks(s: &mut Session) -> Vec<(u64, String, AiChat)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Ask { id, endpoint, chat, .. } } => Some((id, endpoint.model, chat)),
            _ => None,
        })
        .collect()
}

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

/// Ready as [`ready`], the model for quick decisions in the cloud at a millionth a token read,
/// falling back to the local one; the chat's own (local) may cost `most` a reply, when given.
fn scenario(name: &str, most: Option<u64>) -> (Session, Models, String) {
    let (mut s, m, work) = ready(name);
    let local = m.local.clone();
    changed(&mut s, &m.cloud, |p| {
        p.prices = Some(AiPrices { read: 1_000_000, written: 0, cache_read: None, cache_written: None });
        p.fallback = Some(local);
    });
    changed(&mut s, &m.local, |p| p.spend_reply = most);
    (s, m, work)
}

/// The chat hands out three parts at once: the storyboard in the sample's own mail (which goes
/// only to local models), and two looks at the work mail. Its id, and the first two helpers'
/// questions: the storyboard's, then the first look at work's.
fn three_parts(s: &mut Session, work: &str) -> (String, (u64, String, AiChat), (u64, String, AiChat)) {
    let c = send(s, "Archive the storyboard review and see what's new at work");
    let (q, _) = question(s);
    let parts = [
        (DELEGATE, json!({"task": "Find the storyboard review in my own mail and archive it", "title": "Storyboard", "accounts": ["sample"]})),
        (DELEGATE, json!({"task": "What's new in the work mail?", "title": "Work", "accounts": [work]})),
        (DELEGATE, json!({"task": "Anything else at work?", "title": "More work"})),
    ];
    calls(s, q, "", &parts);
    let mut asked = asks(s);
    assert_eq!(asked.len(), 2, "two at work at once");
    let second = asked.remove(1);
    (c, asked.remove(0), second)
}

/// The storyboard's helper, asked `q`, finds the review and proposes archiving it.
fn storyboard_proposed(s: &mut Session, q: u64) {
    let story = message(s, STORYBOARD);
    let name = crate::assistant_message_link(&story).replace(crate::ASSISTANT_LINK, "");
    reading(s, q, "", &[("find_messages", json!({"query": "storyboard"}))], 100);
    let (q, _) = question(s);
    reading(s, q, "", &[("move_messages", json!({"ids": [name], "folder": "archive"}))], 100);
    let (q, asked) = question(s);
    assert!(asked.turns.last().unwrap().results[0].content.contains("Proposed to the person through the assistant"));
    reading(s, q, "The review is found; archiving it is proposed.", &[], 100);
}

/// Whether the inbox lists the storyboard review.
fn in_inbox(s: &mut Session) -> bool {
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.list.iter().any(|m| m.subject == STORYBOARD)
}

#[test]
fn three_helpers_work_for_a_chat_within_its_reply() {
    let (mut s, _, work) = scenario("helpers-scenario", Some(5_000));
    let (c, (a, a_model, a_asked), (b, b_model, b_asked)) = three_parts(&mut s, &work);
    // The local-only account's helper asks the local model its cloud one falls back to; the
    // work mail's, the cloud one. Each reads only its own.
    assert_eq!(a_model, "llama3.2", "the storyboard's helper falls back to the local model");
    assert!(a_asked.system.contains("- sample:") && !a_asked.system.contains(&format!("- {work}:")), "{}", a_asked.system);
    assert_eq!(b_model, "claude-opus-5-5");
    assert!(b_asked.system.contains(&format!("- {work}:")) && !b_asked.system.contains("- sample:"), "{}", b_asked.system);
    // The storyboard's helper proposes the move and answers: the third starts in its place.
    storyboard_proposed(&mut s, a);
    let (more, model, asked) = asks(&mut s).remove(0);
    assert_eq!(model, "claude-opus-5-5");
    assert!(asked.turns.last().unwrap().text.ends_with("Anything else at work?"));
    // The first look at work costs 4,000, counted in the chat's reply.
    reading(&mut s, b, "", &[("find_messages", json!({"query": "new", "account": work}))], 3_000);
    let (b, _) = question(&mut s);
    reading(&mut s, b, "Nothing new at work.", &[], 1_000);
    assert!(questions(&mut s).is_empty(), "the chat waits for its last helper");
    let going = &s.ai_traces(Some(&c))[0];
    assert_eq!((going.end, going.cost), (TraceEnd::Going, Some(4_000)), "the helpers' cost in the chat's reply");
    assert_eq!(going.helpers.len(), 3, "each helper's reply listed in it");
    // The last look takes it past the chat's 5,000: that helper stops at once, and so does the
    // chat, nothing more asked of any model.
    reading(&mut s, more, "", &[("find_messages", json!({"query": "else", "account": work}))], 1_500);
    assert!(questions(&mut s).is_empty(), "nothing more asked");
    let last = s.ai.assistant.heads().find(|h| h.title == "More work").map(|h| h.id.clone()).unwrap();
    let e = chat_of(&mut s, &last).error.unwrap_or_default();
    assert!(e.contains("costing what the assistant's reply it works for may cost"), "{e}");
    let parent = chat_of(&mut s, &c);
    let states: Vec<RunState> = parent.runs.iter().filter(|r| r.tool == DELEGATE).map(|r| r.state).collect();
    assert_eq!(states, [RunState::Ran, RunState::Ran, RunState::Failed]);
    let r = &s.ai_traces(Some(&c))[0];
    assert_eq!((r.end, r.limit, r.cost), (TraceEnd::Limit, Some(ReplyLimit::Money), Some(5_500)));
    // Spending: every helper question recorded as a helper's, under the person's chat.
    let helped = s.ai.log.iter().filter(|(_, e)| e.purpose == "assistant helper").count();
    assert_eq!(helped, 6, "three of the storyboard's, two of the first look at work, one of the last");
    // The move its helper proposed is the person's to approve in the chat, and is made.
    assert!(parent.waits_on_person() && in_inbox(&mut s));
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(!in_inbox(&mut s), "archived");
}

/// MailCraft closed while helpers work: read again, the helpers that hadn't answered are lost
/// (their calls say so, none begun again), and what one proposed is still the person's to approve.
#[test]
fn a_restart_loses_the_helpers_and_keeps_what_they_proposed() {
    let (mut s, _, work) = scenario("helpers-scenario-restart", None);
    let (c, (a, ..), _) = three_parts(&mut s, &work);
    storyboard_proposed(&mut s, a);
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(crate::tests::NOW, 0));
    let parent = chat_of(&mut again, &c);
    let delegated: Vec<(RunState, &str)> = parent.runs.iter().filter(|r| r.tool == DELEGATE).map(|r| (r.state, r.result.as_str())).collect();
    assert_eq!(delegated[0].0, RunState::Ran, "the storyboard's helper had answered");
    for (state, result) in &delegated[1..] {
        assert_eq!((*state, *result), (RunState::Failed, "MailCraft closed before the helper finished"));
    }
    let lifted = parent.runs.iter().find(|r| r.part_of.as_deref() == Some("call_0") && r.state == RunState::Proposed);
    assert!(lifted.is_some(), "its proposal kept");
    again.tick();
    assert!(questions(&mut again).is_empty(), "no helper begun again");
    // The settings, as the window reads them again at its start.
    again.prefs = s.prefs.clone();
    again.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    assert!(!in_inbox(&mut again), "approved after the restart, and made");
}
