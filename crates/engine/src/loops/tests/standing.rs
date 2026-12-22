//! What a loop's cards say before and after the click (fork issues 186 and 189): when a message
//! approved now would leave the Outbox, as the hold AI settings give and work hours move it;
//! what's known of a sent message's delivery (unknown without a report); and the loop and the
//! commitments of the conversation a message is in.

use serde_json::json;

use super::sending::{DANA, M1, dana_loop, studio};
use super::*;
use crate::CmdError;
use crate::tests::NOW;
use mailcraft_model::MessageKey;

/// The hold is the person's to set, 1 to 60 minutes (5 unless chosen), and the release time a
/// card says before the click follows it; a chaser's moves on into work hours, and says so.
#[test]
fn the_hold_setting_moves_the_release_time_a_card_shows() {
    let (mut s, account) = studio("loops-hold-setting");
    assert_eq!(s.loop_start_release(), Release { at: NOW + 5 * 60, work_hours: false }, "five minutes unless chosen");
    for bad in [json!(0), json!(61), json!("soon"), json!(-5)] {
        assert!(matches!(s.run("options.agentSendHold", &json!({"minutes": bad})), Err(CmdError::Params(_))), "{bad}");
    }
    assert_eq!(s.loop_start_release().at, NOW + 5 * 60, "refused, as it was");
    assert_eq!(s.run("options.agentSendHold", &json!({"minutes": 20})).unwrap()["minutes"], 20);
    assert_eq!(s.loop_start_release(), Release { at: NOW + 20 * 60, work_hours: false });
    // An answer to a reply goes after the hold alone; said before, and held until then.
    let l = dana_loop(1, &account, true);
    s.loop_add(l.clone()).unwrap();
    assert_eq!(s.loop_release(&l), Release { at: NOW + 20 * 60, work_hours: false });
    let sent = s.loop_send(&super::sending::says(&l, "Thanks"), &super::sending::asker()).unwrap();
    assert!(matches!(sent, LoopSent::Held { until, .. } if until == NOW + 20 * 60), "{sent:?}");
    // A chaser asked on a Saturday waits for Monday 08:00, whatever the hold.
    let saturday = NOW + 3 * DAY - 2 * 3_600;
    let monday = NOW + 5 * DAY - 4 * 3_600;
    s.set_clock(saturday, 0);
    let first = LoopSend { message_id: "s1@studio.example".into(), at: NOW - DAY, ..LoopSend::default() };
    let chaser = LoopItem { state: LoopState::Drafting, sends: vec![first], ..dana_loop(2, &account, true) };
    assert_eq!(s.loop_release(&chaser), Release { at: monday, work_hours: true });
}

/// A message that left the Outbox is sent, and nothing more is known: lists say its delivery is
/// unknown until a report says otherwise. Held, it hasn't gone at all.
#[test]
fn delivery_is_unknown_without_evidence() {
    let (mut s, account) = studio("loops-delivery-unknown");
    let id = contract_loop(&mut s, &account, LoopState::Sent);
    let listed = |s: &mut crate::Session| s.run("loop.list", &json!({})).unwrap()["loops"][0].clone();
    assert_eq!((listed(&mut s)["state"].clone(), listed(&mut s)["delivery"].clone()), (json!("sent"), json!("unknown")));
    assert_eq!(s.loop_item(&id).unwrap().delivery(), DeliveryKnown::Unknown);
    s.loop_update(&id, |l| l.state = LoopState::Sending { outbox: Some(42), until: TODAY + 300 }).unwrap();
    assert_eq!(listed(&mut s)["delivery"], "notSent", "held: nothing has gone");
    // Dana's server reported; Lee's said nothing.
    s.loop_update(&id, |l| {
        l.state = LoopState::Sent;
        l.sends[0].recipients[0].delivery = Delivery::Delivered;
    })
    .unwrap();
    assert_eq!(listed(&mut s)["delivery"], "unknown", "one report isn't everyone's");
    s.loop_update(&id, |l| l.sends[0].recipients[1].delivery = Delivery::Delivered).unwrap();
    assert_eq!(listed(&mut s)["delivery"], "delivered");
    // A loop that has sent nothing says nothing of delivery.
    let (mut s, account) = studio("loops-delivery-none");
    s.loop_add(dana_loop(1, &account, true)).unwrap();
    assert!(listed(&mut s).get("delivery").is_none());
}

/// Where a conversation's mail is read, the loop that follows it and the commitments found in it
/// are at hand: the open loop, or one closed in the last week; commitments no loop chases yet.
/// Another account's, or another conversation's, aren't.
#[test]
fn the_loop_and_commitments_of_a_conversation_are_found_by_its_message() {
    let (mut s, account) = studio("loops-on-thread");
    let key = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid: 1 };
    assert!(s.loop_on_thread(&key).is_empty(), "nothing follows it yet");
    let l = dana_loop(1, &account, true);
    s.loop_add(l.clone()).unwrap();
    assert_eq!(s.loop_on_thread(&key).item.map(|i| i.id), Some(l.id.clone()));
    let unknown = MessageKey { uid: 99, ..key.clone() };
    assert!(s.loop_on_thread(&unknown).is_empty(), "a message not here");
    let owed = Commitment {
        id: "k0000000001".into(),
        account: account.clone(),
        who: Owes::Them,
        what: "Return the signed contract".into(),
        people: vec![DANA.into()],
        message_id: M1.into(),
        root_id: M1.into(),
        key: key.to_id(),
        ..Commitment::default()
    };
    let elsewhere = Commitment {
        id: "k0000000002".into(),
        message_id: "<other@client.example>".into(),
        root_id: "<other@client.example>".into(),
        ..owed.clone()
    };
    s.commitment_keep_for_tests(owed.clone()).unwrap();
    s.commitment_keep_for_tests(elsewhere).unwrap();
    let here = s.loop_on_thread(&key);
    assert_eq!(here.commitments.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["k0000000001"]);
    // Chased, it's the loop's: not offered again.
    s.run("commitment.chase", &json!({"commitment": "k0000000001"})).unwrap();
    assert!(s.loop_on_thread(&key).commitments.is_empty());
    // Done, the loop still shows for a week (to reopen), then no longer.
    s.run("loop.done", &json!({"loop": l.id})).unwrap();
    assert!(s.loop_on_thread(&key).item.is_some_and(|i| i.state.closed()));
    s.set_clock(NOW + 8 * DAY, 0);
    assert!(s.loop_on_thread(&key).item.is_none());
}

/// From where its mail is read, a loop is shown in Open loops (`loop.show`): the view opens,
/// and the window is told once which card to bring into sight. A loop that isn't kept is
/// refused, and nothing is opened.
#[test]
fn a_loop_is_shown_in_open_loops_from_its_conversation() {
    let (mut s, account) = studio("loops-show");
    let l = dana_loop(1, &account, true);
    s.loop_add(l.clone()).unwrap();
    assert!(matches!(s.run("loop.show", &json!({"loop": "l00000000ff"})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("loop.show", &json!({})), Err(CmdError::Params(_))));
    assert_ne!(s.view, crate::View::Loops);
    assert_eq!(s.take_loop_shown(), None);
    assert_eq!(s.run("loop.show", &json!({"loop": l.id})).unwrap()["loop"], json!(l.id));
    assert_eq!(s.view, crate::View::Loops);
    assert_eq!(s.take_loop_shown(), Some(l.id));
    assert_eq!(s.take_loop_shown(), None, "told once");
}
