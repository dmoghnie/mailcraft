//! The state machine: every state against every trigger, as the table says; what isn't in it
//! is refused (what the agent, the person and the sending do) or only noted (what mail says).

use super::*;

/// Every state a loop can be in.
pub(super) fn states() -> Vec<LoopState> {
    vec![
        LoopState::Drafting,
        LoopState::AwaitingApproval { chat: "c1".into(), call: "t1".into() },
        LoopState::Sending { outbox: Some(4), until: NOW + 300 },
        LoopState::Sent,
        LoopState::Delivered,
        LoopState::Read,
        LoopState::Replied,
        LoopState::Waiting,
        LoopState::Escalated { why: "someone else wrote".into() },
        LoopState::Done { summary: "signed".into() },
        LoopState::Failed { why: "no answer".into() },
    ]
}

/// Every trigger, by the name the table uses.
fn triggers() -> Vec<(&'static str, Trigger)> {
    let wake = Some(Wake { at: NOW + DAY, why: WakeWhy::Date, by_mail: false });
    vec![
        ("asked", Trigger::Asked { chat: "c2".into(), call: "t2".into() }),
        ("queued", Trigger::Queued { outbox: Some(9), until: NOW + 300 }),
        ("declined", Trigger::Declined),
        ("sent", Trigger::Sent),
        ("sendFailed", Trigger::SendFailed { why: "550 no such user".into() }),
        ("sendCancelled", Trigger::SendCancelled),
        ("withdrawn", Trigger::Withdrawn),
        ("delivered", Trigger::Delivered { every_recipient: true }),
        ("deliveredSome", Trigger::Delivered { every_recipient: false }),
        ("deliveryFailed", Trigger::DeliveryFailed { why: "5.1.1".into() }),
        ("delayed", Trigger::DeliveryDelayed),
        ("displayed", Trigger::Disposition { displayed: true }),
        ("deleted", Trigger::Disposition { displayed: false }),
        ("reply", Trigger::Reply { message: "<r1@client.example>".into(), key: None }),
        ("stranger", Trigger::Stranger { message: "<x1@elsewhere.example>".into() }),
        ("wakeDue", Trigger::WakeDue),
        ("wait", Trigger::Wait { wake, note: "chase on Monday".into() }),
        ("finish", Trigger::Finish { done: true, summary: "signed".into() }),
        ("fail", Trigger::Finish { done: false, summary: "they declined".into() }),
        ("escalate", Trigger::Escalate { why: "they asked for a call".into() }),
        ("wakeRan", Trigger::WakeRan { chat: "c3".into() }),
        ("wakeFailed", Trigger::WakeFailed { why: "the model didn't answer".into(), by_mail: false }),
        ("done", Trigger::Person(PersonAct::Done { summary: String::new() })),
        ("reopen", Trigger::Person(PersonAct::Reopen)),
        ("pause", Trigger::Person(PersonAct::Pause)),
        ("resume", Trigger::Person(PersonAct::Resume)),
        ("revoke", Trigger::Person(PersonAct::RevokeApproval)),
    ]
}

/// What mail says: never refused.
const MAIL: [&str; 8] = ["delivered", "deliveredSome", "deliveryFailed", "delayed", "displayed", "deleted", "reply", "stranger"];

