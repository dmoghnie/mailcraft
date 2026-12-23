//! Triggers on the clock beyond a daily time (issue #220): a schedule in cron's five fields, a
//! moment that comes once, what happens to the times MailCraft was closed for, a run said in
//! its agent's standing conversation, one skipped on its check, and how each run ended kept
//! with it.

use super::*;
use crate::RunSaid;

/// The automations kept, as `automation.list` gives them.
fn listed(s: &mut Session, name: &str) -> Value {
    let v = s.run("automation.list", &json!({})).unwrap();
    v["automations"].as_array().unwrap().iter().find(|a| a["name"] == name).expect("kept").clone()
}

fn save(s: &mut Session, v: Value) -> Result<Value, String> {
    s.run("automation.save", &v).map_err(|e| e.to_string())
}

/// When the automation named `name` runs next, as its agent's box says.
fn next_run(s: &Session, name: &str) -> Option<i64> {
    s.ai.assistant.automations().iter().find(|a| a.name == name).and_then(|a| s.automation_next_run(a))
}

/// "Every 2 hours on weekdays": kept as written (its spaces tidied), run at its times, once
/// for each, its next run known; one that isn't a schedule is refused, and says which part.
#[test]
fn a_schedule_in_crons_five_fields_runs_at_its_times() {
    let mut s = ready("automation-cron");
    let monday = monday_at(&s, 7 * 60 + 10);
    let hour = |n: i64| monday + (n - 7) * 3600 - 10 * 60;
    s.clock.now = monday;
    save(&mut s, json!({"name": "Two-hourly", "job": "What's new", "when": {"kind": "cron", "expr": " 0  */2 * *\t1-5 "}})).unwrap();
    assert_eq!(next_run(&s, "Two-hourly"), Some(hour(8)));
    assert_eq!(listed(&mut s, "Two-hourly")["when"], json!({"kind": "cron", "expr": "0 */2 * * 1-5"}));
    s.tick();
    assert!(questions(&mut s).is_empty(), "not before its time");
    s.clock.now = hour(8) + 60;
    s.tick();
    let (q, asked) = question(&mut s);
    let text = said(&asked);
    assert!(text.contains("What's new") && text.contains("run by itself at its time") && !text.contains("missed"), "{text}");
    s.tick();
    assert!(questions(&mut s).is_empty(), "once for its time");
    assert_eq!(next_run(&s, "Two-hourly"), Some(hour(10)));
    calls(&mut s, q, "Nothing new.", &[]);
    let r = told(&mut s);
    assert_eq!((r.len(), r[0].missed, r[0].late_for), (1, 0, None), "{r:?}");
    let last = last_run(&mut s, "Two-hourly");
    assert_eq!((&last["scheduledFor"], &last["ended"]), (&json!(hour(8)), &json!({"kind": "answered"})), "{last}");
    // Friday 22:00 is its last of the week: the next is Monday's first.
    s.clock.now = hour(22) + 4 * 86_400 + 60;
    assert_eq!(next_run(&s, "Two-hourly"), Some(hour(0) + 7 * 86_400));
    for (when, why) in [
        (json!({"kind": "cron", "expr": "0 24 * * *"}), "The hour is from 0 to 23"),
        (json!({"kind": "cron", "expr": "0 9 * *"}), "five parts"),
        (json!({"kind": "cron", "expr": "0 0 31 2 *"}), "never runs"),
        (json!({"kind": "cron", "expr": "0 9 * * MONDAY"}), "The day of the week is from 0 to 7"),
        (json!({"kind": "cron"}), "`expr` is"),
        (json!({"kind": "cron", "expr": 5}), "`expr` is"),
    ] {
        let e = save(&mut s, json!({"name": "N", "job": "x", "when": when.clone()})).unwrap_err();
        assert!(e.contains(why), "{when}: {e}");
    }
    assert!(listed(&mut s, "Two-hourly")["runsIn"].is_null() && save(&mut s, json!({"name": "N", "job": "x", "runsIn": "elsewhere"})).is_err());
}

