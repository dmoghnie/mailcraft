//! Where a loop stands for the person, from its record alone: who acts next, what's known of
//! its last message's delivery (unknown with no report: never taken as arrived), and the
//! revision an approval is bound to.

use super::*;

/// A send to Dana and Lee, with what the reports said of each.
fn send(dana: Delivery, lee: Delivery) -> LoopSend {
    let rcpt = |addr: &str, delivery| RcptState { addr: addr.into(), delivery, ..RcptState::default() };
    LoopSend {
        message_id: "<m2@studio.example>".into(),
        at: NOW,
        recipients: vec![rcpt("dana@client.example", dana), rcpt("lee@client.example", lee)],
        ..LoopSend::default()
    }
}

/// A message that left the Outbox with no report since isn't delivered, as far as anyone knows:
/// its delivery is unknown. Only a report says more; held, nothing has gone at all.
#[test]
fn delivery_is_unknown_without_a_report() {
    let nothing = agent_loop();
    assert_eq!(nothing.delivery(), DeliveryKnown::NotSent);
    let unknown = send(Delivery::Unknown, Delivery::Unknown);
    let held = LoopItem { state: LoopState::Sending { outbox: Some(1), until: NOW + 300 }, sends: vec![unknown.clone()], ..agent_loop() };
    assert_eq!(held.delivery(), DeliveryKnown::NotSent, "still in the Outbox");
    for state in [LoopState::Sent, LoopState::Waiting, LoopState::Replied] {
        let gone = LoopItem { state, sends: vec![unknown.clone()], ..agent_loop() };
        assert_eq!(gone.delivery(), DeliveryKnown::Unknown);
        assert!(!gone.delivery().evidenced() && gone.delivery().name() == "unknown");
    }
    // One recipient's report doesn't speak for the other.
    let half = LoopItem { state: LoopState::Sent, sends: vec![send(Delivery::Delivered, Delivery::Unknown)], ..agent_loop() };
    assert_eq!(half.delivery(), DeliveryKnown::Unknown);
    let mut silent = LoopItem { state: LoopState::Sent, sends: vec![unknown], ..agent_loop() };
    silent.noted(LoopEvent { at: NOW, kind: EventKind::NoReports, ..LoopEvent::default() });
    assert_eq!(silent.delivery(), DeliveryKnown::NoReports, "none will come: unknown for good");
    assert!(!silent.delivery().evidenced());
    let of = |dana, lee| LoopItem { state: LoopState::Sent, sends: vec![send(dana, lee)], ..agent_loop() }.delivery();
    assert_eq!(of(Delivery::Delivered, Delivery::Delivered), DeliveryKnown::Delivered);
    assert_eq!(of(Delivery::Delivered, Delivery::Relayed), DeliveryKnown::Relayed);
    assert_eq!(of(Delivery::Delivered, Delivery::Delayed), DeliveryKnown::Delayed);
    let failed = Delivery::Failed { status: "5.1.1".into(), diag: "no such user".into() };
    assert_eq!(of(failed, Delivery::Delayed), DeliveryKnown::Failed);
    assert!(DeliveryKnown::Failed.evidenced() && DeliveryKnown::Delivered.evidenced());
}