/// What each trigger does to an agent's loop (running, its wake due, no approval) in each state
/// that it changes: the state after it and whether the agent wakes. Mail that isn't listed only
/// adds to the timeline; anything else that isn't listed is refused.
fn table(from: &str, trigger: &str) -> Option<(&'static str, bool)> {
    let open = !matches!(from, "done" | "failed");
    Some(match (from, trigger) {
        ("drafting" | "replied" | "sent" | "delivered" | "read" | "waiting", "asked") => ("awaitingApproval", false),
        ("drafting" | "replied" | "sent" | "delivered" | "read" | "waiting" | "awaitingApproval", "queued") => ("sending", false),
        ("awaitingApproval", "declined") => ("drafting", true),
        ("sending", "sent") => ("sent", false),
        ("sending", "sendFailed" | "sendCancelled") => ("escalated", false),
        ("sending", "withdrawn") => ("replied", true),
        ("sent", "delivered") => ("delivered", false),
        (_, "deliveryFailed") if open => ("escalated", true),
        ("sent" | "delivered", "displayed") => ("read", false),
        ("sent" | "delivered" | "read" | "waiting", "reply") => ("replied", true),
        (_, "stranger") if open => ("escalated", false),
        ("sent" | "delivered" | "read" | "waiting", "wakeDue") => ("drafting", true),
        ("sending", "wait") => ("sending", false),
        ("drafting" | "sent" | "delivered" | "read" | "replied" | "waiting", "wait") => ("waiting", false),
        ("drafting" | "sent" | "delivered" | "read" | "replied" | "waiting", "finish") => ("done", false),
        ("drafting" | "sent" | "delivered" | "read" | "replied" | "waiting", "fail") => ("failed", false),
        (_, "escalate") if open && from != "awaitingApproval" => ("escalated", false),
        (_, "wakeRan") if open => (state_name(from), false),
        ("sending" | "awaitingApproval", "wakeFailed") => (state_name(from), false),
        (_, "wakeFailed") if open => ("escalated", false),
        (_, "done") if open && from != "sending" => ("done", false),
        ("done" | "failed" | "escalated", "reopen") => ("drafting", true),
        (_, "pause") if open => (state_name(from), false),
        _ => return None,
    })
}

fn state_name(name: &str) -> &'static str {
    states().iter().map(LoopState::name).find(|n| *n == name).unwrap_or("?")
}

#[test]
fn every_state_meets_every_trigger_as_the_table_says() {
    for from in states() {
        for (name, trigger) in triggers() {
            let item = LoopItem { state: from.clone(), wake: Some(Wake { at: NOW - 1, why: WakeWhy::Date, by_mail: false }), ..agent_loop() };
            let got = next(&item, trigger, NOW);
            let what = format!("{} + {name}", from.name());
            match (table(from.name(), name), got) {
                (Some((to, wake)), Ok(step)) => {
                    assert_eq!(step.item.state.name(), to, "{what}");
                    assert_eq!(step.wake_agent, wake, "{what}: wakes");
                    assert_eq!(step.item.updated, NOW, "{what}: changed now");
                }
                (None, Ok(step)) => {
                    assert!(MAIL.contains(&name), "{what} should be refused, went to {}", step.item.state.name());
                    assert_eq!(step.item.state, from, "{what}: only noted");
                    assert!(!step.wake_agent, "{what}: no wake");
                    assert_eq!(step.item.timeline.len(), item.timeline.len() + 1, "{what}: noted");
                }
                (Some(_), Err(e)) => panic!("{what} refused: {e}"),
                (None, Err(_)) => assert!(!MAIL.contains(&name), "{what}: mail is never refused"),
            }
        }
    }
}

