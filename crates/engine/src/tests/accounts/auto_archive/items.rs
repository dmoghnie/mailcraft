//! Engine tests: old calendar items and completed tasks archived with the old mail (gap 8), by
//! Clean up old items of the whole mailbox and by AutoArchive's default settings, or deleted for
//! good with it. Only mail was archived before: the calendar and tasks stayed as they were.

use mailcraft_model::ical::CalEvent;
use mailcraft_model::pim::{CalendarInfo, ItemPlace, LOCAL, OldItems, StoredEvent, StoredTask, Task, TaskStatus};

use super::*;

/// The account's calendar on its server.
const HOME: &str = "https://dav.example.org/zoe/home/";

/// The account's calendar and tasks: an old meeting on the server, an old one here and one to
/// come; a task done long ago and one still open.
fn put_items(s: &mut Session, id: &str) {
    let event = |calendar: &str, uid: &str, start: i64, href: &str| StoredEvent {
        calendar: calendar.into(),
        href: href.into(),
        event: CalEvent { uid: uid.into(), summary: uid.into(), start, end: start + 3600, ..Default::default() },
        ..Default::default()
    };
    let task = |uid: &str, completed: Option<i64>| StoredTask {
        task: Task {
            uid: uid.into(),
            status: if completed.is_some() { TaskStatus::Completed } else { TaskStatus::InProgress },
            completed,
            ..Default::default()
        },
        href: if completed.is_some() { format!("{HOME}{uid}.ics") } else { String::new() },
        ..Default::default()
    };
    let p = s.pim_mut(id);
    p.calendars.push(CalendarInfo { id: HOME.into(), name: "Home".into(), ..Default::default() });
    p.events = vec![
        event(HOME, "old-meeting", NOW - 400 * DAY, &format!("{HOME}old-meeting.ics")),
        event(LOCAL, "old-here", NOW - 400 * DAY, ""),
        event(LOCAL, "next", NOW + DAY, ""),
    ];
    p.tasks = vec![task("done", Some(NOW - 400 * DAY)), task("open", None)];
}

fn uids(s: &Session, id: &str) -> (Vec<String>, Vec<String>) {
    let p = &s.pim[id];
    (p.events.iter().map(|e| e.event.uid.clone()).collect(), p.tasks.iter().map(|t| t.task.uid.clone()).collect())
}

fn place(place: &str, uid: &str) -> ItemPlace {
    ItemPlace { place: place.into(), uid: uid.into(), sum: 0 }
}

/// The archive's file written, with `items` in it as they are now.
fn archived(s: &mut Session, id: &str, items: OldItems) {
    let items = s.pim[id].summed(items);
    archived_as(s, id, items);
}

/// The archive's file written, with `items` in it as the worker named them.
fn archived_as(s: &mut Session, id: &str, items: OldItems) {
    s.apply(Event::Archived {
        account: id.into(),
        path: "C:/Mail/archive.pst".into(),
        messages: 0,
        archived: Vec::new(),
        items,
        skipped: 0,
        folders_skipped: 0,
        done: true,
        error: None,
    });
}

/// Clean up old items of the whole mailbox asks for the old calendar items and completed tasks
/// too, a folder's alone doesn't; once the file has them they leave the account, those on the
/// server deleted there; one changed since it was written (no longer old) stays.
#[test]
fn clean_up_of_the_mailbox_takes_old_calendar_items_and_completed_tasks() {
    let (mut s, id, _) = mailbox("items-clean-up");
    put_items(&mut s, &id);
    let before = NOW - 365 * DAY;
    s.run("dataFile.archive", &json!({"path": "C:/Mail/archive.pst", "before": before, "folder": "INBOX"})).unwrap();
    searched(&mut s);
    assert!(matches!(s.take_jobs().as_slice(), [Job::ArchivePst { items: false, .. }]), "a folder's mail alone");
    archived(&mut s, &id, OldItems::default());
    s.notices.clear();

    s.run("dataFile.archive", &json!({"path": "C:/Mail/archive.pst", "before": before})).unwrap();
    searched(&mut s);
    assert!(matches!(s.take_jobs().as_slice(), [Job::ArchivePst { items: true, .. }]));
    let items = OldItems { events: vec![place(HOME, "old-meeting"), place(LOCAL, "old-here"), place(LOCAL, "next")], tasks: vec![place("", "done")] };
    archived(&mut s, &id, items);
    assert_eq!(uids(&s, &id), (vec!["next".to_string()], vec!["open".to_string()]), "the one to come stays");
    let deleted: Vec<&str> = s.pim[&id].deleted.iter().map(|t| t.href.as_str()).collect();
    assert_eq!(deleted, [format!("{HOME}old-meeting.ics"), format!("{HOME}done.ics")], "deleted on the server too");
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "the server told");
    assert!(s.notices.iter().any(|n| n.text == "3 calendar items and tasks archived to archive.pst"), "{:?}", s.notices);
    assert!(!s.notices.iter().any(|n| n.text.contains("No mail old enough")), "{:?}", s.notices);
}

