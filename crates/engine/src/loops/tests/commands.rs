//! The commands: track a conversation as a loop, list and read loops, close, reopen, pause,
//! resume and delete one; `loops.open` sorts them by what they wait for.

use serde_json::{Value, json};

use super::*;
use crate::tests::sample_session;
use crate::{CmdError, CmdResult, Session};

/// The key of the message `subject` in the list shown.
fn key(s: &Session, subject: &str) -> String {
    s.list.iter().find(|m| m.subject == subject).map(|m| m.key.to_id()).unwrap_or_else(|| panic!("no {subject}"))
}

fn track(s: &mut Session, v: Value) -> Value {
    s.run("loop.track", &v).unwrap()["loop"].clone()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

/// A message the person got is tracked for its sender's reply, one they sent for its
/// recipients'; the same conversation twice is the one loop.
#[test]
fn a_conversation_is_tracked_as_a_loop() {
    let mut s = sample_session("loops-track");
    let subject = s.list.first().map(|m| m.subject.clone()).unwrap();
    let k = key(&s, &subject);
    let got = track(&mut s, json!({"key": k, "deadline": "2099-03-01"}));
    assert!(id_ok(&id(&got)), "{got}");
    assert_eq!((got["state"].as_str(), got["goal"].as_str(), got["account"].as_str()), (Some("waiting"), Some(subject.as_str()), Some("sample")));
    let from = s.list.first().map(|m| m.from.email.to_lowercase()).unwrap();
    assert_eq!(got["people"], json!([from]));
    assert_eq!(got["wake"]["why"], "noReplyBy");
    let again = s.run("loop.track", &json!({"key": key(&s, &subject)})).unwrap();
    assert_eq!((again["already"].as_bool(), id(&again["loop"])), (Some(true), id(&got)));
    let full = s.run("loop.get", &json!({"loop": id(&got)})).unwrap()["loop"].clone();
    let message_id = s.list.first().map(|m| m.message_id.clone()).unwrap();
    assert_eq!(full["timeline"][0]["message"], json!(message_id));
    assert_eq!(full["createdBy"], json!({"kind": "person"}));
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let k = key(&s, "Festival poster order");
    let sent = track(&mut s, json!({"key": k, "goal": "  Posters printed by Friday "}));
    assert_eq!((sent["people"].clone(), sent["goal"].as_str()), (json!(["orders@printshop.example"]), Some("Posters printed by Friday")));
    assert_eq!(s.run("loop.list", &json!({})).unwrap()["loops"].as_array().map(Vec::len), Some(2));
}

/// What can't be tracked says why, and tracks nothing.
#[test]
fn tracking_refuses_what_it_cant_follow() {
    let mut s = sample_session("loops-track-refused");
    let k = s.list.first().map(|m| m.key.to_id()).unwrap();
    for bad in [
        json!({}),
        json!({"key": "sample:1:999999:INBOX"}),
        json!({"key": k, "deadline": "2001-01-01"}),
        json!({"key": k, "deadline": "soon"}),
        json!({"key": k, "goal": "g".repeat(GOAL_MOST + 1)}),
    ] {
        assert!(matches!(s.run("loop.track", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(s.loop_items().is_empty());
}

/// A message whose subject is longer than a goal may be is still tracked, its subject cut to
/// one: the goal wasn't the person's to make shorter.
#[test]
fn a_long_subject_is_cut_to_a_goal() {
    let mut s = sample_session("loops-track-long");
    let k = s.list.first().map(|m| m.key.to_id()).unwrap();
    if let Some(m) = s.list.first_mut() {
        std::sync::Arc::make_mut(m).subject = "s".repeat(GOAL_MOST * 3);
    }
    let got = track(&mut s, json!({"key": k}));
    assert_eq!(got["goal"].as_str().map(|g| g.chars().count()), Some(GOAL_MOST));
}

/// The person closes, reopens, pauses and resumes a loop; deletes it once it's closed.
#[test]
fn the_person_closes_reopens_pauses_and_deletes_a_loop() {
    let mut s = sample_session("loops-person");
    let k = s.list.first().map(|m| m.key.to_id()).unwrap();
    let l = id(&track(&mut s, json!({"key": k})));
    let run = |s: &mut Session, id: &str, v: Value| s.run(id, &v);
    let state = |r: CmdResult| r.unwrap()["loop"]["state"].as_str().unwrap().to_string();
    let paused = run(&mut s, "loop.pause", json!({"loop": l})).unwrap();
    assert_eq!(paused["loop"]["paused"], true);
    assert!(matches!(run(&mut s, "loop.pause", json!({"loop": l})), Err(CmdError::Disabled(_))), "paused already");
    assert_eq!(run(&mut s, "loop.resume", json!({"loop": l})).unwrap()["loop"]["paused"], false);
    assert!(matches!(run(&mut s, "loop.delete", json!({"loop": l})), Err(CmdError::Disabled(_))), "only a closed one");
    assert!(matches!(run(&mut s, "loop.revokeApproval", json!({"loop": l})), Err(CmdError::Disabled(_))), "none to take back");
    let done = run(&mut s, "loop.done", json!({"loop": l, "summary": "They answered on the phone"})).unwrap();
    assert_eq!((done["loop"]["state"].as_str(), done["loop"]["summary"].as_str()), (Some("done"), Some("They answered on the phone")));
    assert_eq!(s.run("loop.list", &json!({})).unwrap()["loops"], json!([]));
    assert_eq!(s.run("loop.list", &json!({"state": "closed"})).unwrap()["loops"][0]["id"], json!(l));
    assert!(matches!(s.run("loop.list", &json!({"state": "sideways"})), Err(CmdError::Params(_))));
    assert_eq!(state(run(&mut s, "loop.reopen", json!({"loop": l}))), "waiting", "the person's own waits again");
    run(&mut s, "loop.done", json!({"loop": l})).unwrap();
    assert_eq!(run(&mut s, "loop.delete", json!({"loop": l})).unwrap()["deleted"], json!(l));
    assert!(s.loop_items().is_empty());
    for cmd in ["loop.get", "loop.done", "loop.reopen", "loop.pause", "loop.resume", "loop.revokeApproval", "loop.delete"] {
        assert!(matches!(s.run(cmd, &json!({"loop": l})), Err(CmdError::Params(_))), "{cmd}: gone");
        assert!(matches!(s.run(cmd, &json!({})), Err(CmdError::Params(_))), "{cmd}: none named");
    }
    let asks = |id: &str| s.registry().get(id).and_then(|c| c.asks).is_some();
    assert!(asks("loop.delete") && !asks("loop.track") && !asks("loop.done"), "deleting for good asks agents");
}

/// `loops.open` sorts loops by what they wait for, and lists the mail waited on that no loop
/// follows.
#[test]
fn loops_open_sorts_loops_by_what_they_wait_for() {
    let mut s = sample_session("loops-open");
    let now = s.clock.now;
    let at = |l: LoopItem, n: u64, state: LoopState| LoopItem { id: id_from(n), account: "sample".into(), state, updated: now, ..l };
    for (n, state) in [
        (1, LoopState::Escalated { why: "someone else wrote".into() }),
        (2, LoopState::Drafting),
        (3, LoopState::Waiting),
        (4, LoopState::Done { summary: "signed".into() }),
        (5, LoopState::Sending { outbox: None, until: now + 300 }),
        (6, LoopState::AwaitingApproval { chat: "c1".into(), call: "t1".into() }),
    ] {
        s.loop_add(at(agent_loop(), n, state)).unwrap();
    }
    s.loop_add(LoopItem { updated: now - 8 * DAY, ..at(agent_loop(), 7, LoopState::Failed { why: "no".into() }) }).unwrap();
    let open = s.run("loops.open", &json!({})).unwrap();
    let ids = |k: &str| open[k].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(ids("needsYou").len(), 2);
    assert!(ids("needsYou").contains(&id_from(1)) && ids("needsYou").contains(&id_from(6)));
    assert_eq!(ids("working").len(), 2);
    assert_eq!(ids("waiting"), [id_from(3)]);
    assert_eq!(ids("recentlyDone"), [id_from(4)], "the one failed 8 days ago is no longer recent");
    assert_eq!(open["commitments"], json!({"mine": [], "theirs": []}));
    assert_eq!(open["locked"], false);
    assert_eq!(open["needsYou"].as_array().unwrap().iter().find(|l| l["id"] == json!(id_from(1))).unwrap()["why"], "someone else wrote");
    assert!(open["waitingOn"].is_array());
    // Sent mail nobody answered is waited on, until a loop follows it: the sample's order to the
    // print shop, three days old.
    s.prefs.no_answer = true;
    s.clock.now += 2 * DAY;
    s.no_answer_now();
    let waited = |s: &mut Session| {
        let open = s.run("loops.open", &json!({})).unwrap();
        open["waitingOn"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["kind"].as_str().unwrap().to_string(), w["subject"].as_str().unwrap().to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(waited(&mut s), [("noAnswer".to_string(), "Festival poster order".to_string())]);
    s.run("folder.open", &json!({"account": "sample", "folder": "Sent"})).unwrap();
    let k = key(&s, "Festival poster order");
    track(&mut s, json!({"key": k}));
    assert!(waited(&mut s).is_empty(), "a loop follows it");
    // Sent mail flagged for a follow-up is waited on too.
    s.reply_watches.push(crate::session::ReplyWatch {
        account: "sample".into(),
        message_id: "<w1@studio.example>".into(),
        follow_up: crate::SentFollowUp { due: Some(now / DAY + 3), reminder: None },
        flagged: true,
        since: now,
        later: false,
        went: 0,
        known: Vec::new(),
        subject: "invoice for the mix".into(),
        to: vec!["ana@soundlab.example".into()],
    });
    let watch = s.run("loops.open", &json!({})).unwrap()["waitingOn"][0].clone();
    assert_eq!(
        watch,
        json!({"kind": "replyWatch", "account": "sample", "messageId": "<w1@studio.example>", "subject": "invoice for the mix", "to": ["ana@soundlab.example"], "since": now, "due": now / DAY + 3})
    );
}