/// What's refused says why: closed, held, paused, not due, already so.
#[test]
fn refusals_say_why() {
    let at = |state: LoopState| LoopItem { state, ..agent_loop() };
    let done = at(LoopState::Done { summary: String::new() });
    assert_eq!(next(&done, Trigger::Sent, NOW), Err(Refused::Closed));
    assert_eq!(next(&done, Trigger::Person(PersonAct::Pause), NOW), Err(Refused::Closed));
    let sending = at(LoopState::Sending { outbox: None, until: NOW });
    assert_eq!(next(&sending, Trigger::Finish { done: true, summary: String::new() }, NOW), Err(Refused::Held));
    assert_eq!(next(&sending, Trigger::Person(PersonAct::Done { summary: String::new() }), NOW), Err(Refused::Held));
    assert_eq!(next(&at(LoopState::Sent), Trigger::Sent, NOW), Err(Refused::NotWhile("sent")));
    let waiting = at(LoopState::Waiting);
    assert_eq!(next(&waiting, Trigger::WakeDue, NOW), Err(Refused::NotDue), "no wake time");
    let later = LoopItem { wake: Some(Wake { at: NOW + 1, why: WakeWhy::Date, by_mail: false }), ..waiting.clone() };
    assert_eq!(next(&later, Trigger::WakeDue, NOW), Err(Refused::NotDue));
    assert_eq!(next(&waiting, Trigger::Person(PersonAct::Resume), NOW), Err(Refused::Already("running")));
    assert_eq!(next(&waiting, Trigger::Person(PersonAct::RevokeApproval), NOW), Err(Refused::Already("without an approval")));
    let paused = LoopItem { paused: true, ..at(LoopState::Drafting) };
    assert_eq!(next(&paused, Trigger::Person(PersonAct::Pause), NOW), Err(Refused::Already("paused")));
    for t in [Trigger::Asked { chat: "c".into(), call: "t".into() }, Trigger::Queued { outbox: None, until: NOW }, Trigger::WakeDue] {
        assert_eq!(next(&paused, t, NOW), Err(Refused::Paused));
    }
}

/// Paused, a loop still records what mail says but never wakes the agent; resumed with
/// something to do, it does.
#[test]
fn a_paused_loop_never_wakes_the_agent() {
    let paused = LoopItem { state: LoopState::Waiting, paused: true, ..agent_loop() };
    let replied = next(&paused, Trigger::Reply { message: "<r1@client.example>".into(), key: None }, NOW).unwrap();
    assert_eq!((replied.item.state.clone(), replied.wake_agent), (LoopState::Replied, false));
    let failed = next(&paused, Trigger::DeliveryFailed { why: "5.1.1".into() }, NOW).unwrap();
    assert!(!failed.wake_agent && failed.item.state.name() == "escalated");
    let resumed = next(&replied.item, Trigger::Person(PersonAct::Resume), NOW + 5).unwrap();
    assert!(resumed.wake_agent && !resumed.item.paused, "the reply is worked on now");
    let quiet = next(&paused, Trigger::Person(PersonAct::Resume), NOW).unwrap();
    assert!(!quiet.wake_agent, "waiting, there's nothing to do");
}

/// One the person tracks alone never wakes the agent: its deadline passing asks them, and
/// reopened it waits again.
#[test]
fn a_loop_the_person_tracks_never_wakes_the_agent() {
    let due = Some(Wake { at: NOW - 1, why: WakeWhy::NoReplyBy, by_mail: false });
    let tracked = LoopItem { wake: due, ..person_loop() };
    assert_eq!(tracked.state, LoopState::Waiting, "it starts waiting");
    let late = next(&tracked, Trigger::WakeDue, NOW).unwrap();
    assert_eq!(late.item.state, LoopState::Escalated { why: "no reply by the deadline".into() });
    assert!(!late.wake_agent && late.item.wake.is_none());
    let replied = next(&tracked, Trigger::Reply { message: "<r1@client.example>".into(), key: None }, NOW).unwrap();
    assert_eq!((replied.item.state, replied.wake_agent), (LoopState::Replied, false));
    let reopened = next(&late.item, Trigger::Person(PersonAct::Reopen), NOW).unwrap();
    assert_eq!((reopened.item.state, reopened.wake_agent), (LoopState::Waiting, false));
}

