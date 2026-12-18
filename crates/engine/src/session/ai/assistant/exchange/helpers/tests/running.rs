//! Helpers started by `delegate` and given back: at most two at work at once, the answer and
//! what it relied on coming back to the call, a stop that stops them, a failure that fails the
//! call, and a restart that says it.

use super::*;

/// The helper chats at work now, by id: those listed as helpers.
fn helpers(s: &Session) -> Vec<String> {
    s.ai.assistant.heads().filter(|h| h.parent.is_some()).map(|h| h.id.clone()).collect()
}

/// A chat whose model, asked to look three ways, delegates three helpers at once: the chat's id.
fn three_asked(s: &mut Session, profile: &str) -> String {
    let c = send(s, "Look three ways");
    let (q, _) = question(s);
    let ask = |task: &str| (DELEGATE, json!({"task": task, "profile": profile}));
    calls(s, q, "", &[ask("First look"), ask("Second look"), ask("Third look")]);
    c
}

/// Three helpers asked for at once: two start, and the third once one of them answers; each
/// answer goes back to its own call, and the chat goes on once all have.
#[test]
fn three_helpers_asked_at_once_run_two_then_one() {
    let (mut s, m, _) = ready("helpers-three");
    let c = three_asked(&mut s, &m.local);
    let asked = questions(&mut s);
    assert_eq!(asked.len(), 2, "two at work at once");
    assert!(asked.iter().all(|(_, q)| q.system.starts_with("You are a helper")));
    assert!(asked[0].1.turns.last().unwrap().text.ends_with("First look"));
    let runs = chat_of(&mut s, &c).runs;
    assert!(
        runs.iter().all(|r| r.state == RunState::Waiting && r.what.starts_with("Helper: ")),
        "{:?}",
        runs.iter().map(|r| &r.what).collect::<Vec<_>>()
    );
    assert!(s.ai.assistant.listed().all(|h| h.id == c), "helpers aren't listed");
    answer(&mut s, asked[0].0, "Nothing in the first place.");
    let (third, q) = question(&mut s);
    assert!(q.turns.last().unwrap().text.ends_with("Third look"), "the third starts once a place is free");
    answer(&mut s, asked[1].0, "Nothing in the second.");
    assert!(questions(&mut s).is_empty(), "the chat waits for its third helper");
    answer(&mut s, third, "Nothing in the third.");
    let (_, back) = question(&mut s);
    let results = &back.turns.last().unwrap().results;
    assert_eq!(results.len(), 3);
    for (r, said) in results.iter().zip(["first place", "second", "third"]) {
        assert!(!r.error && r.content.contains("answered:") && r.content.contains(said), "{}", r.content);
        assert!(r.content.contains("[Its whole answer: helper chat c"), "{}", r.content);
    }
    assert_eq!(helpers(&s).len(), 3, "each helper's chat is kept, hidden");
}

