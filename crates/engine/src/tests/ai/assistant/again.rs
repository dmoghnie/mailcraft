//! Asking again: a chat whose question failed, or was stopped, asked again as it is (Try
//! again), and what came of a stopped answer kept.

use super::*;

/// The question chat `id` waits on fails with `error`.
fn fails(s: &mut Session, q: u64, error: &str) {
    s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: None, error: Some(error.into()) } });
}

/// A question that failed is asked again as the chat is, without the person writing, and its
/// error goes.
#[test]
fn a_failed_question_is_asked_again_as_the_chat_is() {
    let mut s = ready("again-failed");
    let c = send(&mut s, None, "What came today?");
    let (q, first) = question(&mut s);
    fails(&mut s, q, "the model's server: HTTP 503");
    assert!(questions(&mut s).is_empty());
    assert!(chat(&mut s, &c)["chat"]["error"].as_str().unwrap().contains("HTTP 503"));
    s.run("assistant.retry", &json!({"chat": c})).unwrap();
    let (_, again) = question(&mut s);
    assert_eq!(again.turns, first.turns, "asked as it was");
    assert!(chat(&mut s, &c)["chat"]["error"].is_null());
}

/// Nothing to ask again: while it answers, after its answer, or while a change waits on the
/// person.
#[test]
fn nothing_is_asked_again_while_it_answers_or_after_it_answered() {
    let mut s = ready("again-refused");
    let c = send(&mut s, None, "What came today?");
    let refused = |s: &mut Session| s.run("assistant.retry", &json!({"chat": c})).unwrap_err().to_string();
    assert!(refused(&mut s).contains("still answering"));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Two messages.", &[]);
    assert!(refused(&mut s).contains("nothing to ask again"));
    send(&mut s, Some(&c), "Archive the storyboard mail");
    let (q, _) = question(&mut s);
    let id = id_of(&s, STORYBOARD);
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [name_of(&id)], "folder": "archive"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "It waits for you to approve it.", &[]);
    let why = refused(&mut s);
    assert!(why.contains("nothing to ask again"), "the change waits on the person: {why}");
    assert!(questions(&mut s).is_empty());
}

/// Stopped as it's written, what came of the answer stays, to read; asked again, the new answer
/// takes its place.
#[test]
fn what_came_of_an_answer_stopped_stays_until_it_is_asked_again() {
    let mut s = ready("again-stopped");
    let c = send(&mut s, None, "Sum up my week");
    let (q, first) = question(&mut s);
    s.apply(Event::Ai { done: AiDone::Part { id: q, text: "Your week: three meetings".into(), thinking: "Count them.".into() } });
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    let v = chat(&mut s, &c);
    let last = v["chat"]["turns"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (last["role"].as_str(), last["text"].as_str(), last["stopped"].as_bool()),
        (Some("assistant"), Some("Your week: three meetings"), Some(true))
    );
    assert_eq!(last["thinking"], "Count them.");
    s.take_jobs();
    s.run("assistant.retry", &json!({"chat": c})).unwrap();
    let (_, again) = question(&mut s);
    assert_eq!(again.turns, first.turns, "the stopped answer gave way");
    // Stopped before any of it came, nothing is added.
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    assert_eq!(chat(&mut s, &c)["chat"]["turns"].as_array().map(Vec::len), Some(1));
}

/// Asked again, an answer stopped as it came isn't lost (fork issue 191: it was dropped): it's
/// kept as a version of the chat, to go back to once the new answer has come.
#[test]
fn a_stopped_answer_is_kept_as_a_version_when_it_is_asked_again() {
    let mut s = ready("again-kept");
    let c = send(&mut s, None, "Sum up my week");
    let (q, _) = question(&mut s);
    s.apply(Event::Ai { done: AiDone::Part { id: q, text: "Your week: three meetings".into(), thinking: String::new() } });
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    s.take_jobs();
    let stands = s.chat_standing(&c).expect("the chat");
    assert_eq!((stands.end, stands.partial), (crate::ReplyEnd::Stopped, true), "stopped, what came of it kept");
    assert!(matches!(stands.recover, crate::Recover::RetryAnswer { .. }), "its answer can be asked for again: {:?}", stands.recover);
    s.run("assistant.retry", &json!({"chat": c})).unwrap();
    let (q, again) = question(&mut s);
    assert!(again.turns.iter().all(|t| !t.text.contains("three meetings")), "the model isn't shown the stopped answer");
    let kept = s.ai.assistant.chat(&c).expect("the chat");
    assert!(kept.keeps_partial() && kept.forks.len() == 1, "kept as a version, not dropped");
    calls(&mut s, q, "Your week: three meetings and a review.", &[]);
    // Gone back to, it's the chat's answer again, as it was stopped.
    s.run("assistant.branch", &json!({"chat": c, "at": 1, "version": 0})).unwrap();
    let v = chat(&mut s, &c);
    let last = v["chat"]["turns"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((last["text"].as_str(), last["stopped"].as_bool()), (Some("Your week: three meetings"), Some(true)), "{last}");
}

/// Where a chat whose question failed stands (fork issue 191): what its reply read and changed
/// before that is said, and stays as it is when the answer is asked for again; which model is
/// asked is said too.
#[test]
fn where_a_failed_chat_stands_says_what_was_done_and_which_model_is_asked_again() {
    let mut s = ready("again-standing");
    let story = id_of(&s, STORYBOARD);
    let c = send(&mut s, None, "Archive the storyboard mail");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [name_of(&story)], "folder": "archive"}))]);
    let waits = s.chat_standing(&c).expect("the chat");
    assert_eq!((waits.recover.clone(), waits.did.read, waits.did.waiting), (crate::Recover::Nothing, 1, 1), "it waits on the person: {waits:?}");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let (q, _) = question(&mut s);
    fails(&mut s, q, "the model's server: HTTP 503");
    let stands = s.chat_standing(&c).expect("the chat");
    assert_eq!(stands.end, crate::ReplyEnd::Failed);
    assert_eq!((stands.did.made.len(), stands.did.read, stands.did.waiting, stands.did.failed.len()), (1, 1, 0, 0), "{:?}", stands.did);
    let asked = s.prefs.ai.profiles.first().map(|p| p.id.clone()).expect("a model");
    assert_eq!(stands.recover, crate::Recover::RetryAnswer { profile: asked });
    // Asked again, what was approved and made isn't made again.
    s.run("assistant.retry", &json!({"chat": c})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Archived.", &[]);
    let after = s.chat_standing(&c).expect("the chat");
    assert_eq!((after.end, after.did.made.len(), after.recover), (crate::ReplyEnd::Settled, 1, crate::Recover::Nothing));
}


/// An automation's run that failed is run again as the automation, in a run of its own, not
/// asked again in its chat (fork issue 191): where it stands names it.
#[test]
fn a_failed_automation_run_is_run_again_as_the_automation() {
    let mut s = ready("again-automation");
    let fridays = json!({"name": "Fridays", "job": "Sum up the week", "when": {"kind": "daily", "at": "08:00", "days": [4]}});
    s.run("automation.save", &fridays).unwrap();
    s.take_jobs();
    let c = s.run("automation.run", &json!({"name": "Fridays"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    fails(&mut s, q, "the model's server: HTTP 503");
    let stands = s.chat_standing(&c).expect("its chat");
    assert_eq!((stands.end, stands.recover), (crate::ReplyEnd::Failed, crate::Recover::RunAgain { automation: "Fridays".into() }));
}