/// A failed wake asks the person and is tried again an hour later, then two; the third in a
/// row leaves it with the person whatever comes, until they reopen it.
#[test]
fn failed_wakes_retry_twice_then_wait_for_the_person() {
    let fail = || Trigger::WakeFailed { why: "budget spent".into(), by_mail: false };
    let first = next(&LoopItem { state: LoopState::Replied, ..agent_loop() }, fail(), NOW).unwrap().item;
    assert_eq!((first.failed_wakes, first.wake), (1, Some(Wake { at: NOW + 3_600, why: WakeWhy::Retry, by_mail: false })));
    assert_eq!(first.state.name(), "escalated");
    assert_eq!(next(&first, Trigger::WakeDue, NOW + 60), Err(Refused::NotDue));
    let retried = next(&first, Trigger::WakeDue, NOW + 3_600).unwrap();
    assert_eq!((retried.item.state.clone(), retried.wake_agent), (LoopState::Drafting, true));
    let second = next(&retried.item, fail(), NOW + 3_700).unwrap().item;
    assert_eq!((second.failed_wakes, second.wake.map(|w| w.at)), (2, Some(NOW + 3_700 + 7_200)));
    let by_reply = next(&second, Trigger::Reply { message: "<r2@client.example>".into(), key: None }, NOW + 3_800).unwrap();
    assert_eq!((by_reply.item.state.clone(), by_reply.wake_agent), (LoopState::Replied, true), "a reply tries again too");
    let third = next(&by_reply.item, fail(), NOW + 3_900).unwrap().item;
    assert_eq!((third.failed_wakes, third.wake), (3, None));
    assert!(matches!(&third.state, LoopState::Escalated { why } if why.starts_with("3 wakes failed in a row")));
    let stays = next(&third, Trigger::Reply { message: "<r3@client.example>".into(), key: None }, NOW + 4_000).unwrap();
    assert_eq!((stays.item.state.name(), stays.wake_agent), ("escalated", false), "the person acts now");
    let reopened = next(&third, Trigger::Person(PersonAct::Reopen), NOW + 4_100).unwrap().item;
    assert_eq!((reopened.failed_wakes, reopened.state), (0, LoopState::Drafting));
    let ran = next(&second, Trigger::WakeRan { chat: "c9".into() }, NOW).unwrap().item;
    assert_eq!((ran.failed_wakes, ran.chats.last().map(String::as_str)), (0, Some("c9")));
}

/// A wake incoming mail began that fails is tried again as begun by mail: the retry carries on
/// the mail's work, so Always allow and the scripts' web stay off for it too. A loop file from
/// before says nothing of it: not by mail.
#[test]
fn a_mail_begun_wake_is_retried_as_begun_by_mail() {
    let failed = next(&LoopItem { state: LoopState::Replied, ..agent_loop() }, Trigger::WakeFailed { why: "busy".into(), by_mail: true }, NOW);
    let wake = failed.unwrap().item.wake.unwrap();
    assert_eq!((wake.why, wake.by_mail), (WakeWhy::Retry, true));
    assert_eq!(serde_json::to_value(wake).unwrap()["byMail"], serde_json::json!(true));
    let old: Wake = serde_json::from_value(serde_json::json!({"at": NOW, "why": "retry"})).unwrap();
    assert!(!old.by_mail);
    assert!(WakeCause::Retry { by_mail: true }.by_mail() && WakeCause::Restarted { by_mail: true }.by_mail());
    assert!(!WakeCause::Retry { by_mail: false }.by_mail());
}

/// Held, approved or not, a send clears the wake; approved, the timeline says so; the agent's
/// wait sets it.
#[test]
fn sending_and_waiting_keep_the_wake_and_timeline_right() {
    let asked = LoopItem { state: LoopState::AwaitingApproval { chat: "c1".into(), call: "t1".into() }, ..agent_loop() };
    let held = next(
        &LoopItem { wake: Some(Wake { at: NOW, why: WakeWhy::Date, by_mail: false }), ..asked },
        Trigger::Queued { outbox: Some(7), until: NOW + 300 },
        NOW,
    )
    .unwrap()
    .item;
    assert_eq!(held.state, LoopState::Sending { outbox: Some(7), until: NOW + 300 });
    assert!(held.wake.is_none());
    let kinds: Vec<EventKind> = held.timeline.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EventKind::Created, EventKind::Approved, EventKind::Queued]);
    let wake = Some(Wake { at: NOW + 3 * DAY, why: WakeWhy::NoReplyBy, by_mail: false });
    let waits = next(&LoopItem { state: LoopState::Sent, ..agent_loop() }, Trigger::Wait { wake, note: "chase Thursday".into() }, NOW).unwrap().item;
    assert_eq!((waits.state.clone(), waits.wake), (LoopState::Waiting, wake));
    assert_eq!(waits.timeline.last().map(|e| e.text.as_str()), Some("chase Thursday"));
    let revoked = next(&LoopItem { approval: Some(approval()), ..waits }, Trigger::Person(PersonAct::RevokeApproval), NOW).unwrap().item;
    assert!(revoked.approval.is_none());
}

