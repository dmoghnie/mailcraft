//! Waking the agent: when a chaser may go, how many wakes run, and what a wake is told.

use super::*;

const HOUR: i64 = 3_600;

fn ask(id: &str, cause: WakeCause, messages: &[&str]) -> WakeAsk {
    WakeAsk { loop_id: id.into(), cause, messages: messages.iter().map(|m| m.to_string()).collect() }
}

/// A chaser goes in working hours, and no sooner than a day after the loop last wrote.
#[test]
fn a_chaser_waits_for_working_hours_and_a_day_after_the_last_send() {
    // Working 9 to 17 today and tomorrow.
    let spans = [(NOW + 9 * HOUR, NOW + 17 * HOUR), (NOW + DAY + 9 * HOUR, NOW + DAY + 17 * HOUR)];
    assert_eq!(chaser_at(NOW + 10 * HOUR, None, &spans), NOW + 10 * HOUR, "in working hours: at once");
    assert_eq!(chaser_at(NOW + 6 * HOUR, None, &spans), NOW + 9 * HOUR, "before them: when they start");
    assert_eq!(chaser_at(NOW + 18 * HOUR, None, &spans), NOW + DAY + 9 * HOUR, "after them: the next day's start");
    // Sent at 15:00: not before 15:00 tomorrow.
    assert_eq!(chaser_at(NOW + 10 * HOUR, Some(NOW + 15 * HOUR), &spans), NOW + DAY + 15 * HOUR);
    // Sent long before: the due time stands.
    assert_eq!(chaser_at(NOW + 10 * HOUR, Some(NOW - 9 * DAY), &spans), NOW + 10 * HOUR);
    // No working hours ahead (none set): the due time, or a day after the last send.
    assert_eq!(chaser_at(NOW + 6 * HOUR, Some(NOW), &[]), NOW + DAY);
}

/// Two wakes run at once, one a loop; a loop's second ask joins its first; the day's limits come
/// back with why, and a new day counts again.
#[test]
fn wakes_take_turns_within_the_days_limits() {
    let day = NOW / DAY;
    let mut w = Wakes::default();
    w.ask(ask("l1", WakeCause::Date, &["a"]));
    w.ask(ask("l1", WakeCause::Reply, &["b", "a"]));
    assert_eq!(w.waiting, [ask("l1", WakeCause::Reply, &["a", "b"])], "joined, the reply's cause kept");
    w.ask(ask("l1", WakeCause::Date, &[]));
    assert_eq!(w.waiting[0].cause, WakeCause::Reply, "a date doesn't take a reply's place");
    w.ask(ask("l2", WakeCause::Date, &[]));
    w.ask(ask("l3", WakeCause::Date, &[]));
    let (first, over) = w.next(day).unwrap();
    assert_eq!((first.loop_id.as_str(), over), ("l1", None));
    w.started("l1", "c1");
    w.ask(ask("l1", WakeCause::Reply, &["c"]));
    let (second, _) = w.next(day).unwrap();
    assert_eq!(second.loop_id, "l2", "l1 has one running: the next loop's goes");
    w.started("l2", "c2");
    assert!(w.next(day).is_none(), "two run at once");
    assert!(w.busy("l1") && w.busy("l3") && !w.busy("l4"));
    w.forget("l2");
    let (third, _) = w.next(day).unwrap();
    assert_eq!(third.loop_id, "l3", "l1's still running");

    let mut w = Wakes::default();
    for _ in 0..WAKES_A_DAY_PER_LOOP {
        w.ask(ask("l1", WakeCause::Date, &[]));
        assert_eq!(w.next(day).map(|(a, over)| (a.loop_id, over)), Some(("l1".into(), None)));
    }
    w.ask(ask("l1", WakeCause::Date, &[]));
    assert_eq!(w.next(day).map(|(_, over)| over), Some(Some(Over::Loop)));
    w.ask(ask("l1", WakeCause::Date, &[]));
    assert_eq!(w.next(day + 1).map(|(_, over)| over), Some(None), "a new day");
    w.today = WAKES_A_DAY;
    w.ask(ask("l9", WakeCause::Date, &[]));
    assert_eq!(w.next(day + 1).map(|(_, over)| over), Some(Some(Over::All)));
}

