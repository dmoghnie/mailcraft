//! The gate: a reply inside a thread approval goes without asking; anything new is asked
//! (owner decision 1), and so is a mail-woken run's that read other mail (owner decision 5).

use super::*;

/// The approved reply: from the approved address, to Dana and Lee, answering their message.
fn reply() -> Outgoing {
    Outgoing {
        account: "studio".into(),
        from: "Sam@Studio.example".into(),
        to: vec!["Dana@Client.example".into()],
        cc: vec!["lee@client.example".into()],
        in_reply_to: Some("<m1@client.example>".into()),
        ..Outgoing::default()
    }
}

fn approved(state: LoopState) -> LoopItem {
    LoopItem { state, approval: Some(approval()), ..agent_loop() }
}

/// The gate's answer with nothing used, nothing paused, no checks found, run by the person.
fn verdict(item: &LoopItem, out: &Outgoing) -> Verdict {
    verdict_in(item, out, &Used::default(), Run::default(), &[], false, NOW)
}

fn verdict_in(item: &LoopItem, out: &Outgoing, used: &Used, run: Run, checks: &[String], paused: bool, now: i64) -> Verdict {
    gate(item, out, &Context { now, limits: Limits::default(), used, sending_paused: paused, send_checks: checks, run })
}

fn asks(why: Why) -> Verdict {
    Verdict::Ask(why)
}

#[test]
fn an_approved_reply_goes_in_every_working_state() {
    for state in [LoopState::Drafting, LoopState::Replied, LoopState::Sent, LoopState::Delivered, LoopState::Read, LoopState::Waiting] {
        assert_eq!(verdict(&approved(state.clone()), &reply()), Verdict::Send, "{}", state.name());
    }
    let to_one = Outgoing { cc: Vec::new(), ..reply() };
    assert_eq!(verdict(&approved(LoopState::Replied), &to_one), Verdict::Send, "fewer than approved");
}

/// The first message of a conversation, and anything while the loop is closed, waits for the
/// person or has a message held, is asked.
#[test]
fn without_an_approval_or_while_busy_it_asks() {
    let first = Outgoing { in_reply_to: None, ..reply() };
    assert_eq!(verdict(&LoopItem { state: LoopState::Drafting, ..agent_loop() }, &first), asks(Why::NoApproval));
    assert_eq!(verdict(&LoopItem { state: LoopState::Replied, ..agent_loop() }, &reply()), asks(Why::NoApproval));
    for state in super::state::states() {
        let expected = match &state {
            LoopState::Done { .. } | LoopState::Failed { .. } => Some(Why::Closed),
            LoopState::AwaitingApproval { .. } | LoopState::Sending { .. } | LoopState::Escalated { .. } => Some(Why::Busy),
            _ => None,
        };
        if let Some(why) = expected {
            assert_eq!(verdict(&approved(state.clone()), &reply()), asks(why), "{}", state.name());
        }
    }
}

/// Each condition of the approval, broken alone, asks, and says which.
#[test]
fn anything_new_is_asked() {
    let item = approved(LoopState::Replied);
    let cases: Vec<(Outgoing, Why)> = vec![
        (Outgoing { account: "home".into(), ..reply() }, Why::OtherAccount),
        (Outgoing { from: "riley@studio.example".into(), ..reply() }, Why::OtherFrom),
        (Outgoing { from: "not an address".into(), ..reply() }, Why::OtherFrom),
        (Outgoing { in_reply_to: None, ..reply() }, Why::OtherThread),
        (Outgoing { in_reply_to: Some("<other@client.example>".into()), ..reply() }, Why::OtherThread),
        (Outgoing { in_reply_to: Some(" ".into()), ..reply() }, Why::OtherThread),
        (Outgoing { to: Vec::new(), cc: Vec::new(), ..reply() }, Why::NoRecipients),
        (
            Outgoing { cc: vec!["boss@client.example".into(), "lee@client.example".into()], ..reply() },
            Why::NewRecipients(vec!["boss@client.example".into()]),
        ),
        (
            Outgoing { to: vec!["dana@client.example, boss@client.example".into()], ..reply() },
            Why::NewRecipients(vec!["dana@client.example, boss@client.example".into()]),
        ),
        (Outgoing { bcc: vec!["dana@client.example".into()], ..reply() }, Why::Bcc),
        (Outgoing { attachments: 1, ..reply() }, Why::Attachments),
    ];
    for (out, why) in cases {
        assert_eq!(verdict(&item, &out), asks(why.clone()), "{why:?}");
    }
    let spent = LoopItem { approval: Some(ThreadApproval { sends_left: 0, ..approval() }), ..item.clone() };
    assert_eq!(verdict(&spent, &reply()), asks(Why::CountUsed));
    let expires = approval().expires_at;
    assert_eq!(verdict_in(&item, &reply(), &Used::default(), Run::default(), &[], false, expires), asks(Why::Expired));
    assert_eq!(verdict_in(&item, &reply(), &Used::default(), Run::default(), &[], false, expires - 1), Verdict::Send);
    let elsewhere = LoopItem { account: "home".into(), ..item.clone() };
    assert_eq!(verdict(&elsewhere, &Outgoing { account: "home".into(), ..reply() }), asks(Why::OtherAccount), "the approval's account");
}