/// The timeline keeps the newest [`TIMELINE_MOST`], each cut to its length; the loop given is
/// never changed.
#[test]
fn the_timeline_keeps_its_newest_entries() {
    let mut item = LoopItem { state: LoopState::Sent, ..agent_loop() };
    let before = item.clone();
    next(&item, Trigger::DeliveryDelayed, NOW).unwrap();
    assert_eq!(item, before, "pure");
    for i in 0..TIMELINE_MOST + 50 {
        item = next(&item, Trigger::DeliveryDelayed, NOW + i as i64).unwrap().item;
    }
    assert_eq!(item.timeline.len(), TIMELINE_MOST);
    assert_eq!(item.timeline.last().map(|e| e.at), Some(NOW + (TIMELINE_MOST + 49) as i64));
    let long = next(&item, Trigger::Escalate { why: "x".repeat(5_000) }, NOW).unwrap().item;
    assert_eq!(long.timeline.last().map(|e| e.text.chars().count()), Some(EVENT_TEXT_MOST));
}

/// Paused while its message is held, a loop still records what became of the message: it
/// went, the server refused it, or the person cancelled it. Otherwise it would stay sending,
/// which nothing but the send's outcome moves on.
#[test]
fn a_paused_loop_records_what_became_of_its_held_message() {
    let held = LoopItem { state: LoopState::Sending { outbox: Some(4), until: NOW + 300 }, paused: true, ..agent_loop() };
    let sent = next(&held, Trigger::Sent, NOW + 300).unwrap();
    assert_eq!((sent.item.state.clone(), sent.wake_agent, sent.item.paused), (LoopState::Sent, false, true));
    let refused = next(&held, Trigger::SendFailed { why: "550 no such user".into() }, NOW + 300).unwrap();
    assert_eq!((refused.item.state.name(), refused.wake_agent), ("escalated", false));
    let cancelled = next(&held, Trigger::SendCancelled, NOW + 10).unwrap();
    assert_eq!((cancelled.item.state.name(), cancelled.wake_agent), ("escalated", false));
}

/// Wherever the gate lets the agent's message go without asking, the loop takes it as held; and
/// wherever the gate asks the person for a reason other than the loop's state, the loop takes
/// the question. A send the gate allowed can't then leave the loop behind.
#[test]
fn the_state_machine_takes_what_the_gate_decides() {
    let out = Outgoing {
        account: "studio".into(),
        from: "sam@studio.example".into(),
        to: vec!["dana@client.example".into()],
        in_reply_to: Some("<m1@client.example>".into()),
        ..Outgoing::default()
    };
    let used = Used::default();
    let cx = Context { now: NOW, limits: Limits::default(), used: &used, sending_paused: false, send_checks: &[], run: Run::default() };
    for state in states() {
        for approval in [Some(approval()), None] {
            let item = LoopItem { state: state.clone(), approval, ..agent_loop() };
            let what = format!("{} (approved: {})", state.name(), item.approval.is_some());
            match gate(&item, &out, &cx) {
                Verdict::Send => {
                    let held = next(&item, Trigger::Queued { outbox: Some(1), until: NOW + 300 }, NOW);
                    assert!(held.is_ok_and(|s| s.item.state.name() == "sending"), "{what}: held");
                }
                Verdict::Ask(Why::Closed | Why::Busy) => {}
                Verdict::Ask(why) => {
                    let asked = next(&item, Trigger::Asked { chat: "c2".into(), call: "t2".into() }, NOW);
                    assert!(asked.is_ok_and(|s| s.item.state.name() == "awaitingApproval"), "{what}: asked ({why:?})");
                }
            }
        }
    }
}

