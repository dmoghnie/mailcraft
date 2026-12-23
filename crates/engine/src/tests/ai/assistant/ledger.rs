//! A long chat fitted into its model's context: what's left out of it is still named, what the
//! person asked and what was decided kept in a ledger; the estimate of its size corrected by
//! what the model's server counted.

use super::*;

mod compaction;
mod summary;

/// What a question summing up a chat's start is told first.
pub(super) const SUMMING_UP: &str = "You sum up the start of a chat";

/// The one question queued that's a chat's own: one summing up a chat's start, before it, fails
/// (its ledger is told).
pub(super) fn chat_question(s: &mut Session) -> (u64, AiChat) {
    loop {
        let (q, asked) = question(s);
        if !asked.system.starts_with(SUMMING_UP) {
            return (q, asked);
        }
        fail(s, q, "network: connection refused");
    }
}

/// The model's answer to question `q`, its server having counted `read` tokens of it.
fn answer_counted(s: &mut Session, q: u64, text: &str, read: u64) {
    let a = AiAnswer { text: text.into(), input_tokens: Some(read), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(a), error: None } });
}

/// The profile the chats ask, taking in `context` tokens.
fn context(s: &mut Session, context: u64) {
    let v =
        json!({"id": "p1", "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "m", "context": context, "maxTokens": 512});
    s.run("ai.saveProfile", &v).unwrap();
}

/// What every question carries, in tokens: the system and the tools, as a first question's
/// estimate measures them (a chat of its own, asked of the profile [`context`] sets, taking in
/// all of it, and answered).
pub(super) fn carried(s: &mut Session) -> u64 {
    context(s, 1_000_000);
    let c = send(s, None, "Hi");
    let (q, _) = question(s);
    answer_counted(s, q, "Hi.", 1);
    chat(s, &c)["chat"]["counted"]["estimated"].as_u64().unwrap()
}

/// What takes in `room` tokens of a chat's turns besides what every question carries
/// ([`carried`]), its answer (512) and the room always kept (1024): so a test of fitting
/// doesn't depend on how long the tools' descriptions are.
pub(super) fn with_room(s: &mut Session, room: u64) -> u64 {
    carried(s) + 512 + 1024 + room
}

/// The profile [`context`] sets, taking in `room` tokens of a chat's turns ([`with_room`]): what
/// it takes in all told.
pub(super) fn context_with_room(s: &mut Session, room: u64) -> u64 {
    let all = with_room(s, room);
    context(s, all);
    all
}

/// The start of a chat left out for room, the model is told what it held: what the person
/// asked, what was found, by name, and how a change it proposed was decided.
#[test]
fn what_a_chats_left_out_start_held_is_kept_in_a_ledger() {
    let mut s = ready("ledger-start");
    // Room for one of the long messages below and the ledger, not for three.
    context_with_room(&mut s, 4000);
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "Find Zoe's storyboard mail");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "Storyboard"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("delete_messages", json!({"ids": [story]}))]);
    // A delete is decided on its own, by its call.
    let call = s.review_waiting().into_iter().find(|i| i.chat == c).map(|i| i.call).expect("the delete waits");
    s.run("assistant.decide", &json!({"chat": c, "call": call, "approve": false})).unwrap();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Kept it.");
    for n in 0..3 {
        send(&mut s, Some(&c), &format!("{}{n}", "word ".repeat(1500)));
        let (q, _) = chat_question(&mut s);
        answer(&mut s, q, "Noted.");
    }
    send(&mut s, Some(&c), "And now?");
    let (_, asked) = chat_question(&mut s);
    let turns = s.ai.assistant.chat(&c).unwrap().turns.len();
    assert_eq!(s.ai_traces(Some(&c))[0].context.as_ref().unwrap().turns_omitted, turns - asked.turns.len());
    let system = &asked.system;
    assert!(system.contains("The start of this chat was left out for room"), "{system}");
    assert!(system.contains("- The person asked: \"Find Zoe's storyboard mail\""), "{system}");
    let found = system.lines().find(|l| l.starts_with("- Find “Storyboard”: found ")).unwrap_or_default();
    assert!(found.contains(&name_of(&story)), "{system}");
    assert!(system.contains(&format!("Delete “{STORYBOARD}”: declined")), "{system}");
    assert!(!asked.turns.iter().any(|t| t.text.contains("storyboard mail")), "the start itself is left out");
}

