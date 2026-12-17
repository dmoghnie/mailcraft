//! The start of a chat left out for room, summed up by a model: the decision model (the chat's
//! own when none is chosen), only one its accounts' mail may go to; the summary told in the
//! ledger's place and kept, so what the model is sent begins the same; the ledger told when no
//! model may sum it up, or the summing up fails.

use super::*;

/// What the model concluded early in the chat: lost with the ledger, kept by a summary.
const CONCLUDED: &str = "The three invoices come to 1,240 in all.";
/// What the model that sums up answers.
const SUMMED: &str = "The person asked about Zoe's storyboard mail and this week's invoices; the invoices come to 1,240.";

/// A chat with room for a few long turns, its start a question about a message (the sample
/// account's mail in it) and the model's conclusion, then
/// long turns said until its start is left out: the chat, and the first question that isn't
/// its own (none: none came, and its start is left out all the same).
fn until_left_out(s: &mut Session) -> (String, Option<(u64, AiChat)>) {
    context_with_room(s, 4000);
    // Pointing at a message: the account's mail is in the chat.
    let story = id_of(s, STORYBOARD);
    let said = json!({"text": "Find Zoe's storyboard mail and sum up this week's invoices", "context": [{"kind": "message", "id": story}]});
    let c = s.run("assistant.send", &said).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(s);
    answer(s, q, CONCLUDED);
    for n in 0..10 {
        send(s, Some(&c), &format!("{}{n}", "word ".repeat(1500)));
        let (q, asked) = question(s);
        if asked.system.starts_with(SUMMING_UP) {
            return (c, Some((q, asked)));
        }
        if asked.system.contains("left out for room") {
            return (c, None);
        }
        answer(s, q, "Noted.");
    }
    panic!("never left out");
}

/// Left out for room, a chat's start is summed up by its own model (no decision model chosen)
/// before its question goes: from what each turn said, the model's conclusions too, and the
/// ledger. The summary is told in the ledger's place, kept with the chat, and told the same in
/// the requests after it; the record says what for, never what.
#[test]
fn a_chats_start_left_out_is_summed_up_and_the_summary_kept() {
    let mut s = ready("summary-used");
    let (c, summing) = until_left_out(&mut s);
    let (q, summing) = summing.expect("summed up");
    let material = &summing.turns[0].text;
    assert!(material.contains("Find Zoe's storyboard mail") && material.contains(CONCLUDED), "{material}");
    assert!(material.contains("What MailCraft's record says"), "with the ledger: {material}");
    assert!(summing.tools.is_empty(), "no tools");
    assert!(s.run("assistant.retry", &json!({"chat": c})).is_err(), "busy while it sums up");
    let log = s.run("ai.log", &json!({})).unwrap();
    let newest = log["entries"].as_array().and_then(|e| e.last()).cloned().unwrap_or_default();
    assert_eq!(newest["purpose"], "assistant summary", "{newest}");
    assert!(!log.to_string().contains("storyboard"), "the record holds no chat: {log}");
    answer(&mut s, q, SUMMED);
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("A summary of it") && asked.system.contains(SUMMED), "{}", asked.system);
    assert!(!asked.system.contains("What it held"), "in the ledger's place: {}", asked.system);
    answer(&mut s, q, "Noted.");
    // The next request begins as that one did.
    send(&mut s, Some(&c), "And now?");
    let (q, again) = question(&mut s);
    assert_eq!(again.system, asked.system);
    assert!(again.turns.starts_with(&asked.turns), "the same turns first");
    answer(&mut s, q, "Done.");
    // Kept with the chat.
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut reopened = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    assert_eq!(chat(&mut reopened, &c)["chat"]["summary"]["text"], SUMMED);
}

/// The decision model sums up, when one is chosen and may have the chat's mail; when it may
/// not (a cloud model, and the account's mail goes only to local ones), nothing goes to it:
/// the ledger is told.
#[test]
fn the_decision_model_sums_up_where_the_chats_mail_may_go_to_it() {
    let mut s = ready("summary-decision");
    let quick = local(&mut s, "Quick");
    s.run("ai.use", &json!({"task": "decision", "profile": quick})).unwrap();
    s.take_jobs();
    let (_, summing) = until_left_out(&mut s);
    let (q, _) = summing.expect("summed up");
    let log = s.run("ai.log", &json!({})).unwrap();
    let newest = log["entries"].as_array().and_then(|e| e.last()).cloned().unwrap_or_default();
    assert_eq!((newest["profile"].as_str(), newest["purpose"].as_str()), (Some("Quick"), Some("assistant summary")), "{newest}");
    fail(&mut s, q, "network: connection refused");
    question(&mut s);

    let mut s = ready("summary-private");
    let claude = cloud(&mut s, "Claude");
    s.run("ai.use", &json!({"task": "decision", "profile": claude})).unwrap();
    s.take_jobs();
    let (c, summing) = until_left_out(&mut s);
    assert!(summing.is_none(), "the cloud model isn't asked");
    let log = s.run("ai.log", &json!({})).unwrap().to_string();
    assert!(!log.contains("Claude"), "nothing went to it: {log}");
    let v = chat(&mut s, &c);
    assert!(v["chat"].get("summary").is_none(), "{v}");
}

