//! A long chat compacted at the share of its model's context its profile sets, and kept so
//! until it fills that share again: the start its model is sent stays the same (fork issue 145).

use super::*;

/// About how many tokens a request's turns are, as MailCraft estimates them.
fn size(asked: &AiChat) -> usize {
    asked.turns.iter().map(|t| t.size() / 3 + 1).sum()
}

/// `tokens` tokens of words said in chat `c` (none: a new one) and answered: the chat, and the
/// request they went in.
fn said(s: &mut Session, c: Option<&str>, tokens: usize, n: usize) -> (String, AiChat) {
    let c = send(s, c, &format!("{}{n}", "word ".repeat(tokens * 3 / 5)));
    let (q, asked) = chat_question(s);
    answer(s, q, "Noted.");
    (c, asked)
}

/// Turns of about 1000 tokens said in chat `c` (none: a new one) until a request leaves its
/// start out: the chat, the requests before and that one, and how many were said.
fn until_compacted(s: &mut Session, c: Option<&str>) -> (String, AiChat, AiChat, usize) {
    let mut chat = c.map(str::to_string);
    let mut before = AiChat::default();
    for n in 1..30 {
        let (c, asked) = said(s, chat.as_deref(), 1000, n);
        if asked.system.contains("left out for room") {
            return (c, before, asked, n);
        }
        chat = Some(c);
        before = asked;
    }
    panic!("never compacted");
}

/// A chat is compacted once it fills 80% of the room its model's context leaves, well before
/// it's full, and down to about half of it.
#[test]
fn a_chat_is_compacted_at_the_share_its_profile_sets() {
    let mut s = ready("compaction-share");
    context_with_room(&mut s, 10_000);
    let (_, before, asked, n) = until_compacted(&mut s, None);
    assert!(size(&before) <= 8_000, "sent whole until it filled the share: {}", size(&before));
    assert!(n < 10, "compacted before the room was full: after {n} turns of 1000 tokens");
    assert!(size(&asked) <= 5_000, "brought down to 30 points below: {}", size(&asked));
    assert!(size(&asked) >= 3_000, "and not much further: {}", size(&asked));
}

/// After a compaction, what it left out stays out, so the next requests begin exactly as it did
/// until the chat fills the share again (a server that reuses what it read reads only what's
/// new).
#[test]
fn the_start_sent_stays_the_same_after_a_compaction() {
    let mut s = ready("compaction-stable");
    context_with_room(&mut s, 10_000);
    let (c, _, compacted, _) = until_compacted(&mut s, None);
    assert!(chat(&mut s, &c)["chat"]["compacted"]["p1"]["dropped"].as_u64().is_some_and(|d| d > 0), "kept with the chat");
    // Two more long turns: past what the room takes in all, had nothing stayed out.
    for n in 0..2 {
        let (_, asked) = said(&mut s, Some(&c), 1000, 100 + n);
        assert_eq!(asked.system, compacted.system, "the same ledger");
        assert!(asked.turns.len() > compacted.turns.len());
        assert!(asked.turns.starts_with(&compacted.turns), "the same turns first");
    }
}

/// A chat that fits again below what a compaction would bring it to (asked of a model that
/// takes in more) is sent whole, and what was left out is forgotten.
#[test]
fn a_compacted_chat_that_fits_again_is_sent_whole() {
    let mut s = ready("compaction-whole");
    context_with_room(&mut s, 10_000);
    let (c, _, _, n) = until_compacted(&mut s, None);
    context(&mut s, 1_000_000);
    let (_, asked) = said(&mut s, Some(&c), 10, 1);
    assert!(!asked.system.contains("left out for room"));
    assert_eq!(asked.turns.len(), 2 * n + 1, "every turn");
    assert!(chat(&mut s, &c)["chat"].get("compacted").is_none());
}