/// AutoArchive takes them by its default settings: with the group of the folders that follow
/// those, else in a group of their own, which needs no search of the server; set to delete, they
/// go for good with the old mail.
#[test]
fn autoarchive_takes_them_by_its_default_settings() {
    let (mut s, id, _) = mailbox("items-auto");
    put_items(&mut s, &id);
    // The file not opened once written: it would be being read in when AutoArchive runs again.
    s.run("autoArchive.set", &json!({"everyDays": 14, "olderThan": 6, "unit": "months", "path": "C:/Mail/archive.pst", "show": false})).unwrap();
    s.run("autoArchive.folder", &json!({"account": id, "folder": "Sent", "archive": "off"})).unwrap();
    s.run("autoArchive.folder", &json!({"account": id, "folder": "INBOX/Projects", "archive": "off"})).unwrap();
    assert_eq!(s.run("autoArchive.run", &json!({})).unwrap()["groups"], 1);
    assert_eq!(searched(&mut s), ["INBOX"]);
    assert!(matches!(s.take_jobs().as_slice(), [Job::ArchivePst { items: true, .. }]), "with the Inbox's group");
    archived(&mut s, &id, OldItems { events: vec![place(LOCAL, "old-here")], tasks: Vec::new() });
    assert_eq!(uids(&s, &id).0, ["old-meeting", "next"]);

    // No folder follows the default settings: a group of their own, written at once.
    s.take_jobs();
    s.run("autoArchive.folder", &json!({"account": id, "folder": "INBOX", "archive": "off"})).unwrap();
    assert_eq!(s.run("autoArchive.run", &json!({})).unwrap()["groups"], 1);
    let jobs = s.take_jobs();
    assert!(matches!(jobs.as_slice(), [Job::ArchivePst { folders, only: true, items: true, .. }] if folders.is_empty()), "{jobs:?}");
    archived(&mut s, &id, OldItems { events: vec![place(HOME, "old-meeting")], tasks: vec![place("", "done")] });
    assert_eq!(uids(&s, &id), (vec!["next".to_string()], vec!["open".to_string()]));
    assert!(!s.auto_archive_running());

    // Nothing old left: no group for them.
    assert_eq!(s.run("autoArchive.run", &json!({})).unwrap()["groups"], 0);
}

/// Set to delete old mail, AutoArchive deletes them for good too, with no file.
#[test]
fn autoarchive_set_to_delete_deletes_them() {
    let (mut s, id, _) = mailbox("items-auto-delete");
    put_items(&mut s, &id);
    s.run("autoArchive.set", &json!({"everyDays": 14, "olderThan": 6, "unit": "months", "delete": true})).unwrap();
    for folder in ["INBOX", "INBOX/Projects", "Sent"] {
        s.run("autoArchive.folder", &json!({"account": id, "folder": folder, "archive": "off"})).unwrap();
    }
    assert_eq!(s.run("autoArchive.run", &json!({})).unwrap()["groups"], 1);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::ArchivePst { .. } | Job::SearchServer { .. })), "{jobs:?}");
    assert_eq!(uids(&s, &id), (vec!["next".to_string()], vec!["open".to_string()]));
    assert!(s.notices.iter().any(|n| n.text == "3 old calendar items and tasks deleted"), "{:?}", s.notices);
    assert!(!s.auto_archive_running());
}

/// An item edited while the file was written (still old: notes added to a task done long ago,
/// a sync bringing the organizer's newer old meeting) stays in the account as it is now, and on
/// the server: the file has it as it was before. What's unchanged leaves.
#[test]
fn an_item_changed_while_the_file_is_written_stays() {
    let (mut s, id, _) = mailbox("items-changed");
    put_items(&mut s, &id);
    let before = NOW - 365 * DAY;
    s.run("dataFile.archive", &json!({"path": "C:/Mail/archive.pst", "before": before})).unwrap();
    searched(&mut s);
    assert!(matches!(s.take_jobs().as_slice(), [Job::ArchivePst { items: true, .. }]));
    // What the worker read as it started, and named once the file had it.
    let named = s.pim[&id].summed(s.pim[&id].old_items(before));
    let p = s.pim_mut(&id);
    p.tasks[0].task.notes = "Notes added".into();
    p.events[0].event.description = "The organizer's agenda".into();
    p.events[0].etag = "\"2\"".into();
    archived_as(&mut s, &id, named);
    let (events, tasks) = uids(&s, &id);
    assert_eq!(events, ["old-meeting", "next"]);
    assert_eq!(tasks, ["done", "open"]);
    assert_eq!(s.pim[&id].tasks[0].task.notes, "Notes added");
    assert!(s.pim[&id].deleted.is_empty(), "nothing deleted on the server: {:?}", s.pim[&id].deleted);
}
