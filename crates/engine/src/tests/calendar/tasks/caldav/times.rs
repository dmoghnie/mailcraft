//! Gap 14: a time of day set and changed on a CalDAV task's start and due days.

use super::*;

/// A task with a due day at the server, one hour east of UTC here; its account and day.
fn with_due_task(name: &str) -> (Session, String, i64) {
    let (mut s, id) = account(name);
    let due = day(2026, 12, 18);
    let mut t = server_task("t1", "Send the invoice", TASKS);
    t.task.due = Some(due);
    synced(&mut s, &id, vec![list(CAL, "Personal", false, false), list(TASKS, "Tasks", true, false)], vec![t], &[CAL, TASKS], &[]);
    s.set_clock(NOW, 3600);
    s.take_jobs();
    (s, id, due)
}

/// A time of day set on a CalDAV task's due day: that time on its day, here (UTC+1), to send;
/// changed, kept a day on when its day moves, and taken off again: the day alone.
#[test]
fn a_due_time_is_set_changed_and_taken_off() {
    let (mut s, id, due) = with_due_task("task-due-time");
    s.run("task.update", &json!({"uid": "t1", "dueTime": "17:30"})).unwrap();
    let t = stored(&s, &id, "t1");
    assert_eq!((t.task.due, t.task.due_at(), t.dirty), (Some(due), Some(due + 16 * 3600 + 1800), true));
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent");
    let answered = s.run("task.list", &json!({"query": "invoice"})).unwrap();
    assert_eq!(answered["tasks"][0]["dueAt"], due + 16 * 3600 + 1800);
    s.run("task.update", &json!({"uid": "t1", "dueTime": "9:05", "due": "2026-12-19"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.due_at(), Some(due + 86_400 + 8 * 3600 + 300));
    // Its day moved alone: at the same time.
    s.run("task.update", &json!({"uid": "t1", "due": "2026-12-21"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.due_at(), Some(due + 3 * 86_400 + 8 * 3600 + 300));
    // The form's save, the time unchanged: nothing changed.
    let r = s.run("task.update", &json!({"uid": "t1", "dueTime": "09:05"})).unwrap();
    assert_eq!(r["changed"], false);
    s.run("task.update", &json!({"uid": "t1", "dueTime": ""})).unwrap();
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.due, t.due_at(), t.source.is_none()), (Some(due + 3 * 86_400), None, true), "the day alone");
    // A day taken off takes its time with it.
    s.run("task.update", &json!({"uid": "t1", "dueTime": "10:00"})).unwrap();
    s.run("task.update", &json!({"uid": "t1", "due": ""})).unwrap();
    assert!(stored(&s, &id, "t1").task.source.is_none());
}

/// Start and due have a time both or neither (RFC 5545 §3.8.2.3): a start day beside a due time
/// starts at the start of its day; a start time beside a due day alone is refused; a due time
/// taken off takes the start's with it. A task with days alone stays days alone.
#[test]
fn start_and_due_times_go_together() {
    let (mut s, id, due) = with_due_task("task-start-time");
    s.run("task.update", &json!({"uid": "t1", "start": "2026-12-17", "title": "Send it"})).unwrap();
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.start, t.start_at(), t.due_at(), t.source.is_none()), (Some(due - 86_400), None, None, true), "days alone");
    s.run("task.update", &json!({"uid": "t1", "dueTime": "17:00"})).unwrap();
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.start_at(), t.due_at()), (Some(due - 86_400 - 3600), Some(due + 16 * 3600)), "its start at midnight here");
    s.run("task.update", &json!({"uid": "t1", "startTime": "08:00"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.start_at(), Some(due - 86_400 + 7 * 3600));
    s.run("task.update", &json!({"uid": "t1", "dueTime": ""})).unwrap();
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.start_at(), t.due_at()), (None, None), "both days alone");
    for (bad, why) in [
        (json!({"uid": "t1", "startTime": "08:00"}), "a start time beside a due day alone"),
        (json!({"uid": "t1", "dueTime": "25:00"}), "not a time"),
        (json!({"uid": "t1", "dueTime": "8"}), "not a time"),
        (json!({"uid": "t1", "dueTime": 800}), "not a time"),
        (json!({"uid": "t1", "start": "", "startTime": "08:00", "dueTime": "09:00"}), "a start time with no start day"),
        (json!({"uid": "t1", "start": "2026-12-18", "startTime": "18:00", "dueTime": "09:00"}), "due before it starts"),
    ] {
        assert!(s.run("task.update", &bad).is_err(), "{why}: {bad}");
    }
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.start, t.start_at(), t.due_at()), (Some(due - 86_400), None, None), "nothing of a refused change kept");
    // Made with a time, in the default list.
    let uid = s.run("task.create", &json!({"title": "Call", "account": id, "due": "2026-12-20", "dueTime": "11:00"})).unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(stored(&s, &id, &uid).task.due_at(), Some(day(2026, 12, 20) + 10 * 3600));
}

