//! Gap 14: tasks and task lists on a CalDAV server changed from Tasks: a time of day on a task's
//! days in its form; a task list renamed and deleted from its right-click menu.

use mailcraft_engine::model::pim::{DavSync, StoredTask, Task, TaskList};

use super::*;

const HOME: &str = "https://dav.example.org/cal/zoe/";
const ERRANDS: &str = "https://dav.example.org/cal/zoe/errands/";

/// An app with a CalDAV account whose server has a task list, Errands, with a task due on
/// `due` (a day, UTC midnight): the app, the account and the task's uid.
fn with_errands(name: &str, due: i64) -> (MailApp, String) {
    let (mut a, _) = app(name);
    a.run("account.add", json!({"email": "zoe@example.org", "username": "zoe", "password": "pw", "dav": "https://dav.example.org/"}));
    let id = a.session.accounts.iter().find(|x| x.config.is_calendar_only()).map(|x| x.config.id.clone()).expect("the account");
    let task = StoredTask {
        task: Task { uid: "t1".into(), title: "Post the parcel".into(), due: Some(due), ..Default::default() },
        list: ERRANDS.into(),
        href: format!("{ERRANDS}t1.ics"),
        etag: "\"1\"".into(),
        ..Default::default()
    };
    let sync = DavSync {
        caldav_home: Some(HOME.into()),
        task_lists: Some(vec![TaskList { id: ERRANDS.into(), name: "Errands".into(), tasks_only: true, ..Default::default() }]),
        list_tasks: vec![task],
        synced_task_lists: vec![ERRANDS.into()],
        checked: a.session.clock.now,
        ..Default::default()
    };
    a.session.apply(mailcraft_engine::model::Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    a.run("view.tasks", json!({}));
    (a, id)
}

/// A task in a CalDAV task list: its form has a box for each day's time of day, typed on the
/// clock File › Options sets and saved with the task; emptied, the day alone again. A task kept
/// on this computer has none, and its form sends none.
#[test]
fn a_tasks_time_of_day_is_typed_in_its_form() {
    let due = (NOW / 86_400 + 3) * 86_400;
    let (mut a, _) = with_errands("task-time-form", due);
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    a.ui.dialog = Dialog::open_task(&a.session, "t1");
    drawn_text(&ctx, &mut a, size);
    let form = drawn_text(&ctx, &mut a, size);
    assert!(form.iter().any(|d| d.text == "No time" && d.seen()), "{:?}", form.iter().map(|d| d.text.as_str()).collect::<Vec<_>>());
    let Some(Dialog::Task(f)) = &mut a.ui.dialog else { panic!("the form") };
    f.due_time = "5:30 PM".into();
    let p = f.params();
    assert_eq!((p["dueTime"].as_str(), p.get("startTime")), (Some("17:30"), None), "no start day, no start time: {p}");
    a.act(crate::Action::Submit("task.update", p));
    assert!(a.ui.dialog.is_none(), "saved");
    let t = a.session.find_task("t1").unwrap().task;
    assert_eq!(t.due_at(), a.session.clock.utc(due).checked_add(17 * 3600 + 1800));
    let Some(Dialog::Task(mut f)) = Dialog::open_task(&a.session, "t1") else { panic!("the form again") };
    assert_eq!(f.due_time, "17:30");
    f.due_time.clear();
    a.act(crate::Action::Submit("task.update", f.params()));
    assert_eq!(a.session.find_task("t1").unwrap().task.due_at(), None, "the day alone");

    // Kept on this computer: no box, no time sent.
    let here = a.session.tasks("").iter().find(|t| t.list.is_empty()).map(|t| t.task.uid.clone()).expect("a sample task");
    a.ui.dialog = Dialog::open_task(&a.session, &here);
    drawn_text(&ctx, &mut a, size);
    assert!(!drawn_text(&ctx, &mut a, size).iter().any(|d| d.text == "No time" && d.seen()));
    let Some(Dialog::Task(f)) = &a.ui.dialog else { panic!("its form") };
    assert!(f.params().get("dueTime").is_none());
}

/// The centre of the control a screen reader names `text` in the next frame (the last of them:
/// a menu's is drawn over the rest).
fn drawn_at(ctx: &egui::Context, a: &mut MailApp, text: &str) -> egui::Pos2 {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    // Settled: the first frames still move the panes.
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    let all = named(ctx, a, size);
    let at = all.iter().rev().filter(|n| n.label.as_deref() == Some(text) && !n.disabled).find_map(Named::centre);
    at.unwrap_or_else(|| panic!("no {text}: {:?}", all.iter().filter_map(Named::name).collect::<Vec<_>>()))
}

/// A task list's right-click menu renames it, in a dialog with its name in it, and deletes it,
/// asked first; the server's own calendar that takes tasks too isn't offered for deleting.
#[test]
fn a_task_list_is_renamed_and_deleted_from_its_menu() {
    let (mut a, id) = with_errands("task-list-menu", (NOW / 86_400 + 3) * 86_400);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let at = drawn_at(&ctx, &mut a, "Errands");
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, Modifiers::NONE);
    let rename = drawn_at(&ctx, &mut a, "Rename…");
    drawn_at(&ctx, &mut a, "Delete task list…");
    click(&ctx, &mut a, rename);
    let Some(Dialog::TaskListName { rename: Some(list), name, .. }) = a.ui.dialog.as_mut() else { panic!("its dialog") };
    assert_eq!((list.as_str(), name.as_str()), (ERRANDS, "Errands"));
    *name = "Chores".into();
    let ok = drawn_at(&ctx, &mut a, "Rename");
    click(&ctx, &mut a, ok);
    assert!(a.ui.dialog.is_none(), "closed");
    assert_eq!(a.session.pim[&id].task_lists[0].name, "Chores");
    assert_eq!(a.session.pim[&id].renamed_task_lists, [(ERRANDS.to_string(), "Chores".to_string())]);

    let at = drawn_at(&ctx, &mut a, "Chores");
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, Modifiers::NONE);
    let delete = drawn_at(&ctx, &mut a, "Delete task list…");
    click(&ctx, &mut a, delete);
    assert!(matches!(&a.ui.dialog, Some(Dialog::DeleteTaskList { list, .. }) if list == ERRANDS), "asked first");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let said = "The task list and all its tasks will be deleted on the server for good. This can't be undone.";
    assert!(drawn_text(&ctx, &mut a, size).iter().any(|d| d.text == said && d.seen()));
    let ok = drawn_at(&ctx, &mut a, "Delete");
    click(&ctx, &mut a, ok);
    assert!(a.ui.dialog.is_none(), "closed");
    assert!(a.session.pim[&id].task_lists.is_empty() && a.session.find_task("t1").is_none());
    assert_eq!(a.session.pim[&id].deleted_task_lists, [ERRANDS]);
}

/// A calendar that takes tasks as well as events: renamed from its menu, never deleted there.
#[test]
fn a_calendar_with_tasks_is_not_deleted_from_tasks() {
    let (mut a, id) = with_errands("task-list-calendar", (NOW / 86_400 + 3) * 86_400);
    for l in a.session.pim.get_mut(&id).unwrap().task_lists.iter_mut() {
        l.tasks_only = false;
    }
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let at = drawn_at(&ctx, &mut a, "Errands");
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, Modifiers::NONE);
    drawn_at(&ctx, &mut a, "Rename…");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    assert!(!named(&ctx, &mut a, size).iter().any(|n| n.label.as_deref() == Some("Delete task list…")));
}