/// A helper's answer comes back with the messages it relied on: their links open in the chat
/// that started it, which holds their account's mail now; what it gives back is fenced off as
/// mail, for the model to read as data.
#[test]
fn a_helpers_answer_comes_back_with_links_that_open_in_the_parent() {
    let (mut s, m, _) = ready("helpers-links");
    let story = message(&s, "Storyboard review on Thursday");
    let c = send(&mut s, "What does Zoe want?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[(DELEGATE, json!({"task": "Find what Zoe wants for the storyboard", "title": "Zoe's storyboard", "profile": m.local}))]);
    let (q, asked) = question(&mut s);
    let told: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(told.contains(&"find_messages") && told.contains(&"load_tools") && !told.contains(&DELEGATE), "{told:?}");
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (q, _) = question(&mut s);
    let link = crate::assistant_message_link(&story);
    answer(&mut s, q, &format!("Zoe wants the revised frames: [Storyboard review]({link})."));
    let (_, back) = question(&mut s);
    let r = &back.turns.last().unwrap().results[0];
    assert!(r.content.starts_with("<<mail-") && r.content.contains("Helper Zoe's storyboard (Local) answered:"), "{}", r.content);
    let parent = chat_of(&mut s, &c);
    assert!(parent.linked(&link).is_some(), "its link opens in the parent");
    assert!(parent.accounts.contains(&"sample".to_string()), "its mail is in the parent now");
    assert_eq!(parent.runs[0].state, RunState::Ran);
}

/// The person stops the chat: its helpers at work stop too (their questions let go), the one
/// waiting to start never does, and the calls say why.
#[test]
fn a_stopped_chat_stops_its_helpers() {
    let (mut s, m, _) = ready("helpers-stop");
    let c = three_asked(&mut s, &m.local);
    let asked = questions(&mut s);
    assert_eq!(asked.len(), 2);
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    let cancelled = s.take_jobs().into_iter().filter(|j| matches!(j, Job::Ai { work: AiWork::Cancel { .. } })).count();
    assert_eq!(cancelled, 2, "both helpers' questions let go");
    let runs = chat_of(&mut s, &c).runs;
    assert!(runs.iter().all(|r| r.state == RunState::Failed && r.result == "stopped before the helper finished"), "{:?}", runs.len());
    // Their answers, come late, are dropped; nothing more starts.
    answer(&mut s, asked[0].0, "Late");
    s.tick();
    assert!(questions(&mut s).is_empty());
    assert_eq!(helpers(&s).len(), 2, "the third never started");
}

/// A helper whose model fails fails the call that started it, saying why; a call asking for what
/// can't be had fails at once, and no helper starts.
#[test]
fn a_helper_that_fails_fails_its_call() {
    let (mut s, m, _) = ready("helpers-fail");
    let c = send(&mut s, "Look");
    let (q, _) = question(&mut s);
    calls(
        &mut s,
        q,
        "",
        &[
            (DELEGATE, json!({"profile": m.local})),
            (DELEGATE, json!({"task": "Look", "profile": "p99"})),
            (DELEGATE, json!({"task": "Look", "accounts": ["elsewhere"]})),
            (DELEGATE, json!({"task": "Look", "tools": ["send_in_loop"]})),
            (DELEGATE, json!({"task": "Look", "profile": m.local})),
        ],
    );
    let (q, _) = question(&mut s);
    fail(&mut s, q, "network: connection refused");
    let (_, back) = question(&mut s);
    let results = &back.turns.last().unwrap().results;
    let said = ["`task`", "no model profile p99", "elsewhere isn't an account", "send_in_loop isn't a tool a helper may have", "connection refused"];
    for (r, said) in results.iter().zip(said) {
        assert!(r.error && r.content.contains(said), "{said}: {}", r.content);
    }
    assert_eq!(helpers(&s).len(), 1, "only the call that could be made started one");
    assert_eq!(chat_of(&mut s, &c).runs.len(), 5);
}

/// Helpers turned off while some wait to start: those never start, and their calls say why;
/// those at work finish.
#[test]
fn helpers_turned_off_never_start_those_waiting() {
    let (mut s, m, _) = ready("helpers-off-waiting");
    let c = three_asked(&mut s, &m.local);
    let asked = questions(&mut s);
    assert_eq!(asked.len(), 2);
    s.run("ai.helpers", &json!({"on": false})).unwrap();
    answer(&mut s, asked[0].0, "Nothing in the first place.");
    assert!(questions(&mut s).is_empty(), "the third doesn't start");
    answer(&mut s, asked[1].0, "Nothing in the second.");
    let (_, back) = question(&mut s);
    let results = &back.turns.last().unwrap().results;
    assert!(results[2].error && results[2].content.contains("turned helpers off"), "{}", results[2].content);
    assert_eq!(helpers(&s).len(), 2);
    assert!(chat_of(&mut s, &c).runs.iter().all(|r| r.state != RunState::Waiting));
}

/// A helper's chat deleted while it works (by a command, or with an account it holds) fails
/// the call that started it, and that chat goes on rather than waiting for it for ever.
#[test]
fn a_helper_deleted_at_work_fails_its_call() {
    let (mut s, m, _) = ready("helpers-deleted");
    let c = send(&mut s, "Look");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[(DELEGATE, json!({"task": "Look", "profile": m.local}))]);
    let (_, asked) = question(&mut s);
    assert!(asked.system.starts_with("You are a helper"));
    let helper = helpers(&s).remove(0);
    s.run("assistant.delete", &json!({"chat": helper})).unwrap();
    let (_, back) = question(&mut s);
    let r = &back.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("the helper's chat was deleted"), "{}", r.content);
    assert_eq!(chat_of(&mut s, &c).runs[0].state, RunState::Failed);
}

/// MailCraft closed while a helper worked: read again, the call says so, and helpers aren't
/// begun again.
#[test]
fn a_restart_says_the_helper_never_finished() {
    let (mut s, m, _) = ready("helpers-restart");
    let c = send(&mut s, "Look");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[(DELEGATE, json!({"task": "Look", "profile": m.local}))]);
    s.take_jobs();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(crate::tests::NOW, 0));
    let parent = chat_of(&mut again, &c);
    assert_eq!(parent.runs[0].state, RunState::Failed);
    assert_eq!(parent.runs[0].result, "MailCraft closed before the helper finished");
    again.tick();
    assert!(questions(&mut again).is_empty(), "no helper begun again");
    assert_eq!(again.ai.assistant.listed().count(), 1);
}