/// MailCraft was closed while five of an hourly schedule's times came: it runs once, for the
/// latest, and says four were missed, to its model and to the person. Never once for each.
#[test]
fn a_missed_window_runs_once_and_says_how_many_were_missed() {
    let mut s = ready("automation-missed");
    let monday = monday_at(&s, 7 * 60 + 10);
    let hour = |n: i64| monday + (n - 7) * 3600 - 10 * 60;
    s.clock.now = monday;
    save(&mut s, json!({"name": "Hourly", "job": "What's new", "when": {"kind": "cron", "expr": "0 * * * *"}})).unwrap();
    // 08:00 to 12:00 came while it was closed.
    s.take_jobs();
    let mut s = Session::open(s.store.clone(), Clock::new(hour(12) + 15 * 60, 0));
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut s, "Local");
    s.take_jobs();
    s.tick();
    let (q, asked) = question(&mut s);
    let text = said(&asked);
    assert!(text.contains("4 earlier runs of it were missed while MailCraft was closed"), "{text}");
    s.tick();
    assert!(questions(&mut s).is_empty(), "one run, never a burst");
    let last = last_run(&mut s, "Hourly");
    assert_eq!((&last["missed"], &last["scheduledFor"]), (&json!(4), &json!(hour(12))), "{last}");
    assert!(listed(&mut s, "Hourly")["history"].is_null(), "no run kept for the times missed");
    calls(&mut s, q, "Nothing new.", &[]);
    let r = told(&mut s);
    assert_eq!((r.len(), r[0].missed), (1, 4), "{r:?}");
    // One missed is said as one.
    s.clock.now = hour(14) + 5 * 60;
    s.tick();
    let (_, asked) = question(&mut s);
    assert!(said(&asked).contains("One earlier run of it was missed"), "{}", said(&asked));
    assert_eq!(last_run(&mut s, "Hourly")["missed"], json!(1));
}

/// A schedule's latest missed time may be a day old and still begin; older than that it's
/// kept as skipped, once, and its next time is its next.
#[test]
fn a_schedule_missed_by_more_than_a_day_is_kept_as_skipped() {
    let mut s = ready("automation-too-late");
    let monday = monday_at(&s, 7 * 60 + 10);
    let nine = monday + 110 * 60;
    s.clock.now = monday;
    save(&mut s, json!({"name": "Mondays", "job": "Plan the week", "when": {"kind": "cron", "expr": "0 9 * * 1"}})).unwrap();
    // Wednesday: Monday's 09:00 is two days old.
    s.clock.now = nine + 2 * 86_400 + 3600;
    s.tick();
    assert!(questions(&mut s).is_empty(), "too late to begin");
    let last = last_run(&mut s, "Mondays");
    assert_eq!(last["ended"], json!({"kind": "skipped", "why": {"because": "tooLate"}}), "{last}");
    assert_eq!((&last["scheduledFor"], &last["missed"], &last["chat"]), (&json!(nine), &json!(1), &Value::Null), "{last}");
    s.tick();
    assert!(listed(&mut s, "Mondays")["history"].is_null(), "kept once");
    assert!(told(&mut s).is_empty(), "nothing ran: nothing told");
    assert_eq!(next_run(&s, "Mondays"), Some(nine + 7 * 86_400));
    // The next Monday's, 23 hours late: it begins, and nothing was missed since.
    s.clock.now = nine + 7 * 86_400 + 23 * 3600;
    s.tick();
    let (_, asked) = question(&mut s);
    assert!(!said(&asked).contains("missed"), "{}", said(&asked));
}

