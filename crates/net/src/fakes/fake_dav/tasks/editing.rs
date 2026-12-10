//! Gap 14: tasks and task lists changed here, against the in-memory server: a time of day on a
//! task's days, a subtask, a list renamed and one deleted.

use super::*;

/// A sync of the server with what the engine keeps after its first one, changed by `change`.
fn changed_and_synced(server: &Server, change: impl FnOnce(&mut Pim, &str)) -> (mailcraft_model::pim::DavSync, Pim) {
    let dav = Dav::new(USER, PASSWORD);
    let mut pim = pim_at(server);
    let first = sync(&dav, &AT, &pim, 100, Zone::UTC).unwrap();
    kept_after(&mut pim, &first);
    change(&mut pim, &format!("{}{TASKS}", server.base));
    let s = sync(&dav, &AT, &pim, 200, Zone::UTC).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    (s, pim)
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
    let d = server.data.lock().unwrap();
    let timed = &d.items[&format!("{TASKS}t1.ics")].1;
    assert!(timed.contains("DTSTART:20270115T090000Z") && timed.contains("DUE:20270115T170000Z"), "{timed}");
    let alone = &d.items[&format!("{CAL}t2.ics")].1;
    assert!(alone.contains("DUE;VALUE=DATE:20270115") && !alone.contains("DUE:"), "{alone}");
    drop(d);
    let read = s.list_tasks.iter().find(|t| t.task.uid == "t1").unwrap();
    assert_eq!((read.task.start_at(), read.task.due_at()), (Some(day + 9 * 3600), Some(day + 17 * 3600)));
}
