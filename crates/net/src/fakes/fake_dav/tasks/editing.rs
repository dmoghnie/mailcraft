//! Gap 14: tasks and task lists changed here, against the in-memory server: a time of day on a
//! task's days, a subtask, a list renamed and one deleted.

use super::*;

/// A sync of the server with what the engine keeps after its first one, changed by `change`
/// (given the server's task list of tasks alone).
fn changed_and_synced(server: &Server, change: impl FnOnce(&mut Pim, &str)) -> (mailcraft_model::pim::DavSync, Pim) {
    let dav = Dav::new(USER, PASSWORD);
    let mut pim = pim_at(server);
    let first = sync(&dav, &AT, &pim, 100, Zone::UTC).unwrap();
    kept_after(&mut pim, &first);
    change(&mut pim, &format!("{}{TASKS}", server.base));
    (sync(&dav, &AT, &pim, 200, Zone::UTC).unwrap(), pim)
}

/// A time of day set here on a task's days goes to the server with them (`DUE`, `DTSTART` with
/// a time), and reads back the same; a task with days alone goes as days alone.
#[test]
fn a_time_of_day_set_here_is_stored() {
    let server = server_with_tasks();
    let day = 1_800_000_000 / 86_400 * 86_400;
    let (s, _) = changed_and_synced(&server, |pim, _| {
        let t1 = pim.tasks.iter_mut().find(|t| t.task.uid == "t1").unwrap();
        t1.task.start = Some(day);
        t1.task.set_start_at(Some(day + 9 * 3600));
        t1.task.set_due_at(Some(day + 17 * 3600));
        t1.dirty = true;
        let t2 = pim.tasks.iter_mut().find(|t| t.task.uid == "t2").unwrap();
        t2.task.title = "Call the bank today".into();
        t2.dirty = true;
    });
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let d = server.data.lock().unwrap();
    let timed = &d.items[&format!("{TASKS}t1.ics")].1;
    assert!(timed.contains("DTSTART:20270115T090000Z") && timed.contains("DUE:20270115T170000Z"), "{timed}");
    let alone = &d.items[&format!("{CAL}t2.ics")].1;
    assert!(alone.contains("DUE;VALUE=DATE:20270115") && !alone.contains("DUE:"), "{alone}");
    drop(d);
    let read = s.list_tasks.iter().find(|t| t.task.uid == "t1").unwrap();
    assert_eq!((read.task.start_at(), read.task.due_at()), (Some(day + 9 * 3600), Some(day + 17 * 3600)));
}

/// A task list renamed here is renamed on the server (`PROPPATCH` of its `displayname`), and
/// read back by that name; one the user may only read isn't, and that's said.
#[test]
fn a_task_list_is_renamed() {
    let server = server_with_tasks();
    let (s, _) = changed_and_synced(&server, |pim, tasks| pim.renamed_task_lists.push((tasks.to_string(), "Errands & chores".into())));
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let tasks = format!("{}{TASKS}", server.base);
    assert_eq!(s.renamed_task_lists, [(tasks.clone(), "Errands & chores".to_string())]);
    let lists = s.task_lists.unwrap();
    assert_eq!(lists.iter().find(|l| l.id == tasks).map(|l| l.name.as_str()), Some("Errands & chores"));
    assert!(server.data.lock().unwrap().log.iter().any(|l| l == &format!("PROPPATCH {TASKS}")));

    let read_only = server_with_tasks();
    read_only.data.lock().unwrap().task_list = Some(true);
    let (s, _) = changed_and_synced(&read_only, |pim, tasks| pim.renamed_task_lists.push((tasks.to_string(), "Mine".into())));
    assert_eq!(s.renamed_task_lists.len(), 1, "tried once");
    assert!(s.task_lists.unwrap().iter().all(|l| l.name != "Mine"));
    assert!(s.errors.iter().any(|e| e.starts_with("Mine: ")), "{:?}", s.errors);
    assert!(!read_only.data.lock().unwrap().log.iter().any(|l| l.starts_with("PROPPATCH")), "not asked of the server");
}

/// A task list deleted here is deleted on the server with its tasks (`DELETE` of the
/// collection), and isn't read again. A calendar that takes events as well as to-dos is never
/// deleted from Tasks, nor a collection the server lists as no task list, nor one the user may
/// only read: each is said, and nothing is asked of the server.
#[test]
fn a_task_list_is_deleted_and_no_calendar_with_it() {
    let server = server_with_tasks();
    let (s, _) = changed_and_synced(&server, |pim, tasks| pim.deleted_task_lists.push(tasks.to_string()));
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let tasks = format!("{}{TASKS}", server.base);
    assert_eq!(s.deleted_task_lists, std::slice::from_ref(&tasks));
    assert!(s.task_lists.unwrap().iter().all(|l| l.id != tasks), "gone");
    assert!(s.list_tasks.iter().all(|t| t.list != tasks));
    let d = server.data.lock().unwrap();
    assert!(d.log.iter().any(|l| l == &format!("DELETE {TASKS}")) && !d.items.keys().any(|k| k.starts_with(TASKS)));
    drop(d);

    // The calendar of events and to-dos, a calendar of events alone, and a list the user may only read.
    for (setup, list) in [(None, CAL), (Some(false), HOME), (Some(true), TASKS)] {
        let server = server_with_tasks();
        {
            let mut d = server.data.lock().unwrap();
            d.home = setup == Some(false);
            if setup == Some(true) {
                d.task_list = Some(true);
            }
        }
        let (s, _) = changed_and_synced(&server, |pim, _| pim.deleted_task_lists.push(format!("{}{list}", server.base)));
        assert_eq!(s.deleted_task_lists.len(), 1, "{list}: tried once");
        assert!(!s.errors.is_empty(), "{list}: said");
        let d = server.data.lock().unwrap();
        assert!(!d.log.iter().any(|l| l.starts_with("DELETE")), "{list}: {:?}", d.log);
        assert!(d.items.contains_key(&format!("{CAL}e1.ics")));
    }
}

/// A task made a subtask here goes to the server naming its parent as Nextcloud's Tasks reads
/// it (`RELATED-TO;RELTYPE=PARENT`), and reads back under it.
#[test]
fn a_subtask_made_here_is_stored() {
    let server = server_with_tasks();
    let (s, _) = changed_and_synced(&server, |pim, tasks| {
        let mut sub = StoredTask { task: task("sub", "Oat milk"), list: tasks.to_string(), dirty: true, ..Default::default() };
        assert!(sub.task.set_parent(Some("t1")));
        pim.tasks.push(sub);
    });
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let stored = server.data.lock().unwrap().items[&format!("{TASKS}sub.ics")].1.clone();
    assert!(stored.contains("RELATED-TO;RELTYPE=PARENT:t1"), "{stored}");
    let read = s.list_tasks.iter().find(|t| t.task.uid == "sub").unwrap();
    assert_eq!(read.task.parent().as_deref(), Some("t1"));
}