/// Once a loop asks the person for another reason (someone else wrote in the conversation, a
/// report said it wasn't delivered, the agent asked, the server refused the send), a failed
/// wake's retry stops: neither its time nor a reply wakes the agent past what the person was
/// asked.
#[test]
fn another_escalation_stops_a_failed_wakes_retry() {
    let failed =
        next(&LoopItem { state: LoopState::Replied, ..agent_loop() }, Trigger::WakeFailed { why: "budget spent".into(), by_mail: false }, NOW)
            .unwrap()
            .item;
    assert_eq!(failed.wake.map(|w| w.why), Some(WakeWhy::Retry));
    let stranger = next(&failed, Trigger::Stranger { message: "<x1@elsewhere.example>".into() }, NOW + 60).unwrap().item;
    let undelivered = next(&failed, Trigger::DeliveryFailed { why: "5.1.1".into() }, NOW + 60).unwrap().item;
    for (what, escalated) in [("someone else wrote", stranger), ("not delivered", undelivered)] {
        assert!(matches!(&escalated.state, LoopState::Escalated { why } if why.starts_with(what)), "{what}");
        assert_eq!((escalated.wake, escalated.failed_wakes), (None, 0), "{what}: no retry");
        assert_eq!(next(&escalated, Trigger::WakeDue, NOW + 2 * 3_600), Err(Refused::NotWhile("escalated")), "{what}: its time");
        let reply = next(&escalated, Trigger::Reply { message: "<r1@client.example>".into(), key: None }, NOW + 120).unwrap();
        assert_eq!((reply.item.state.name(), reply.wake_agent), ("escalated", false), "{what}: a reply");
    }
    // A date the agent chose stays: only a retry goes.
    let dated = LoopItem { state: LoopState::Waiting, wake: Some(Wake { at: NOW + DAY, why: WakeWhy::Date, by_mail: false }), ..agent_loop() };
    let asked = next(&dated, Trigger::Stranger { message: "<x2@elsewhere.example>".into() }, NOW).unwrap().item;
    assert_eq!(asked.wake.map(|w| w.why), Some(WakeWhy::Date));
}

/// A run that held a message, then failed (its model's next answer, the budget), leaves the
/// loop sending: the message still goes, and is recorded when it does, and no retry drafts
/// another meanwhile. One that asked the person leaves the question with them.
#[test]
fn a_wake_failing_after_its_send_was_held_keeps_the_send() {
    let held = LoopItem { state: LoopState::Sending { outbox: Some(4), until: NOW + 300 }, ..agent_loop() };
    let failed = next(&held, Trigger::WakeFailed { why: "the model didn't answer".into(), by_mail: false }, NOW + 10).unwrap();
    assert_eq!((&failed.item.state, failed.item.wake, failed.wake_agent), (&held.state, None, false));
    assert_eq!(failed.item.timeline.last().map(|e| e.kind), Some(EventKind::WakeFailed));
    let went = next(&failed.item, Trigger::Sent, NOW + 300).unwrap().item;
    assert_eq!(went.state, LoopState::Sent, "its going is recorded");
    let asked = LoopItem { state: LoopState::AwaitingApproval { chat: "c1".into(), call: "t1".into() }, ..agent_loop() };
    let failed = next(&asked, Trigger::WakeFailed { why: "budget spent".into(), by_mail: false }, NOW).unwrap().item;
    assert_eq!((&failed.state, failed.wake), (&asked.state, None));
    assert!(next(&failed, Trigger::Queued { outbox: Some(5), until: NOW + 300 }, NOW + 60).is_ok(), "the person can still approve it");
}

