//! Which decisions may be taken together (fork issue 184), with a loop among them: a chat's own
//! Approve all and Decline all and the review inbox take the same set, the one the engine works
//! out (to decline, the loop with it: owner decision 1); a set is decided call by call, so what
//! changed since it was shown is skipped and said, and what came after it never joins.

use mailcraft_model::AiToolCall;
use serde_json::Value;

use super::tools::{calls, question};
use super::*;
use crate::tests::file_in;
use crate::{DecidedAlone, RunState, ToolRun};

/// Riley's account with Deleted Items too, a model on this computer, and three messages in the
/// Inbox: their ids as a change names them.
fn mailbox(name: &str) -> (Session, String, Vec<String>) {
    let (mut s, account) = crate::tests::server_account(
        name,
        json!({"email": "riley@studio.example", "password": "pw"}),
        &[("INBOX", FolderRole::Inbox), ("Sent", FolderRole::Sent), ("Archive", FolderRole::Archive), ("Deleted Items", FolderRole::Trash)],
    );
    s.prefs.undo_send_secs = 0;
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    local_model(&mut s, &account);
    let ids = (1..=3)
        .map(|n| {
            file_in(&mut s, mail(&account, "INBOX", n, "dana@client.example", &format!("<m{n}@client.example>"), "", TODAY - HOUR), None).to_id()
        })
        .collect();
    s.take_jobs();
    (s, account, ids)
}

/// A chat proposing two moves, a delete and a loop: its id.
fn two_moves_a_delete_and_a_loop(s: &mut Session, account: &str, ids: &[String]) -> String {
    let c = s.run("assistant.send", &json!({"text": "Tidy up and chase Dana"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(s);
    let start = json!({"goal": "Hear back from Dana", "account": account, "to": ["dana@client.example"], "subject": "Contract", "body": "Could you sign it?"});
    calls(
        s,
        q,
        &[
            ("move_messages", json!({"ids": [ids[0]], "folder": "archive"})),
            ("move_messages", json!({"ids": [ids[1]], "folder": "archive"})),
            ("delete_messages", json!({"ids": [ids[2]]})),
            (START_LOOP, start),
        ],
    );
    c
}

/// The state of each of chat `c`'s calls `call_0`…, in order.
fn states(s: &Session, c: &str, n: usize) -> Vec<RunState> {
    let chat = s.ai.assistant.chat(c).expect("the chat");
    (0..n).map(|i| chat.run(&format!("call_{i}")).map(|r| r.state).expect("its run")).collect()
}

/// One chat with two moves, a delete and a loop: the engine says once which may be taken
/// together and why each of the others is left out: to approve, the moves; to decline, the moves
/// and the loop (owner decision 1). Deciding all of the chat and deciding the set from the
/// review inbox take exactly that set. Approve all took the delete too, and Decline all a loop
/// no count told of.
#[test]
fn a_chat_and_the_review_inbox_take_the_same_set_approving_and_declining() {
    use RunState::{Declined, Done, Proposed};
    for approve in [true, false] {
        for from_chat in [true, false] {
            let (mut s, account, ids) = mailbox("together-same-set");
            let c = two_moves_a_delete_and_a_loop(&mut s, &account, &ids);
            let of_chat = s.decisions_waiting(Some(&c));
            let of_all: Vec<_> = s.decisions_waiting(None).into_iter().filter(|i| i.chat == c).collect();
            assert_eq!(of_chat, of_all, "one list, for the chat and for everything waiting");
            let why = |call: &str| of_chat.iter().find(|i| i.call == call).map(|i| i.alone).unwrap_or_else(|| panic!("{call}: {of_chat:?}"));
            assert_eq!(
                [why("call_0"), why("call_1"), why("call_2"), why("call_3")],
                [None, None, Some(DecidedAlone::Deletes), Some(DecidedAlone::LoopStart)],
                "the moves together; the delete and the loop each on its own, with why"
            );
            let set: Vec<Value> = of_chat.iter().filter(|i| i.together(approve)).map(|i| json!({"chat": i.chat, "call": i.call})).collect();
            let n = if approve { 2 } else { 3 };
            assert_eq!(set.len(), n, "approve={approve}: the loop is declined with the moves, never approved with them");
            let decided = if from_chat {
                s.run("assistant.decide", &json!({"chat": c, "approve": approve})).unwrap()
            } else {
                s.run("review.decide", &json!({"items": set, "approve": approve})).unwrap()
            };
            assert_eq!(decided["decided"], n, "approve={approve} from_chat={from_chat}: {decided}");
            let (moved, started) = if approve { (Done, Proposed) } else { (Declined, Declined) };
            assert_eq!(states(&s, &c, 4), [moved, moved, Proposed, started], "approve={approve} from_chat={from_chat}");
            assert!(s.loop_items().is_empty(), "no loop started");
        }
    }
}

/// A set shown, then one of it decided on its card and a delete named with it (as a list gone
/// stale would): deciding the set makes what still may go together, skips the two with why,
/// and says how many still wait. A proposal that came after the set was shown isn't in it:
/// it stays waiting.
#[test]
fn what_changed_since_a_set_was_shown_is_skipped_and_said_and_nothing_joins_it() {
    use RunState::{Declined, Done, Proposed};
    let (mut s, account, ids) = mailbox("together-skipped");
    let c = two_moves_a_delete_and_a_loop(&mut s, &account, &ids);
    let shown: Vec<Value> = ["call_0", "call_1", "call_2"].iter().map(|call| json!({"chat": c, "call": call})).collect();
    // While the review is open: the first move is declined on its card, and a flag is proposed.
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": false})).unwrap();
    let mut kept = s.ai.assistant.chat(&c).cloned().unwrap();
    let late = AiToolCall { id: "call_late".into(), name: "mark_messages".into(), input: json!({"ids": [ids[1]], "flagged": true}) };
    kept.turns.last_mut().unwrap().turn.calls.push(late.clone());
    let run = ToolRun { call: late.id.clone(), tool: late.name.clone(), state: Proposed, ..kept.run("call_1").cloned().unwrap() };
    kept.runs.push(run);
    s.chat_put_for_tests(kept);

    let decided = s.run("review.decide", &json!({"items": shown, "approve": true})).unwrap();
    assert_eq!(decided["applied"], json!([{"chat": c, "call": "call_1"}]), "{decided}");
    let skipped: Vec<(&str, &str)> =
        decided["skipped"].as_array().unwrap().iter().map(|k| (k["call"].as_str().unwrap(), k["code"].as_str().unwrap())).collect();
    assert_eq!(skipped, [("call_0", "notWaiting"), ("call_2", "deletes")], "{decided}");
    assert!(decided["skipped"][1]["why"].as_str().is_some_and(|w| w.contains("on its own")), "{decided}");
    assert_eq!(decided["failed"], json!([]), "{decided}");
    // The delete, the loop and the late flag.
    assert_eq!(decided["pending"], 3, "{decided}");
    assert_eq!(states(&s, &c, 4), [Declined, Done, Proposed, Proposed]);
    assert_eq!(s.ai.assistant.chat(&c).and_then(|k| k.run("call_late")).map(|r| r.state), Some(Proposed), "it came after the set was shown");
}
