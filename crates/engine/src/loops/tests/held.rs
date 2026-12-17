//! A reply that comes while a loop's message is held in the Outbox, or waits for the person, is
//! never left until the next deadline. The agent's own message, sent under the approval without
//! the reply, is taken back and the agent works on the reply instead; one the person approved goes
//! as they approved it, and the reply is worked on right after; one the person declines leaves the
//! reply to be worked on.

use super::*;
use crate::tests::file_in;

/// Dana's reply to the agent's message `<m2@studio.example>`, come at `TODAY + 300`.
fn dana_replies(s: &mut Session, account: &str) -> MessageKey {
    s.clock.now = TODAY + 600;
    file_in(s, mail(account, "INBOX", 1, "dana@client.example", "<r1@client.example>", "<m2@studio.example>", TODAY + 300), None)
}

/// What the agent writes in loop `id`.
fn chaser(id: &str) -> LoopOutgoing {
    LoopOutgoing { loop_id: id.into(), body: "Any news on the contract?".into(), ..LoopOutgoing::default() }
}

/// Asked in chat `c1`'s call `k1`, by a run the person began.
fn asker() -> Asker {
    Asker { chat: "c1".into(), call: "k1".into(), run: Run::default() }
}

/// The wake waiting for loop `id`: what woke it, and the messages it points at.
fn wake_of(s: &Session, id: &str) -> Option<(WakeCause, Vec<String>)> {
    s.loops.wakes.waiting.iter().find(|w| w.loop_id == id).map(|w| (w.cause, w.messages.clone()))
}

/// The agent's chaser, held under the approval, is taken back when Dana answers meanwhile: it
/// never goes, the follow-up it used is given back, and the agent is woken for her reply, started
/// by mail and pointed at it.
#[test]
fn a_reply_takes_back_the_agents_held_chaser_and_wakes_it() {
    let (mut s, account) = studio("loops-held-withdrawn");
    local_model(&mut s, &account);
    let id = contract_loop(&mut s, &account, LoopState::Replied);
    s.clock.now = TODAY;
    let sent = s.loop_send(&chaser(&id), &asker()).unwrap();
    assert!(matches!(sent, LoopSent::Held { .. }), "{sent:?}");
    assert_eq!(kept(&mut s, &id).approval.map(|a| a.sends_left), Some(FOLLOW_UPS_DEFAULT - 1));

    let reply = dana_replies(&mut s, &account);
    assert!(s.store.as_ref().unwrap().outbox(&account).is_empty(), "taken back");
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Replied);
    assert_eq!(item.sends.len(), 1, "only the message before it");
    assert_eq!(item.approval.as_ref().map(|a| a.sends_left), Some(FOLLOW_UPS_DEFAULT), "its follow-up given back");
    assert!(item.timeline.iter().any(|e| e.kind == EventKind::Cancelled && e.text == WITHDRAWN), "{:?}", item.timeline);
    assert!(item.replies_waiting.is_empty());
    assert_eq!(wake_of(&s, &id), Some((WakeCause::Reply, vec![reply.to_id()])));
    s.tick();
    let c = kept(&mut s, &id).chats.last().cloned().expect("woken");
    let shown = chat(&mut s, &c)["chat"].clone();
    assert_eq!(shown["startedByMail"], json!(true));
    assert!(shown["turns"][0]["context"].to_string().contains(&reply.to_id()), "pointed at the reply: {shown}");
}

/// A message the person approved goes as they approved it, reply or not; once it has, the loop
/// is replied to and the agent woken for the reply that came while it was held.
#[test]
fn a_reply_while_the_persons_message_is_held_is_worked_on_once_it_goes() {
    let (mut s, account) = studio("loops-held-persons");
    let id = contract_loop(&mut s, &account, LoopState::Replied);
    s.clock.now = TODAY;
    s.loop_send_approved(&chaser(&id)).unwrap();
    let compose = kept(&mut s, &id).sends.last().map(|x| x.compose_id).unwrap();

    let reply = dana_replies(&mut s, &account);
    assert_eq!(s.store.as_ref().unwrap().outbox(&account).len(), 1, "the person's message stays held");
    let item = kept(&mut s, &id);
    assert!(matches!(item.state, LoopState::Sending { .. }), "{:?}", item.state);
    assert_eq!(item.replies_waiting, [reply.to_id()]);
    assert!(wake_of(&s, &id).is_none(), "not while it's held");

    s.apply(Event::Sent { account: account.clone(), id: compose });
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::Replied, "worked on right after it went");
    assert!(item.replies_waiting.is_empty());
    assert_eq!(wake_of(&s, &id), Some((WakeCause::Reply, vec![reply.to_id()])));
}

/// A reply that comes while a message waits for the person's approval leaves the question with
/// them; declined, the agent is woken for the reply.
#[test]
fn a_reply_while_a_message_waits_for_approval_is_worked_on_once_declined() {
    let (mut s, account) = studio("loops-held-asked");
    let id = contract_loop(&mut s, &account, LoopState::Replied);
    s.loop_update(&id, |l| l.approval = None).unwrap();
    s.clock.now = TODAY;
    assert_eq!(s.loop_send(&chaser(&id), &asker()).unwrap(), LoopSent::Asked(Why::NoApproval));

    let reply = dana_replies(&mut s, &account);
    let item = kept(&mut s, &id);
    assert_eq!(item.state, LoopState::AwaitingApproval { chat: "c1".into(), call: "k1".into() }, "the person still decides");
    assert!(wake_of(&s, &id).is_none());

    s.run("loop.decline", &json!({"loop": id})).unwrap();
    assert_eq!(kept(&mut s, &id).state, LoopState::Replied);
    assert_eq!(wake_of(&s, &id), Some((WakeCause::Reply, vec![reply.to_id()])));
}

/// Someone else writing while the agent's message is held takes nothing back: only someone the
/// loop waits on does (a stranger can't stop the loop's mail, an injection guard).
#[test]
fn a_stranger_takes_back_nothing() {
    let (mut s, account) = studio("loops-held-stranger");
    let id = contract_loop(&mut s, &account, LoopState::Replied);
    s.clock.now = TODAY;
    s.loop_send(&chaser(&id), &asker()).unwrap();
    s.clock.now = TODAY + 600;
    file_in(&mut s, mail(&account, "INBOX", 1, "eve@elsewhere.example", "<x1@elsewhere.example>", "<m2@studio.example>", TODAY + 300), None);
    assert_eq!(s.store.as_ref().unwrap().outbox(&account).len(), 1, "still held");
    assert!(kept(&mut s, &id).replies_waiting.is_empty());
}