/// A read left out for room early in a chat still names what it found, so the model can link it
/// without reading it again.
#[test]
fn a_read_left_out_for_room_still_names_what_it_found() {
    let mut s = ready("ledger-left-out");
    // The room a context of 8192 tokens left before add_rule was offered: how much fits
    // mustn't hang on how long the tools are.
    context_with_room(&mut s, 1645);
    send(&mut s, None, "Read everything");
    // Each a search of its own (the same one twice in a reply isn't run again), all listing much.
    for n in 0..6 {
        let (q, _) = chat_question(&mut s);
        calls(&mut s, q, "", &[("find_messages", json!({"limit": 50 - n}))]);
    }
    let (_, asked) = chat_question(&mut s);
    let named = name_of(&id_of(&s, STORYBOARD));
    let left: Vec<&str> =
        asked.turns.iter().flat_map(|t| &t.results).map(|r| r.content.as_str()).filter(|c| c.starts_with("[Left out for room")).collect();
    assert!(!left.is_empty() || asked.system.contains("left out for room"), "something gave way");
    assert!(left.iter().all(|c| c.contains(&named)), "{left:?}");
}

/// What the model's server counted of a question is kept with the chat, and a count above the
/// estimate makes the next fitting tighter: what fitted before no longer does.
#[test]
fn the_servers_count_corrects_a_low_estimate() {
    let mut s = ready("ledger-counted");
    context(&mut s, 1_000_000);
    let c = send(&mut s, None, "Hello");
    let (q, _) = question(&mut s);
    answer_counted(&mut s, q, "Hi.", 1);
    let v = chat(&mut s, &c);
    let estimated = v["chat"]["counted"]["estimated"].as_u64().unwrap();
    assert_eq!(v["chat"]["counted"]["read"], 1);
    // Room for the chat twice over, as estimated: a count lower than the estimate changes nothing.
    context(&mut s, 2 * estimated + 512 + 1024);
    send(&mut s, Some(&c), "Next");
    let (q, asked) = question(&mut s);
    assert_eq!(asked.turns.len(), 3);
    answer_counted(&mut s, q, "Sure.", u64::MAX);
    assert_eq!(chat(&mut s, &c)["chat"]["counted"]["read"], u64::MAX);
    // Counted as three times the estimate, it doesn't fit.
    let e = s.run("assistant.send", &json!({"chat": c, "text": "Again"})).unwrap_err();
    assert!(e.to_string().contains("more than Local takes in"), "{e}");
}

#[test]
fn first_request_exhaustion_is_visible_before_any_model_call() {
    let mut s = ready("first-request-too-large");
    context_with_room(&mut s, 1500);
    let result = s.run("assistant.send", &json!({"text": "word ".repeat(3000)}));
    assert!(result.is_err());
    assert!(questions(&mut s).is_empty());
    let trace = s.run("assistant.trace", &json!({})).unwrap();
    assert_eq!(trace["replies"][0]["end"], "contextFull");
    assert_eq!(trace["replies"][0]["asks"], 0);
}

#[test]
fn provider_context_rejection_is_recorded_per_attempt_and_chat() {
    let mut s = ready("provider-context");
    let profile = |s: &mut Session, name: &str, fallback: &str| {
        let params = json!({"name":name, "model":name, "api":"openAi", "url":"http://localhost:11434/v1", "fallback":fallback, "context":32768, "maxTokens":512});
        s.run("ai.saveProfile", &params).unwrap()["id"].as_str().unwrap().to_owned()
    };
    let second = profile(&mut s, "second", "");
    let first = profile(&mut s, "first", &second);
    let a = s.run("assistant.send", &json!({"profile":first,"text":"private fixture A"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (qa, _) = question(&mut s);
    let b = s.run("assistant.send", &json!({"profile":second,"text":"private fixture B"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (qb, _) = question(&mut s);
    s.apply(Event::Ai { done: AiDone::ContextRejected { id: qa } });
    let (retry, _) = question(&mut s);
    s.apply(Event::Ai { done: AiDone::ContextRejected { id: qb } });
    let reply = AiAnswer { text: "private output".into(), cut: true, ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: retry, answer: Some(reply), error: None } });
    let ta = &s.ai_traces(Some(&a))[0];
    assert_eq!(ta.asks, 2);
    assert_eq!(ta.previous_requests.len(), 1);
    assert_eq!(ta.previous_requests[0].model, "first");
    assert!(ta.previous_requests[0].provider_context_full);
    let last = ta.context.as_ref().unwrap();
    assert_eq!(last.model, "second");
    assert_eq!(last.reported_input, None);
    assert!(last.output_cut);
    assert_eq!(last.remaining, Some(32768 - 512 - last.estimated_input));
    assert_eq!(s.ai_traces(Some(&b))[0].end, crate::TraceEnd::ProviderContextFull);
    assert!(!serde_json::to_string(ta).unwrap().contains("private"));
}
