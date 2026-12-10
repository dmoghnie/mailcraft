//! Gap 14: subtasks made and moved here in a CalDAV task list, sent as the server's other
//! programs read them (`RELATED-TO;RELTYPE=PARENT`); never a loop, nor a task kept here.

use super::*;

/// A task list with a trip, its packing under it, and a task of another list.
fn with_trip(name: &str) -> (Session, String) {
    let (mut s, id) = account(name);
    let lists = vec![list(CAL, "Personal", false, false), list(TASKS, "Tasks", true, false)];
    let mut pack = server_task("pack", "Pack", TASKS);
    assert!(pack.task.set_parent(Some("trip")));
    let theirs =
        vec![server_task("trip", "Plan the trip", TASKS), pack, server_task("milk", "Buy milk", TASKS), server_task("cal", "In the calendar", CAL)];
    synced(&mut s, &id, lists, theirs, &[CAL, TASKS], &[]);
    s.take_jobs();
    (s, id)
}

fn parent_of(s: &Session, id: &str, uid: &str) -> Option<String> {
    stored(s, id, uid).task.parent()
}

/// Made under a task: in its list, naming it, to send; shown under it, its count up.
#[test]
fn a_subtask_is_made_under_a_task() {
    let (mut s, id) = with_trip("subtask-made");
    let made = s.run("task.create", &json!({"title": "Book the hotel", "parent": "trip"})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let t = stored(&s, &id, &uid);
    assert_eq!((t.list.as_str(), t.dirty, t.task.parent().as_deref()), (TASKS, true, Some("trip")));
    assert!(t.task.extra.iter().any(|l| l == "RELATED-TO;RELTYPE=PARENT:trip"), "{:?}", t.task.extra);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent");
    let lines = s.run("task.lines", &json!({"query": ""})).unwrap();
    let trip = lines["lines"].as_array().unwrap().iter().find(|l| l["uid"] == "trip").cloned().unwrap();
    assert_eq!(trip["subtasks"]["of"], 2);
    let answered = s.run("task.list", &json!({"query": "hotel"})).unwrap();
    assert_eq!(answered["tasks"][0]["parent"], "trip");
    // Under no task there is, or one in another list than the one named.
    assert!(s.run("task.create", &json!({"title": "x", "parent": "nobody"})).is_err());
    assert!(s.run("task.create", &json!({"title": "x", "parent": "trip", "list": CAL})).is_err());
    assert!(s.run("task.create", &json!({"title": "x", "parent": 7})).is_err());
}

/// Moved under another task, then out from under it: as the server's other programs read it;
/// never under itself or a task under it, nor a task of another list.
#[test]
fn a_task_moves_under_another_and_out() {
    let (mut s, id) = with_trip("subtask-moved");
    s.run("task.update", &json!({"uid": "milk", "parent": "pack"})).unwrap();
    assert_eq!(parent_of(&s, &id, "milk").as_deref(), Some("pack"));
    assert!(stored(&s, &id, "milk").dirty);
    // Loops: under itself, under its own subtask, under its subtask's subtask.
    for (uid, parent) in [("trip", "trip"), ("trip", "pack"), ("trip", "milk"), ("pack", "milk")] {
        let r = s.run("task.update", &json!({"uid": uid, "parent": parent}));
        assert!(r.is_err(), "{uid} under {parent}");
    }
    assert_eq!(parent_of(&s, &id, "trip"), None);
    assert_eq!(parent_of(&s, &id, "pack").as_deref(), Some("trip"));
    assert!(s.run("task.update", &json!({"uid": "milk", "parent": "cal"})).is_err(), "another list");
    // Out from under it: no parent named.
    s.run("task.update", &json!({"uid": "pack", "parent": ""})).unwrap();
    assert_eq!(parent_of(&s, &id, "pack"), None);
    assert!(!stored(&s, &id, "pack").task.extra.iter().any(|l| l.starts_with("RELATED-TO")));
    // The same parent again: nothing changed.
    assert_eq!(s.run("task.update", &json!({"uid": "milk", "parent": "pack"})).unwrap()["changed"], false);
}

/// Tasks the server has going round in a loop (another program's): nothing goes under them.
#[test]
fn nothing_goes_under_tasks_in_a_loop() {
    let (mut s, id) = account("subtask-loop");
    let mut a = server_task("a", "A", TASKS);
    let mut b = server_task("b", "B", TASKS);
    assert!(a.task.set_parent(Some("b")) && b.task.set_parent(Some("a")));
    synced(&mut s, &id, vec![list(TASKS, "Tasks", true, false)], vec![a, b, server_task("c", "C", TASKS)], &[TASKS], &[]);
    assert!(s.run("task.update", &json!({"uid": "c", "parent": "a"})).is_err());
    assert_eq!(parent_of(&s, &id, "c"), None);
}

/// A task kept on this computer has no subtasks, as Outlook's.
#[test]
fn a_task_kept_here_has_no_subtasks() {
    let (mut s, id) = account("subtask-here");
    let one = s.run("task.create", &json!({"title": "One", "account": id})).unwrap()["uid"].as_str().unwrap().to_string();
    let two = s.run("task.create", &json!({"title": "Two", "account": id})).unwrap()["uid"].as_str().unwrap().to_string();
    assert!(s.run("task.update", &json!({"uid": two, "parent": one})).is_err());
    assert!(s.run("task.create", &json!({"title": "Three", "parent": one})).is_err());
    assert_eq!(parent_of(&s, &id, &two), None);
}
