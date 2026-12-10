//! Gap 14: a CalDAV task list renamed and deleted from Tasks, here at once and on the server at
//! the next sync; never a calendar that holds events, nor a list the user may only read.

use super::*;

/// The server's lists: a calendar that takes tasks too, a list of tasks alone with a task, and
/// someone else's the user may only read.
fn with_lists(name: &str) -> (Session, String) {
    let (mut s, id) = account(name);
    let lists = vec![list(CAL, "Personal", false, false), list(TASKS, "Tasks", true, false), list(SHARED, "Team", true, true)];
    let theirs = vec![server_task("t1", "Buy milk", TASKS), server_task("t2", "Plan the trip", CAL)];
    synced(&mut s, &id, lists, theirs, &[CAL, TASKS, SHARED], &[]);
    s.take_jobs();
    (s, id)
}

fn names(s: &Session, id: &str) -> Vec<String> {
    s.pim[id].task_lists.iter().map(|l| l.name.clone()).collect()
}

/// Renamed: at once here, asked of the server at the next sync, and kept by that name while a
/// sync begun before it brings the old one; done, not asked again. A name taken, empty or on
/// two lines, or a list the user may only read, is refused.
#[test]
fn a_task_list_is_renamed() {
    let (mut s, id) = with_lists("task-list-rename");
    s.run("task.renameList", &json!({"list": TASKS, "name": "  Errands "})).unwrap();
    assert_eq!(names(&s, &id), ["Personal", "Errands", "Team"]);
    assert_eq!(s.pim[&id].renamed_task_lists, [(TASKS.to_string(), "Errands".to_string())]);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent at once");
    // A sync begun before: the old name, not taken.
    let lists = vec![list(CAL, "Personal", false, false), list(TASKS, "Tasks", true, false), list(SHARED, "Team", true, true)];
    synced(&mut s, &id, lists.clone(), vec![], &[], &[]);
    assert_eq!(names(&s, &id), ["Personal", "Errands", "Team"]);
    // The one that renamed it.
    let mut renamed = lists.clone();
    renamed[1].name = "Errands".into();
    let sync = DavSync {
        task_lists: Some(renamed),
        renamed_task_lists: vec![(TASKS.into(), "Errands".into())],
        caldav_home: Some("https://dav.example.org/calendars/zoe/".into()),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    assert!(s.pim[&id].renamed_task_lists.is_empty(), "not asked again");
    assert_eq!(names(&s, &id), ["Personal", "Errands", "Team"]);
    for (bad, why) in [
        (json!({"list": TASKS, "name": "personal"}), "taken"),
        (json!({"list": TASKS, "name": " "}), "empty"),
        (json!({"list": TASKS, "name": "a\nb"}), "two lines"),
        (json!({"list": SHARED, "name": "Mine"}), "read-only"),
        (json!({"list": "https://elsewhere.example/x/", "name": "x"}), "no such list"),
    ] {
        assert!(s.run("task.renameList", &bad).is_err(), "{why}");
    }
    assert!(s.pim[&id].renamed_task_lists.is_empty());
    assert_eq!(s.run("task.renameList", &json!({"list": TASKS, "name": "Errands"})).unwrap()["changed"], false);
}

/// Deleted: the list and its tasks go here at once (shown alone, every task is shown), and from
/// the server at the next sync; a sync begun before doesn't bring them back. A calendar that holds
/// events too, or a list the user may only read, isn't deleted.
#[test]
fn a_task_list_is_deleted_with_its_tasks() {
    let (mut s, id) = with_lists("task-list-delete");
    s.run("task.showList", &json!({"list": TASKS})).unwrap();
    let gone = s.run("task.deleteList", &json!({"list": TASKS})).unwrap();
    assert_eq!(gone["tasks"], 1);
    assert_eq!(names(&s, &id), ["Personal", "Team"]);
    assert!(s.pim[&id].tasks.iter().all(|t| t.list != TASKS));
    assert_eq!(s.pim[&id].deleted_task_lists, [TASKS]);
    assert_eq!(s.shown_task_list(), None);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent at once");
    // A sync begun before: the list and its task, not taken back.
    let lists = vec![list(CAL, "Personal", false, false), list(TASKS, "Tasks", true, false), list(SHARED, "Team", true, true)];
    synced(&mut s, &id, lists, vec![server_task("t1", "Buy milk", TASKS)], &[TASKS], &[]);
    assert_eq!(names(&s, &id), ["Personal", "Team"]);
    assert!(s.pim[&id].tasks.iter().all(|t| t.task.uid != "t1"));
    // The one that deleted it.
    let sync = DavSync { deleted_task_lists: vec![TASKS.into()], checked: NOW, ..Default::default() };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    assert!(s.pim[&id].deleted_task_lists.is_empty(), "not asked again");

    let (mut s, id) = with_lists("task-list-delete-refused");
    assert!(s.run("task.deleteList", &json!({"list": CAL})).is_err(), "a calendar of events too");
    assert!(s.run("task.deleteList", &json!({"list": SHARED})).is_err(), "read-only");
    assert!(s.run("task.deleteList", &json!({"list": "https://elsewhere.example/x/"})).is_err());
    assert_eq!(names(&s, &id), ["Personal", "Tasks", "Team"]);
    assert!(s.pim[&id].deleted_task_lists.is_empty() && s.take_jobs().is_empty());
}