/// The person's switches: the loop paused, or all of the agent's sending.
#[test]
fn paused_it_asks() {
    let item = approved(LoopState::Replied);
    assert_eq!(verdict(&LoopItem { paused: true, ..item.clone() }, &reply()), asks(Why::LoopPaused));
    assert_eq!(verdict_in(&item, &reply(), &Used::default(), Run::default(), &[], true, NOW), asks(Why::SendingPaused));
    let found = vec!["the subject is empty".to_string()];
    assert_eq!(verdict_in(&item, &reply(), &Used::default(), Run::default(), &found, false, NOW), asks(Why::Checks(found.clone())));
}

/// Owner decision 5: woken by mail, a run that read anything outside the conversation asks;
/// one that read only the conversation, or one the person started, doesn't.
#[test]
fn a_mail_woken_run_that_read_other_mail_asks() {
    let item = approved(LoopState::Replied);
    let a = approval();
    let inside = ["<m1@client.example>", "<m2@studio.example>"];
    let outside = ["<m1@client.example>", "<payroll@studio.example>"];
    assert!(!read_outside(inside, &a) && !read_outside([], &a));
    assert!(read_outside(outside, &a) && read_outside([""], &a), "a message with no Message-ID is outside");
    let run = |by_mail: bool, read: &[&str]| Run { started_by_mail: by_mail, read_outside_thread: read_outside(read.iter().copied(), &a) };
    let go = |r: Run| verdict_in(&item, &reply(), &Used::default(), r, &[], false, NOW);
    assert_eq!(go(run(true, &outside)), asks(Why::ReadOutsideThread));
    assert_eq!(go(run(true, &inside)), Verdict::Send);
    assert_eq!(go(run(false, &outside)), Verdict::Send, "a run the person or a date started");
}

/// The limits, counted from the agent's own sends across loops: 20 an hour and 100 a day from
/// an account, 3 a day to a recipient; the person's sends and older ones don't count.
#[test]
fn the_limits_count_the_agents_sends() {
    let send = |at: i64, by: SentBy, to: &str| LoopSend {
        at,
        by,
        recipients: vec![RcptState { addr: to.into(), ..RcptState::default() }],
        ..LoopSend::default()
    };
    let mine = LoopItem {
        sends: vec![
            send(NOW - 60, SentBy::Agent, "dana@client.example"),
            send(NOW - 2 * 3_600, SentBy::Agent, "dana@client.example"),
            send(NOW - 2 * DAY, SentBy::Agent, "dana@client.example"),
            send(NOW - 30, SentBy::Person, "dana@client.example"),
            send(NOW + 2 * DAY, SentBy::Agent, "dana@client.example"),
        ],
        ..agent_loop()
    };
    let other = LoopItem { account: "home".into(), sends: vec![send(NOW - 10, SentBy::Agent, "dana@client.example")], ..agent_loop() };
    let counted = used([&mine, &other], "studio", NOW);
    assert_eq!((counted.account_hour, counted.account_day), (1, 2));
    assert_eq!(counted.by_recipient.get("dana@client.example"), Some(&3), "any account's");
    let item = approved(LoopState::Replied);
    let with = |u: Used| verdict_in(&item, &reply(), &u, Run::default(), &[], false, NOW);
    assert_eq!(with(counted), asks(Why::RecipientDaily("dana@client.example".into())));
    assert_eq!(with(Used { account_hour: 20, ..Used::default() }), asks(Why::AccountHourly));
    assert_eq!(with(Used { account_day: 100, ..Used::default() }), asks(Why::AccountDaily));
    assert_eq!(with(Used { account_hour: 19, account_day: 99, ..Used::default() }), Verdict::Send);
    let hostile = LoopItem { sends: vec![send(i64::MIN, SentBy::Agent, "dana@client.example")], ..agent_loop() };
    assert_eq!(used([&hostile], "studio", i64::MAX).account_day, 0, "no overflow");
    let ahead = LoopItem { sends: vec![send(i64::MAX, SentBy::Agent, "dana@client.example")], ..agent_loop() };
    assert_eq!(used([&ahead], "studio", i64::MIN).account_day, 0, "no overflow ahead");
}