/// A reply from someone it waits on, come while its message is held in the Outbox or waits for
/// the person, isn't left until the next deadline: it's kept, and once the message has gone,
/// been declined or been taken back, the loop is replied to and the agent woken for it.
#[test]
fn a_reply_while_its_message_is_held_is_worked_on_once_settled() {
    let reply = |n: u32| Trigger::Reply { message: format!("<r{n}@client.example>"), key: Some(format!("studio:7:{n}:INBOX")) };
    let held = LoopItem { state: LoopState::Sending { outbox: Some(4), until: NOW + 300 }, ..agent_loop() };
    let noted = next(&held, reply(1), NOW + 60).unwrap();
    assert_eq!((&noted.item.state, noted.wake_agent), (&held.state, false), "the held message stays held");
    assert_eq!(noted.item.replies_waiting, ["studio:7:1:INBOX"]);
    let again = next(&noted.item, reply(1), NOW + 61).unwrap().item;
    assert_eq!(again.replies_waiting.len(), 1, "the same reply once");

    let went = next(&noted.item, Trigger::Sent, NOW + 300).unwrap();
    assert_eq!((went.item.state.clone(), went.wake_agent), (LoopState::Replied, true), "woken right after it went");
    assert!(went.item.replies_waiting.is_empty());
    let back = next(&noted.item, Trigger::Withdrawn, NOW + 120).unwrap();
    assert_eq!((back.item.state.clone(), back.wake_agent), (LoopState::Replied, true));
    assert_eq!(back.item.timeline.last().map(|e| (e.kind, e.text.as_str())), Some((EventKind::Cancelled, WITHDRAWN)));
    // Cancelled by the person, it waits for them; reopened, the reply is worked on.
    let cancelled = next(&noted.item, Trigger::SendCancelled, NOW + 120).unwrap().item;
    assert_eq!(cancelled.replies_waiting.len(), 1);
    let reopened = next(&cancelled, Trigger::Person(PersonAct::Reopen), NOW + 180).unwrap();
    assert_eq!((reopened.item.state, reopened.wake_agent), (LoopState::Replied, true));

    let asked = LoopItem { state: LoopState::AwaitingApproval { chat: "c1".into(), call: "t1".into() }, ..agent_loop() };
    let noted = next(&asked, reply(2), NOW).unwrap().item;
    assert_eq!(noted.state, asked.state, "the person still decides");
    let declined = next(&noted, Trigger::Declined, NOW + 60).unwrap();
    assert_eq!((declined.item.state, declined.wake_agent), (LoopState::Replied, true));
    let approved = next(&noted, Trigger::Queued { outbox: Some(5), until: NOW + 300 }, NOW + 60).unwrap().item;
    let went = next(&approved, Trigger::Sent, NOW + 300).unwrap();
    assert_eq!((went.item.state, went.wake_agent), (LoopState::Replied, true));
    // Kept with no key, its Message-ID is.
    let bare = next(&held, Trigger::Reply { message: "<r3@client.example>".into(), key: None }, NOW).unwrap().item;
    assert_eq!(bare.replies_waiting, ["<r3@client.example>"]);
}

/// With its message held, the agent may say when to wake if no reply comes: the loop stays
/// sending, and the wake waits through the send; once it went, the time coming wakes it.
#[test]
fn the_agent_waits_with_its_message_held() {
    let held = LoopItem { state: LoopState::Sending { outbox: Some(4), until: NOW + 300 }, ..agent_loop() };
    let wake = Some(Wake { at: NOW + 3 * DAY, why: WakeWhy::NoReplyBy, by_mail: false });
    let waits = next(&held, Trigger::Wait { wake, note: "chase on Friday".into() }, NOW).unwrap().item;
    assert_eq!((&waits.state, waits.wake), (&held.state, wake));
    let sent = next(&waits, Trigger::Sent, NOW + 300).unwrap().item;
    assert_eq!((sent.state.clone(), sent.wake), (LoopState::Sent, wake));
    assert_eq!(next(&sent, Trigger::WakeDue, NOW + DAY), Err(Refused::NotDue));
    let due = next(&sent, Trigger::WakeDue, NOW + 3 * DAY).unwrap();
    assert_eq!((due.item.state, due.wake_agent), (LoopState::Drafting, true));
}