/// A daily automation keeps its four hours, and says what it missed too: closed for two
/// mornings, it runs once on the third.
#[test]
fn a_daily_automation_says_the_mornings_it_missed() {
    let mut s = ready("automation-daily-missed");
    let monday = monday_at(&s, 7 * 60);
    s.clock.now = monday;
    save(&mut s, json!({"name": "Morning", "job": "A digest", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
    s.clock.now = monday + 2 * 86_400 + 90 * 60;
    s.tick();
    let (_, asked) = question(&mut s);
    assert!(said(&asked).contains("2 earlier runs of it were missed"), "{}", said(&asked));
    let last = last_run(&mut s, "Morning");
    assert_eq!((&last["missed"], &last["scheduledFor"]), (&json!(2), &json!(monday + 2 * 86_400 + 3600)), "{last}");
    s.tick();
    assert!(questions(&mut s).is_empty(), "once");
}

/// "Remind me at ten": it runs once, at its moment, turns itself off and stays in the list;
/// however late MailCraft next starts, it still runs, and says it's late. A moment already
/// past is refused, and one that ran can't be turned on again as it is.
#[test]
fn a_one_time_automation_runs_once_and_turns_itself_off() {
    let mut s = ready("automation-once");
    let monday = monday_at(&s, 7 * 60);
    s.clock.now = monday;
    let at = monday + 3600;
    save(&mut s, json!({"name": "Call the printer", "job": "Remind me to call the printer", "when": {"kind": "once", "at": at}})).unwrap();
    assert_eq!(next_run(&s, "Call the printer"), Some(at));
    for (when, why) in [(json!({"kind": "once", "at": monday - 60}), "its time has passed"), (json!({"kind": "once"}), "`at` is")] {
        let e = save(&mut s, json!({"name": "N", "job": "x", "when": when.clone()})).unwrap_err();
        assert!(e.contains(why), "{when}: {e}");
    }
    s.tick();
    assert!(questions(&mut s).is_empty(), "not before its moment");
    s.clock.now = at + 61;
    s.tick();
    let (q, asked) = question(&mut s);
    let text = said(&asked);
    assert!(text.contains("Remind me to call the printer") && !text.contains("It was set for"), "{text}");
    let kept = listed(&mut s, "Call the printer");
    assert_eq!((&kept["off"], &kept["last"]["scheduledFor"]), (&json!(true), &json!(at)), "it turned itself off: {kept}");
    assert_eq!(next_run(&s, "Call the printer"), None);
    calls(&mut s, q, "Call the printer.", &[]);
    let r = told(&mut s);
    assert_eq!((r.len(), r[0].late_for), (1, None), "{r:?}");
    s.clock.now = at + 86_400;
    s.tick();
    assert!(questions(&mut s).is_empty(), "once");
    let e = s.run("automation.turn", &json!({"name": "Call the printer", "on": true})).unwrap_err().to_string();
    assert!(e.contains("its time has passed"), "{e}");
    // Three days late: it runs when MailCraft next starts, and says so.
    let renew = s.clock.now + 3600;
    save(&mut s, json!({"name": "Renew the domain", "job": "Remind me to renew the domain", "when": {"kind": "once", "at": renew}})).unwrap();
    s.clock.now = renew + 3 * 86_400;
    s.tick();
    let (q, asked) = question(&mut s);
    assert!(said(&asked).contains("It was set for") && said(&asked).contains("MailCraft was closed then"), "{}", said(&asked));
    calls(&mut s, q, "Renew it today.", &[]);
    let r = told(&mut s);
    assert_eq!((r.len(), r[0].late_for), (1, Some(renew)), "{r:?}");
    assert_eq!(listed(&mut s, "Renew the domain")["off"], json!(true));
    s.tick();
    assert!(questions(&mut s).is_empty(), "once");
}

/// A trigger that runs in its agent's standing conversation: each run is said in that one
/// chat. One that comes while it answers waits its turn there; one that comes while it waits
/// on the person's decision is skipped, and kept as skipped; once they decide, it runs again.
#[test]
fn a_standing_conversation_queues_and_skips_while_it_waits_on_the_person() {
    let mut s = ready("automation-standing");
    let story = id_of(&s, STORYBOARD);
    let monday = monday_at(&s, 7 * 60 + 10);
    let hour = |n: i64| monday + (n - 7) * 3600 - 10 * 60;
    s.clock.now = monday;
    let hourly = json!({"name": "Hourly check", "job": "Check the Inbox", "when": {"kind": "cron", "expr": "0 * * * *"}, "runsIn": "standing"});
    let agent = save(&mut s, hourly).unwrap()["agent"].as_str().expect("its agent").to_string();
    assert_eq!(listed(&mut s, "Hourly check")["runsIn"], json!("standing"));
    let chats = |s: &mut Session| s.run("assistant.chats", &json!({})).unwrap()["chats"].as_array().unwrap().len();
    let before = chats(&mut s);
    s.clock.now = hour(8) + 60;
    s.tick();
    let (q1, _) = question(&mut s);
    let standing = last_run(&mut s, "Hourly check")["chat"].as_str().expect("its chat").to_string();
    assert_eq!(s.agent(&agent).and_then(|a| a.standing_chat), Some(standing.clone()), "the agent's standing conversation");
    assert_eq!(chat(&mut s, &standing)["chat"]["title"], "Hourly check", "named after the agent");
    // 09:00 comes while it still answers 08:00's: said after, in the same conversation.
    s.clock.now = hour(9) + 60;
    s.tick();
    assert!(questions(&mut s).is_empty(), "it waits its turn");
    assert_eq!(last_run(&mut s, "Hourly check")["chat"], json!(standing));
    assert_eq!(chat(&mut s, &standing)["chat"]["pending"].as_array().map(Vec::len), Some(1), "held for after its answer");
    calls(&mut s, q1, "Nothing new.", &[]);
    let (q2, asked) = question(&mut s);
    assert_eq!(asked.turns.iter().filter(|t| t.role == AiRole::User && t.text.contains("Check the Inbox")).count(), 2, "both runs are in it");
    // It proposes a change: the conversation waits on the person.
    calls(&mut s, q2, "", &[("move_messages", json!({"ids": [story], "folder": "archive"}))]);
    let r = told(&mut s);
    assert_eq!(r.iter().map(|r| (&r.chat, &r.said)).collect::<Vec<_>>(), [(&Some(standing.clone()), &ReportSaid::Proposes(1))], "told once for both");
    // 10:00 comes while it waits: skipped, and kept so; what waits still waits.
    s.clock.now = hour(10) + 60;
    s.tick();
    assert!(questions(&mut s).is_empty(), "skipped while it waits on the person");
    let last = last_run(&mut s, "Hourly check");
    assert_eq!(
        (&last["ended"]["kind"], &last["ended"]["why"]["because"], &last["chat"]),
        (&json!("skipped"), &json!("waiting"), &Value::Null),
        "{last}"
    );
    assert!(last["ended"]["why"]["since"].as_i64().is_some_and(|since| since <= hour(9) + 60), "{last}");
    assert_eq!(chat(&mut s, &standing)["waitsOnYou"], true, "the proposal wasn't declined by the run");
    let e = s.run("automation.run", &json!({"name": "Hourly check"})).unwrap_err().to_string();
    assert!(e.contains("waits for your decision"), "{e}");
    // Decided: the next time runs there again.
    s.run("assistant.decide", &json!({"chat": standing, "approve": true})).unwrap();
    let (q3, _) = question(&mut s);
    calls(&mut s, q3, "Filed.", &[]);
    s.clock.now = hour(11) + 60;
    s.tick();
    question(&mut s);
    assert_eq!(last_run(&mut s, "Hourly check")["chat"], json!(standing));
    assert_eq!(chats(&mut s), before + 1, "one conversation for every run");
    // Mail that arrives always starts a chat of its own, and is its own check.
    let arriving = json!({"name": "Invoices", "job": "File it", "when": {"kind": "arrives"}, "runsIn": "standing", "onlyWhen": "subject:invoice"});
    save(&mut s, arriving).unwrap();
    let kept = listed(&mut s, "Invoices");
    assert!(kept["runsIn"].is_null() && kept["onlyWhen"].is_null(), "{kept}");
}

/// "Only when this search finds mail": a run on its schedule is skipped, no model asked, when
/// nothing that matches came since it last ran; run by the person's hand, it runs anyway.
#[test]
fn a_scheduled_run_is_skipped_when_its_search_finds_nothing_new() {
    let mut s = ready("automation-only-when");
    let monday = monday_at(&s, 7 * 60 + 10);
    let hour = |n: i64| monday + (n - 7) * 3600 - 10 * 60;
    s.clock.now = monday;
    let hourly = json!({"name": "Invoices in", "job": "List the new invoices", "when": {"kind": "cron", "expr": "0 * * * *"}, "onlyWhen": " subject:invoice "});
    save(&mut s, hourly).unwrap();
    assert_eq!(listed(&mut s, "Invoices in")["onlyWhen"], json!("subject:invoice"));
    s.clock.now = hour(8) + 60;
    s.tick();
    assert!(questions(&mut s).is_empty(), "nothing matched: no model asked");
    assert_eq!(last_run(&mut s, "Invoices in")["ended"], json!({"kind": "skipped", "why": {"because": "nothingMatched"}}));
    // Run now: the person asked, so it runs.
    s.clock.now = hour(8) + 10 * 60;
    s.run("automation.run", &json!({"name": "Invoices in"})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "None.", &[]);
    // An invoice comes: the next time runs.
    s.clock.now = hour(8) + 30 * 60;
    arrives(&mut s, 901, "Invoice 77 for December");
    s.clock.now = hour(9) + 60;
    s.tick();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "One: invoice 77.", &[]);
    // Nothing since: skipped again.
    s.clock.now = hour(10) + 60;
    s.tick();
    assert!(questions(&mut s).is_empty(), "nothing new since it ran");
    assert_eq!(last_run(&mut s, "Invoices in")["ended"]["kind"], json!("skipped"));
}

/// How a run ended is kept with it: its agent's box still says it answered once its chat is
/// deleted, where it could only say it ran.
#[test]
fn how_a_run_ended_outlasts_its_chat() {
    let mut s = ready("automation-history");
    let monday = monday_at(&s, 7 * 60 + 10);
    s.clock.now = monday;
    let agent = save(&mut s, json!({"name": "Hourly", "job": "What's new", "when": {"kind": "cron", "expr": "0 * * * *"}})).unwrap()["agent"]
        .as_str()
        .expect("its agent")
        .to_string();
    s.clock.now = monday + 51 * 60;
    s.tick();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Nothing new.", &[]);
    let chat = told(&mut s)[0].chat.clone().expect("its chat");
    s.run("assistant.delete", &json!({"chat": chat})).unwrap();
    let boxes = s.agent_boxes();
    let last = boxes.iter().find(|b| b.agent.id == agent).and_then(|b| b.last.clone()).expect("its last run");
    assert_eq!((last.said, last.at), (RunSaid::Answered, monday + 50 * 60));
    // The schedule's next time is on its box.
    let next = boxes.iter().find(|b| b.agent.id == agent).and_then(|b| b.next_run);
    assert_eq!(next, Some(monday + 110 * 60));
}

/// An automation kept with no time handled yet (as a plugin brings one) has missed nothing:
/// it runs once, for its latest time, and says of none that came before it was there.
#[test]
fn an_automation_kept_with_no_time_handled_has_missed_nothing() {
    let mut s = ready("automation-unrun");
    let monday = monday_at(&s, 7 * 60 + 10);
    s.clock.now = monday;
    save(&mut s, json!({"name": "Hourly", "job": "What's new", "when": {"kind": "cron", "expr": "0 * * * *"}})).unwrap();
    let store = s.store.clone().unwrap();
    let mut kept = s.run("automation.list", &json!({})).unwrap()["automations"].as_array().unwrap().clone();
    kept[0]["after"] = json!(0);
    mailcraft_store::plugins::Resources::Automations.save(&store, &kept).unwrap();
    s.take_jobs();
    // However many of its times there were since 1970, none of them was missed.
    let mut s = Session::open(Some(store), Clock::new(monday + 20 * 60, 0));
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut s, "Local");
    s.take_jobs();
    s.clock.now = monday + 86_400 + 20 * 60;
    s.tick();
    let (_, asked) = question(&mut s);
    assert!(!said(&asked).contains("missed"), "{}", said(&asked));
    assert!(last_run(&mut s, "Hourly")["missed"].is_null());
    s.tick();
    assert!(questions(&mut s).is_empty(), "once");
}