/// Summing up that fails leaves the ledger told, and those turns aren't asked about again;
/// stopped while it sums up, the question is let go, and Try again asks the chat's own; deleted,
/// it's let go too.
#[test]
fn summing_up_that_fails_or_is_stopped_leaves_the_ledger() {
    let mut s = ready("summary-failed");
    let (c, summing) = until_left_out(&mut s);
    let (q, _) = summing.expect("summed up");
    fail(&mut s, q, "network: connection refused");
    let (q, asked) = question(&mut s);
    assert!(asked.system.contains("What it held, oldest first") && !asked.system.contains("A summary of it"), "{}", asked.system);
    answer(&mut s, q, "Noted.");
    send(&mut s, Some(&c), "And now?");
    let (q, again) = question(&mut s);
    assert!(!again.system.starts_with(SUMMING_UP) && again.system == asked.system, "not asked again");
    answer(&mut s, q, "Done.");

    let mut s = ready("summary-stopped");
    let (c, summing) = until_left_out(&mut s);
    let (q, _) = summing.expect("summed up");
    assert_eq!(s.run("assistant.stop", &json!({"chat": c})).unwrap()["stopped"], true);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::Cancel { id } } if *id == q)), "let go");
    answer(&mut s, q, SUMMED);
    assert!(questions(&mut s).is_empty(), "its answer let go as it comes");
    assert!(chat(&mut s, &c)["chat"].get("summary").is_none());
    s.run("assistant.retry", &json!({"chat": c})).unwrap();
    let (_, asked) = question(&mut s);
    assert!(asked.system.contains("What it held, oldest first"), "{}", asked.system);

    // Deleted while it sums up: let go too.
    let mut s = ready("summary-deleted");
    let (c, summing) = until_left_out(&mut s);
    let (q, _) = summing.expect("summed up");
    s.run("assistant.delete", &json!({"chat": c})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::Cancel { id } } if *id == q)), "let go");
    answer(&mut s, q, SUMMED);
    assert!(questions(&mut s).is_empty());
}

/// What summing up a chat's start reads and costs is its reply's: counted with its answers, and
/// past what its model may cost for one, the chat's own question isn't asked.
#[test]
fn what_summing_up_reads_and_costs_is_the_replys() {
    let priced = |s: &mut Session| {
        if let Some(p) = s.prefs.ai.profiles.iter_mut().find(|p| p.id == "p1") {
            p.prices = Some(crate::AiPrices { read: 1_000_000, written: 0, cache_read: None, cache_written: None });
            p.spend_reply = Some(1_000);
        }
    };
    let mut s = ready("summary-counted");
    let (c, summing) = until_left_out(&mut s);
    let (q, _) = summing.expect("summed up");
    priced(&mut s);
    let read = s.ai_traces(Some(&c))[0].read;
    answer_counted(&mut s, q, SUMMED, 300);
    let r = &s.ai_traces(Some(&c))[0];
    assert_eq!((r.read, r.cost), (read + 300, Some(300)), "counted with its reply");
    chat_question(&mut s);

    let mut s = ready("summary-past-cost");
    let (c, summing) = until_left_out(&mut s);
    let (q, _) = summing.expect("summed up");
    priced(&mut s);
    answer_counted(&mut s, q, SUMMED, 1_000);
    assert!(questions(&mut s).is_empty(), "past its cost, the chat's question isn't asked");
    let r = &s.ai_traces(Some(&c))[0];
    assert_eq!((r.end, r.limit, r.cost), (crate::TraceEnd::Limit, Some(crate::ReplyLimit::Money), Some(1_000)), "{r:?}");
    let v = chat(&mut s, &c);
    assert!(v["chat"]["error"].as_str().is_some_and(|e| e.contains("what its model may cost for one reply")), "{v}");
    assert_eq!(v["chat"]["summary"]["text"], SUMMED, "the summary kept, for when it goes on");
}

/// Read again after MailCraft closed while a chat's start was summed up, the chat says its
/// answer never came, as one closed while its own question went.
#[test]
fn closed_while_its_start_is_summed_up_a_chat_says_so() {
    let mut s = ready("summary-closed");
    let (c, summing) = until_left_out(&mut s);
    summing.expect("summed up");
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    let v = chat(&mut again, &c);
    assert_eq!(v["chat"]["error"], "MailCraft closed before the answer came: send again to go on", "{v}");
}