/// A send recorded for a time still to come counts now: one held in the Outbox until it goes,
/// or one from before the clock was set back. Otherwise the agent could hold any number at once
/// within the limits.
#[test]
fn held_sends_count_against_the_limits() {
    let held = |n: usize| LoopSend {
        at: NOW + 300,
        recipients: vec![RcptState { addr: format!("p{n}@client.example"), ..RcptState::default() }],
        ..LoopSend::default()
    };
    let item = LoopItem { sends: (0..20).map(held).collect(), ..agent_loop() };
    let counted = used([&item], "studio", NOW);
    assert_eq!((counted.account_hour, counted.account_day), (20, 20));
    let out = Outgoing {
        account: "studio".into(),
        from: "sam@studio.example".into(),
        to: vec!["dana@client.example".into()],
        in_reply_to: Some("<m1@client.example>".into()),
        ..Outgoing::default()
    };
    let replied = LoopItem { state: LoopState::Replied, approval: Some(approval()), ..agent_loop() };
    let cx = Context { now: NOW, limits: Limits::default(), used: &counted, sending_paused: false, send_checks: &[], run: Run::default() };
    assert_eq!(gate(&replied, &out, &cx), asks(Why::AccountHourly));
}

/// Every reason reads as a sentence the person and the agent can act on.
#[test]
fn every_why_is_said() {
    let all = [
        Why::Closed,
        Why::Busy,
        Why::NoApproval,
        Why::LoopPaused,
        Why::SendingPaused,
        Why::OtherAccount,
        Why::OtherFrom,
        Why::Expired,
        Why::CountUsed,
        Why::OtherThread,
        Why::NoRecipients,
        Why::NewRecipients(vec!["boss@client.example".into()]),
        Why::Bcc,
        Why::Attachments,
        Why::ReadOutsideThread,
        Why::Checks(vec!["no subject".into()]),
        Why::AccountHourly,
        Why::AccountDaily,
        Why::RecipientDaily("dana@client.example".into()),
    ];
    for why in all {
        let said = why.said();
        assert!(!said.is_empty() && said.chars().next().is_some_and(char::is_lowercase), "{said}");
    }
}

/// Owner decision 7: a notification may approve a reply inside the approved conversation to the
/// people approved, while the approval has follow-ups left and is in date; never one past its
/// count or its date, the first message, new recipients, another conversation, a paused loop,
/// what the checks before sending found, or a mail-woken run's that read other mail.
#[test]
fn a_notification_approves_only_a_reply_inside_the_approval() {
    let item = approved(LoopState::AwaitingApproval { chat: "c1".into(), call: "k1".into() });
    let inside = |item: &LoopItem, out: &Outgoing| inside_approval(item, out, Run::default(), &[], NOW);
    assert!(inside(&item, &reply()), "the approved reply");
    let spent = LoopItem { approval: Some(ThreadApproval { sends_left: 0, ..approval() }), ..item.clone() };
    assert!(!inside(&spent, &reply()), "its count used: no longer inside");
    let expired = LoopItem { approval: Some(ThreadApproval { expires_at: NOW, ..approval() }), ..item.clone() };
    assert!(!inside(&expired, &reply()), "its date passed: no longer inside");
    assert!(!inside(&LoopItem { approval: None, ..item.clone() }, &reply()), "the first message of a conversation");
    assert!(!inside(&LoopItem { paused: true, ..item.clone() }, &reply()), "paused");
    for state in super::state::states().into_iter().filter(LoopState::closed) {
        assert!(!inside(&LoopItem { state: state.clone(), ..item.clone() }, &reply()), "{}", state.name());
    }
    // No longer waiting on the person's approval: escalated (someone else wrote in the
    // conversation, a message wasn't delivered) it asks them, and holding one it can't send.
    for state in super::state::states().into_iter().filter(|s| !matches!(s, LoopState::AwaitingApproval { .. })) {
        assert!(!inside(&LoopItem { state: state.clone(), ..item.clone() }, &reply()), "{}", state.name());
    }
    for out in [
        Outgoing { cc: vec!["boss@client.example".into()], ..reply() },
        Outgoing { in_reply_to: None, ..reply() },
        Outgoing { in_reply_to: Some("<other@client.example>".into()), ..reply() },
        Outgoing { bcc: vec!["dana@client.example".into()], ..reply() },
        Outgoing { attachments: 1, ..reply() },
        Outgoing { from: "riley@studio.example".into(), ..reply() },
        Outgoing { to: Vec::new(), cc: Vec::new(), ..reply() },
    ] {
        assert!(!inside(&item, &out), "{out:?}");
    }
    assert!(!inside_approval(&item, &reply(), Run::default(), &["the subject is empty".to_string()], NOW), "a check found something");
    let read_other = Run { started_by_mail: true, read_outside_thread: true };
    assert!(!inside_approval(&item, &reply(), read_other, &[], NOW), "decision 5");
    assert!(
        inside_approval(&item, &reply(), Run { started_by_mail: true, read_outside_thread: false }, &[], NOW),
        "woken by mail, read only the conversation"
    );
}