/// A due day given alone (the To-Do bar's flags) to a task whose start has a time is due at that
/// time of day: `DTSTART` and `DUE` are both days or both times (RFC 5545 §3.8.2.3), and a
/// server that checks refused the task with one of each.
#[test]
fn a_due_day_beside_a_start_time_takes_its_time() {
    let (mut s, id, due) = with_due_task("task-due-beside-start");
    s.run("task.update", &json!({"uid": "t1", "due": ""})).unwrap();
    s.run("task.update", &json!({"uid": "t1", "start": "2026-12-17", "startTime": "08:00"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.start_at(), Some(due - 86_400 + 7 * 3600));
    s.run("task.update", &json!({"uid": "t1", "due": "2026-12-18"})).unwrap();
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.due, t.due_at()), (Some(due), Some(due + 7 * 3600)), "at 08:00 here");
}

/// A day moved alone across a change to summer time keeps its time on the clock here (Berlin):
/// due Friday 27 March 2026 at 17:30 (16:30 UTC), a week on is 17:30 summer time (15:30 UTC).
/// A task's next time after one done moves its time so too.
#[test]
fn a_day_moved_into_summer_time_keeps_its_time_here() {
    let (mut s, id, _) = with_due_task("task-time-summer");
    s.clock = s.clock.in_zone(mailcraft_model::zone::Zone::named("Europe/Berlin"));
    s.run("task.update", &json!({"uid": "t1", "due": "2026-03-27", "dueTime": "17:30"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.due_at(), Some(day(2026, 3, 27) + 16 * 3600 + 1800));
    s.run("task.update", &json!({"uid": "t1", "due": "2026-04-03"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.due_at(), Some(day(2026, 4, 3) + 15 * 3600 + 1800), "17:30 summer time");
    s.run("task.update", &json!({"uid": "t1", "due": "2026-03-20", "repeat": "weekly"})).unwrap();
    assert_eq!(stored(&s, &id, "t1").task.due_at(), Some(day(2026, 3, 20) + 16 * 3600 + 1800), "back in winter");
    s.run("task.complete", &json!({"uid": "t1", "done": true})).unwrap();
    s.run("task.complete", &json!({"uid": "t1", "done": true})).unwrap();
    let t = &stored(&s, &id, "t1").task;
    assert_eq!((t.due, t.due_at()), (Some(day(2026, 4, 3)), Some(day(2026, 4, 3) + 15 * 3600 + 1800)), "its next times");
}

/// A time of day is kept on a CalDAV task list alone: a task kept here, or in an account with no
/// task lists, keeps its days alone, and a time asked for one is refused.
#[test]
fn a_task_kept_here_has_days_alone() {
    let (mut s, id) = account("task-time-here");
    let uid = s.run("task.create", &json!({"title": "Plants", "account": id, "due": "2026-12-20"})).unwrap()["uid"].as_str().unwrap().to_string();
    assert!(s.run("task.update", &json!({"uid": uid, "dueTime": "10:00"})).is_err());
    assert!(s.run("task.create", &json!({"title": "x", "account": id, "due": "2026-12-20", "dueTime": "10:00"})).is_err());
    assert_eq!(stored(&s, &id, &uid).task.source, None);
    // Taking none off is no change.
    assert_eq!(s.run("task.update", &json!({"uid": uid, "dueTime": ""})).unwrap()["changed"], false);
}