/// Who a loop waits on: the person for what's theirs to decide, MailCraft's AI while it writes
/// or reads, the Outbox while a message is held, the other side once it's gone; nobody once
/// it's closed. One the person tracks alone never waits on the AI.
#[test]
fn who_acts_next_follows_the_loops_state() {
    let of = |state: LoopState| LoopItem { state, ..agent_loop() }.next_actor();
    assert_eq!(of(LoopState::Drafting), NextActor::Ai);
    assert_eq!(of(LoopState::Replied), NextActor::Ai);
    assert_eq!(of(LoopState::AwaitingApproval { chat: "c1".into(), call: "k1".into() }), NextActor::You);
    assert_eq!(of(LoopState::Escalated { why: "someone else wrote".into() }), NextActor::You);
    assert_eq!(of(LoopState::Sending { outbox: Some(1), until: NOW + 300 }), NextActor::Outbox);
    for state in [LoopState::Sent, LoopState::Delivered, LoopState::Read, LoopState::Waiting] {
        assert_eq!(of(state), NextActor::Them);
    }
    assert_eq!(of(LoopState::Done { summary: String::new() }), NextActor::Nobody);
    assert_eq!(of(LoopState::Failed { why: String::new() }), NextActor::Nobody);
    let paused = LoopItem { paused: true, state: LoopState::Waiting, ..agent_loop() };
    assert_eq!(paused.next_actor(), NextActor::You, "paused, it's theirs to resume");
    let held_paused = LoopItem { paused: true, state: LoopState::Sending { outbox: Some(1), until: NOW + 300 }, ..agent_loop() };
    assert_eq!(held_paused.next_actor(), NextActor::Outbox, "a held message goes, paused or not");
    assert_eq!(person_loop().next_actor(), NextActor::Them, "tracked, it waits for a reply");
    let answered = LoopItem { state: LoopState::Replied, ..person_loop() };
    assert_eq!(answered.next_actor(), NextActor::You, "no AI works on one the person tracks");
}

/// An approval is bound to the revision it was given for: anything the person would read
/// differently, and the proposal itself, makes another.
#[test]
fn a_messages_revision_changes_with_what_is_read() {
    let asked = Asked {
        to: vec!["dana@client.example".into()],
        cc: vec!["lee@client.example".into()],
        subject: "Contract".into(),
        body: "Could you sign it this week?".into(),
        why: "the first message of a conversation is always approved by the person".into(),
        files: vec!["contract.pdf".into()],
        checks: Vec::new(),
        bcc: Vec::new(),
        signature: "Sam".into(),
    };
    let was = asked.revision("k1");
    assert_eq!(was.len(), 16);
    assert_eq!(asked.clone().revision("k1"), was, "the same message, the same revision");
    let others = [
        Asked { to: vec!["boss@client.example".into()], ..asked.clone() },
        Asked { cc: Vec::new(), ..asked.clone() },
        // Whom it goes to, not only who's named: Lee moved from Cc to To.
        Asked { to: vec!["dana@client.example".into(), "lee@client.example".into()], cc: Vec::new(), ..asked.clone() },
        Asked { subject: "Contract, signed".into(), ..asked.clone() },
        Asked { body: "Could you sign it today?".into(), ..asked.clone() },
        Asked { files: Vec::new(), ..asked.clone() },
        Asked { checks: vec!["it says “attached” but nothing is attached".into()], ..asked.clone() },
        // A blind copy, and what's added under the text, are part of what goes.
        Asked { bcc: vec!["audit@studio.example".into()], ..asked.clone() },
        Asked { signature: "Sam\nStudio".into(), ..asked.clone() },
    ];
    for other in &others {
        assert_ne!(other.revision("k1"), was, "{other:?}");
    }
    assert_ne!(asked.revision("k2"), was, "another proposal");
    // Why it's asked isn't the message: said anew, the revision stands.
    assert_eq!(Asked { why: "the loop is paused".into(), ..asked.clone() }.revision("k1"), was);
    // Read back from a file, what the checks found is capped as the rest is.
    let many = Asked { checks: vec!["x".repeat(5_000); CHECKS_SHOWN_MOST + 5], ..asked }.sound();
    assert_eq!((many.checks.len(), many.checks[0].chars().count()), (CHECKS_SHOWN_MOST, 1_000));
    let long = Asked {
        signature: format!("  {}", "s".repeat(SIGNATURE_SHOWN_MOST + 50)),
        bcc: vec!["Audit@Studio.example".into(), "no".into()],
        ..Asked::default()
    }
    .sound();
    assert_eq!((long.signature.chars().count(), long.bcc), (SIGNATURE_SHOWN_MOST, vec!["audit@studio.example".to_string()]));
}
