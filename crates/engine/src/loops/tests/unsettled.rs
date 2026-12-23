//! A send whose outcome isn't known (fork issue 191): until it's reconciled the loop isn't
//! reopened and its chat isn't asked again, so nothing is sent twice. `loop.checkSend` looks in
//! Sent again, and takes the person's word where no copy is there.

use serde_json::{Value, json};

use super::approving::proposed;
use super::*;
use crate::tests::file_in;
use crate::{CmdError, Recover};

/// The contract loop of `account`, its message held until now and an hour past its time with
/// no word of it and no copy in Sent: the loop asks whether it went. Its id.
fn lost(s: &mut Session, account: &str, message_id: &str) -> String {
    s.clock.now = TODAY;
    let id = contract_loop(s, account, LoopState::Sending { outbox: Some(42), until: TODAY });
    let mut item = kept(s, &id);
    item.sends[0].message_id = message_id.into();
    s.loop_put(item).unwrap();
    s.clock.now = TODAY + HOUR + 1;
    s.tick();
    assert!(send_unsettled(&kept(s, &id)), "{:?}", kept(s, &id).state);
    id
}

/// Unsettled, the loop isn't reopened (back at work it could send the message again), and only
/// the person reconciles it. Looked for again with no copy in Sent, nothing changes; once its
/// copy is there, it went, and the loop waits for a reply.
#[test]
fn an_unsettled_send_is_checked_before_the_loop_goes_back_to_work() {
    let (mut s, account) = studio("loops-unsettled");
    let id = lost(&mut s, &account, "<m3@studio.example>");
    let refused = s.run("loop.reopen", &json!({"loop": id}));
    assert!(matches!(&refused, Err(CmdError::Disabled(why)) if why.contains("check its sending status first")), "{refused:?}");
    assert!(!s.loops.wakes.busy(&id), "nothing woke the agent");
    assert!(s.agent_command("loop.checkSend").is_err(), "the person's alone");
    for bad in [json!({"loop": id, "went": "yes"}), json!({"loop": id, "went": 1}), json!({})] {
        assert!(matches!(s.run("loop.checkSend", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    let got = s.run("loop.checkSend", &json!({"loop": id})).unwrap();
    assert_eq!((got["went"].clone(), got["found"].clone()), (Value::Null, json!(false)), "no copy, no word: {got}");
    assert!(send_unsettled(&kept(&mut s, &id)), "still unsettled");
    // Its copy turns up in Sent: found, it went.
    file_in(&mut s, mail(&account, "Sent", 1, "riley@studio.example", "<m3@studio.example>", "", TODAY + 30), None);
    let got = s.run("loop.checkSend", &json!({"loop": id})).unwrap();
    assert_eq!((got["went"].clone(), got["found"].clone(), got["loop"]["state"].clone()), (json!(true), json!(true), json!("sent")), "{got}");
    let item = kept(&mut s, &id);
    assert_eq!(item.timeline.last().map(|e| (e.kind, e.text.as_str())), Some((EventKind::Sent, "its copy was found in Sent")));
    assert_eq!(item.sends.len(), 1, "it counts as sent");
    let settled = s.run("loop.checkSend", &json!({"loop": id}));
    assert!(matches!(settled, Err(CmdError::Disabled(_))), "nothing unsettled any more: {settled:?}");
    s.run("loop.done", &json!({"loop": id})).unwrap();
}

/// With no copy to find, the person's word settles it: it went (the loop waits for a reply, the
/// message counted), or it didn't (the send is forgotten, and the loop goes back to work).
#[test]
fn the_persons_word_settles_a_send_no_copy_is_found_of() {
    let (mut s, account) = studio("loops-unsettled-word");
    let went = lost(&mut s, &account, "<m3@studio.example>");
    let got = s.run("loop.checkSend", &json!({"loop": went, "went": true})).unwrap();
    assert_eq!((got["went"].clone(), got["found"].clone()), (json!(true), json!(false)), "{got}");
    let item = kept(&mut s, &went);
    assert_eq!((item.state.clone(), item.sends.len()), (LoopState::Sent, 1));
    assert_eq!(item.timeline.last().map(|e| e.text.as_str()), Some("you said it went"));
    s.run("loop.done", &json!({"loop": went})).unwrap();

    let never = lost(&mut s, &account, "<m4@studio.example>");
    let got = s.run("loop.checkSend", &json!({"loop": never, "went": false})).unwrap();
    assert_eq!(got["went"], json!(false), "{got}");
    let item = kept(&mut s, &never);
    assert_eq!((item.state.clone(), item.sends.len()), (LoopState::Drafting, 0), "forgotten, and back at work");
    assert!(s.loops.wakes.busy(&never), "the agent is woken for it");
}

/// The chat a loop works in isn't asked again while its send is unsettled: where it stands says
/// to check the sending status, and asking again is refused. Settled, the chat may go on.
#[test]
fn a_chat_isnt_asked_again_while_its_loops_send_is_unsettled() {
    let (mut s, _, l) = proposed("loops-unsettled-chat");
    let stands = |s: &Session| s.chat_standing("c1").map(|x| x.recover);
    assert!(!matches!(stands(&s), Some(Recover::CheckSend { .. })), "nothing unsettled yet: {:?}", stands(&s));
    s.loop_update(&l.id, |x| x.state = LoopState::Escalated { why: crate::loops::triggers::UNKNOWN.into() }).unwrap();
    assert_eq!(stands(&s), Some(Recover::CheckSend { loop_id: l.id.clone() }));
    let refused = s.run("assistant.retry", &json!({"chat": "c1"}));
    assert!(matches!(&refused, Err(CmdError::Disabled(why)) if why.contains("check its sending status first")), "{refused:?}");
    assert!(s.take_jobs().is_empty(), "nothing was asked of the model");
    s.run("loop.checkSend", &json!({"loop": l.id, "went": true})).unwrap();
    assert!(!matches!(stands(&s), Some(Recover::CheckSend { .. })), "settled: {:?}", stands(&s));
}