/// The share is the profile's to set: from 50% to 95%, null for the usual 80%, kept when not
/// given; a lower share compacts sooner.
#[test]
fn the_share_a_chat_is_compacted_at_is_set_per_profile() {
    let mut s = ready("compaction-setting");
    let all = context_with_room(&mut s, 10_000);
    let profile = |at: Value| json!({"id": "p1", "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "m", "context": all, "maxTokens": 512, "compactAt": at});
    for junk in [json!(49), json!(96), json!(300), json!(-1), json!("80"), json!(60.5)] {
        assert!(s.run("ai.saveProfile", &profile(junk.clone())).is_err(), "{junk}");
    }
    s.run("ai.saveProfile", &profile(json!(60))).unwrap();
    assert_eq!(s.prefs.ai.profile("p1").unwrap().compact_at, Some(60));
    context(&mut s, all);
    assert_eq!(s.prefs.ai.profile("p1").unwrap().compacts_at(), 60, "kept when not given");
    let (_, before, asked, n) = until_compacted(&mut s, None);
    assert!(size(&before) <= 6_000 && n < 8, "compacted at 60%: after {n} turns");
    assert!(size(&asked) <= 3_000, "down to 30%: {}", size(&asked));
    s.run("ai.saveProfile", &profile(Value::Null)).unwrap();
    assert_eq!(s.prefs.ai.profile("p1").unwrap().compact_at, None);
    assert_eq!(s.prefs.ai.profile("p1").unwrap().compacts_at(), 80);
}

/// A fallback asked at every step (its first model can't be reached) keeps a compaction of its
/// own: the start it's sent stays the same too, whatever the first model kept.
#[test]
fn a_fallback_keeps_a_compaction_of_its_own() {
    let mut s = ready("compaction-fallback");
    let all = with_room(&mut s, 10_000);
    let profile = |s: &mut Session, name: &str, context: u64, fallback: &str| {
        let v = json!({"name": name, "api": "openAi", "url": "http://localhost:11434/v1", "model": name, "context": context, "maxTokens": 512, "fallback": fallback});
        s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string()
    };
    let small = profile(&mut s, "small", all, "");
    let big = profile(&mut s, "big", 1_000_000, &small);
    s.run("ai.use", &json!({"task": "chat", "profile": big})).unwrap();
    // The big model refuses every step; the small one answers.
    let step = |s: &mut Session, c: Option<&str>, n: usize| {
        let c = send(s, c, &format!("{}{n}", "word ".repeat(600)));
        let (q, _) = question(s);
        fail(s, q, "network: connection refused");
        let (q, asked) = question(s);
        answer(s, q, "Noted.");
        (c, asked)
    };
    let (mut c, mut compacted) = step(&mut s, None, 0);
    for n in 1..30 {
        if compacted.system.contains("left out for room") {
            break;
        }
        (c, compacted) = step(&mut s, Some(&c), n);
    }
    assert!(compacted.system.contains("left out for room"), "the small one compacted");
    assert!(chat(&mut s, &c)["chat"]["compacted"][small.as_str()]["dropped"].as_u64().is_some_and(|d| d > 0), "kept for it");
    for n in 0..2 {
        let (_, asked) = step(&mut s, Some(&c), 100 + n);
        assert_eq!(asked.system, compacted.system, "the same ledger");
        assert!(asked.turns.starts_with(&compacted.turns), "the same turns first");
    }
}

/// A version of a chat made by an edit is compacted afresh: what was left out of the longer one
/// before it isn't kept for it, and one that fits below the share is sent whole.
#[test]
fn an_edit_compacts_afresh() {
    let mut s = ready("compaction-edit");
    context_with_room(&mut s, 10_000);
    let (c, _, _, n) = until_compacted(&mut s, None);
    assert!(chat(&mut s, &c)["chat"].get("compacted").is_some());
    // Two of the long turns fewer: more than a compaction brings it to, less than its share.
    s.run("assistant.edit", &json!({"chat": c, "turn": 2 * (n - 2), "text": "Shorter"})).unwrap();
    let (_, asked) = chat_question(&mut s);
    assert!(!asked.system.contains("left out for room"), "sent whole");
    assert_eq!(asked.turns.len(), 2 * (n - 2) + 1);
    assert!(chat(&mut s, &c)["chat"].get("compacted").is_none());
}

/// A count below the estimate (a server that reused what it read before counts only what's new)
/// leaves a higher count, from when it read all, as the correction of the estimate.
#[test]
fn a_reused_count_leaves_the_correction_as_it_was() {
    let mut s = ready("compaction-counted");
    context(&mut s, 1_000_000);
    let c = send(&mut s, None, "Hello");
    let (q, _) = question(&mut s);
    answer_counted(&mut s, q, "Hi.", 1_000_000);
    send(&mut s, Some(&c), "Next");
    let (q, _) = question(&mut s);
    answer_counted(&mut s, q, "Sure.", 5);
    assert_eq!(chat(&mut s, &c)["chat"]["counted"]["read"], 1_000_000);
}

/// A model's thinking is bound to the start of the chat it was sent when it thought: Claude's
/// newer models refuse it, with a 400 at every step, once that start was compacted otherwise.
/// The request that compacts, and those after it, go without the thinking from before; what the
/// model thinks after the compaction goes back with its turn.
#[test]
fn thinking_from_before_a_compaction_isnt_sent_after_it() {
    let mut s = ready("compaction-thoughts");
    context_with_room(&mut s, 10_000);
    let thought = |n: usize| mailcraft_model::AiThought { at: 0, thinking: "Noted.".into(), signature: format!("sig-{n}"), ..Default::default() };
    let step = |s: &mut Session, c: Option<&str>, n: usize| {
        let c = send(s, c, &format!("{}{n}", "word ".repeat(600)));
        let (mut q, mut asked) = question(s);
        // The compaction's summary is asked first (`context/summary.rs`), with no thinking.
        if asked.system.starts_with("You sum up the start of a chat") {
            let summary = AiAnswer { text: "They sent words.".into(), ..AiAnswer::default() };
            s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(summary), error: None } });
            (q, asked) = question(s);
        }
        let a = AiAnswer { text: "Noted.".into(), thoughts: vec![thought(n)], ..AiAnswer::default() };
        s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(a), error: None } });
        (c, asked)
    };
    let thoughts = |asked: &AiChat| asked.turns.iter().map(|t| t.thoughts.len()).sum::<usize>();
    let (mut c, mut asked) = step(&mut s, None, 0);
    let mut n = 1;
    while !asked.system.contains("left out for room") && n < 30 {
        let before = thoughts(&asked);
        (c, asked) = step(&mut s, Some(&c), n);
        if !asked.system.contains("left out for room") {
            assert_eq!(thoughts(&asked), before + 1, "sent back while the start stays the same");
        }
        n += 1;
    }
    assert!(asked.system.contains("left out for room"), "compacted");
    assert_eq!(thoughts(&asked), 0, "the compacting request sends none from before");
    let (_, after) = step(&mut s, Some(&c), 100);
    assert_eq!(after.system, asked.system, "the same start");
    let kept: Vec<&str> = after.turns.iter().flat_map(|t| &t.thoughts).map(|t| t.signature.as_str()).collect();
    let last = format!("sig-{}", n - 1);
    assert_eq!(kept, [last.as_str()], "only what it thought since");
}