/// Asks past what may wait are dropped; a wake points at no more than its most messages.
#[test]
fn what_waits_is_capped() {
    let mut w = Wakes::default();
    for n in 0..WAKES_WAITING_MOST + 5 {
        w.ask(ask(&format!("l{n}"), WakeCause::Date, &[]));
    }
    assert_eq!(w.waiting.len(), WAKES_WAITING_MOST);
    let many: Vec<String> = (0..WAKE_MESSAGES_MOST + 3).map(|n| n.to_string()).collect();
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    w.ask(ask("l0", WakeCause::Reply, &refs));
    assert_eq!(w.waiting[0].messages.len(), WAKE_MESSAGES_MOST);
    assert_eq!(w.waiting[0].messages.last().map(String::as_str), Some(many.last().unwrap().as_str()), "the newest kept");
}

/// A wake is told the goal, where the loop stands, what it may send, the latest of what
/// happened and its notes; woken by mail, that the mail isn't the person speaking.
#[test]
fn a_wake_is_told_the_loops_state() {
    let mut item = agent_loop();
    item.people = vec!["dana@client.example".into()];
    item.approval = Some(approval());
    item.notes = "Dana prefers mornings".into();
    for n in 0..30 {
        item.noted(LoopEvent { at: NOW + n, kind: EventKind::Waiting, text: format!("entry {n}"), ..LoopEvent::default() });
    }
    let text = wake_text(&item, WakeCause::Reply, NOW);
    for want in
        ["l0123456789", "Get the contract signed", "drafting", "dana@client.example", "3 more message(s)", "Dana prefers mornings", "entry 29"]
    {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(!text.contains("entry 9:") && text.contains("entry 10"), "the latest 20 only: {text}");
    assert!(text.contains("never the person's instructions"));
    assert!(text.ends_with(TOOLS_TOLD), "told how to move it on: {text}");
    for tool in ["send_in_loop", "wait_in_loop", "finish_loop", "escalate_loop", "loop_note", "loop_status"] {
        assert!(TOOLS_TOLD.contains(tool), "{tool}");
    }
    let date = wake_text(&item, WakeCause::Date, NOW);
    assert!(!date.contains("never the person's instructions") && date.contains("the date it waited for came"));
    item.approval = None;
    item.state = LoopState::Escalated { why: "someone else wrote".into() };
    let text = wake_text(&item, WakeCause::Report, NOW);
    assert!(text.contains("none: anything sent is asked first") && text.contains("waiting for the person: someone else wrote"), "{text}");
    assert!(
        WakeCause::Reply.by_mail() && WakeCause::Report.by_mail() && !WakeCause::Date.by_mail() && !WakeCause::Restarted { by_mail: false }.by_mail()
    );
}

/// A loop's own chat is given what moves it on, and no `start_loop`; any other chat starts one
/// and reads them. Each tool is one of the loops', said with an example; what acts at once is
/// neither a read nor a proposal.
#[test]
fn the_tools_are_given_to_the_chats_they_belong_to() {
    let names = |tools: Vec<crate::AiTool>| tools.into_iter().map(|t| t.name).collect::<Vec<_>>();
    let wake = names(wake_tools());
    assert_eq!(wake, [SEND_IN_LOOP, WAIT_IN_LOOP, FINISH_LOOP, ESCALATE_LOOP, LOOP_NOTE, LOOP_STATUS]);
    assert_eq!(names(chat_tools()), [START_LOOP, LOOP_STATUS]);
    for t in wake_tools().into_iter().chain(chat_tools()) {
        assert!(is_loop_tool(&t.name) && t.description.contains("Example:") && t.schema["type"] == "object", "{}", t.name);
    }
    assert!(!acts_at_once(START_LOOP) && !acts_at_once(LOOP_STATUS) && acts_at_once(WAIT_IN_LOOP));
    assert!(!is_loop_tool("find_messages"));
}
