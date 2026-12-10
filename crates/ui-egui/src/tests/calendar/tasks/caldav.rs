//! Gap 14: tasks and task lists on a CalDAV server changed from Tasks: a time of day on a task's
//! days in its form; a task list renamed and deleted from its right-click menu; a subtask made
//! from a task's menu, and a task put under another in its form.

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

/// A CalDAV task's right-click menu has New subtask, whose form makes a task under it in its
/// list; a task's form puts it under another of its list, never under itself or one under it,
/// and back under none. A task kept on this computer has neither.
#[test]
fn subtasks_are_made_and_moved_from_tasks() {
    let (mut a, id) = with_errands("subtasks-ui", (NOW / 86_400 + 3) * 86_400);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let at = drawn_at(&ctx, &mut a, "Post the parcel");
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, Modifiers::NONE);
    let new = drawn_at(&ctx, &mut a, "New subtask");
    click(&ctx, &mut a, new);
    let Some(Dialog::Task(f)) = a.ui.dialog.as_mut() else { panic!("the form") };
    assert_eq!((f.parent.as_str(), f.list.as_str(), f.uid.is_none()), ("t1", ERRANDS, true));
    f.title = "Buy stamps".into();
    let p = f.params();
    assert_eq!((p["parent"].as_str(), p["list"].as_str()), (Some("t1"), Some(ERRANDS)));
    a.act(crate::Action::Submit("task.create", p));
    assert!(a.ui.dialog.is_none(), "saved");
    let stamps = a.session.tasks("stamps").first().map(|r| (r.task.uid.clone(), r.task.parent(), r.list.to_string())).expect("made");
    assert_eq!((stamps.1.as_deref(), stamps.2.as_str()), (Some("t1"), ERRANDS));

    // The parcel's form: under neither itself nor the stamps, which are under it.
    let Some(Dialog::Task(f)) = Dialog::open_task(&a.session, "t1") else { panic!("its form") };
    assert!(f.parents.iter().all(|p| p.1 != "t1" && p.1 != stamps.0), "{:?}", f.parents);
    // The stamps' form: under the parcel now; under none once saved so.
    let Some(Dialog::Task(mut f)) = Dialog::open_task(&a.session, &stamps.0) else { panic!("its form") };
    assert_eq!(f.parent, "t1");
    assert!(f.parents.iter().any(|p| p.1 == "t1"));
    a.ui.dialog = Some(Dialog::Task(f.clone()));
    drawn_at(&ctx, &mut a, "Subtask of");
    f.parent.clear();
    a.act(crate::Action::Submit("task.update", f.params()));
    assert_eq!(a.session.find_task(&stamps.0).unwrap().task.parent(), None);
    assert!(a.session.pim[&id].tasks.iter().find(|t| t.task.uid == stamps.0).is_some_and(|t| t.dirty));

    // Kept on this computer: no New subtask, no Subtask of.
    let here = a.session.tasks("").iter().find(|t| t.list.is_empty()).map(|t| (t.task.uid.clone(), t.task.title.clone())).expect("a sample task");
    let at = drawn_at(&ctx, &mut a, &here.1);
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, Modifiers::NONE);
    drawn_at(&ctx, &mut a, "Open");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    assert!(!named(&ctx, &mut a, size).iter().any(|n| n.label.as_deref() == Some("New subtask")));
    let Some(Dialog::Task(f)) = Dialog::open_task(&a.session, &here.0) else { panic!("its form") };
    assert!(f.params().get("parent").is_none());
}

/// A task under an item that isn't a task of its list (another program's note, or a task deleted
/// elsewhere) stays under it when its form is saved with another change: its Subtask of says so,
/// and the form sends no parent (it took the task out from under it, on the server too).
#[test]
fn a_parent_not_in_the_list_is_kept_by_the_form() {
    let (mut a, id) = with_errands("subtask-parent-kept", (NOW / 86_400 + 3) * 86_400);
    a.run("task.create", json!({"title": "Buy stamps", "account": id, "list": ERRANDS}));
    let p = a.session.pim.get_mut(&id).expect("its tasks");
    let t1 = p.tasks.iter_mut().find(|t| t.task.uid == "t1").expect("the parcel");
    t1.task.extra.push("RELATED-TO:journal-1".into());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.ui.dialog = Dialog::open_task(&a.session, "t1");
    drawn_at(&ctx, &mut a, "Subtask of");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    assert!(drawn_text(&ctx, &mut a, size).iter().any(|d| d.text == "An item not in this list" && d.seen()));
    let Some(Dialog::Task(f)) = a.ui.dialog.as_mut() else { panic!("the form") };
    assert_eq!(f.parent, "journal-1");
    f.title = "Post the parcel today".into();
    let p = f.params();
    assert!(p.get("parent").is_none(), "{p}");
    a.act(crate::Action::Submit("task.update", p));
    let t = a.session.find_task("t1").unwrap().task;
    assert_eq!((t.title.as_str(), t.parent().as_deref()), ("Post the parcel today", Some("journal-1")));
}

/// New subtask on a task of a colleague's list the user may write to: the subtask is made there,
/// under it (the form put it in the user's own default list, under nothing).
#[test]
fn a_subtask_of_a_colleagues_task_is_made_in_their_list() {
    let (mut a, id) = with_errands("subtask-shared-list", (NOW / 86_400 + 3) * 86_400);
    for l in a.session.pim.get_mut(&id).unwrap().task_lists.iter_mut() {
        l.foreign = true;
    }
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let at = drawn_at(&ctx, &mut a, "Post the parcel");
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, Modifiers::NONE);
    let new = drawn_at(&ctx, &mut a, "New subtask");
    click(&ctx, &mut a, new);
    drawn_at(&ctx, &mut a, "Subtask of");
    let Some(Dialog::Task(f)) = a.ui.dialog.as_mut() else { panic!("the form") };
    f.title = "Buy stamps".into();
    let p = f.params();
    assert_eq!((p["parent"].as_str(), p["list"].as_str()), (Some("t1"), Some(ERRANDS)), "{p}");
    a.act(crate::Action::Submit("task.create", p));
    let made = a.session.tasks("stamps").first().map(|r| (r.task.parent(), r.list.to_string())).expect("made");
    assert_eq!((made.0.as_deref(), made.1.as_str()), (Some("t1"), ERRANDS));
}

/// A list of as many tasks as an account keeps, each under the one before (a broken or hostile
/// server's): the forms of a new task and of its tasks open at once, the first under none of
/// the others and the last under any but itself. (Walked up from every task it froze the app.)
#[test]
fn a_long_chain_of_subtasks_opens_their_forms_at_once() {
    let (mut a, id) = with_errands("subtask-chain", (NOW / 86_400 + 3) * 86_400);
    let n = 10_000;
    let p = a.session.pim.get_mut(&id).unwrap();
    p.tasks.retain(|t| t.list != ERRANDS);
    for i in 0..n {
        let mut task = Task { uid: format!("c{i}"), title: format!("Step {i}"), ..Default::default() };
        if i > 0 {
            task.extra.push(format!("RELATED-TO:c{}", i - 1));
        }
        p.tasks.push(StoredTask { task, list: ERRANDS.into(), href: format!("{ERRANDS}c{i}.ics"), ..Default::default() });
    }
    let new = crate::pim_dialogs::TaskForm::new(&a.session, None);
    assert_eq!(new.parents.len(), n);
    let Some(Dialog::Task(first)) = Dialog::open_task(&a.session, "c0") else { panic!("its form") };
    assert!(first.parents.is_empty(), "every other one is under it");
    let Some(Dialog::Task(last)) = Dialog::open_task(&a.session, &format!("c{}", n - 1)) else { panic!("its form") };
    assert_eq!(last.parents.len(), n - 1);
}

/// A CalDAV task's time boxes are named for a screen reader, Start time and Due time, filled in
/// or not: their placeholder, No time, named both alike (and still, once a time was typed).
#[test]
fn a_tasks_time_boxes_are_named() {
    let (mut a, _) = with_errands("task-time-names", (NOW / 86_400 + 3) * 86_400);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let Some(Dialog::Task(mut f)) = Dialog::open_task(&a.session, "t1") else { panic!("its form") };
    f.start = f.due.clone();
    f.due_time = "17:30".into();
    a.ui.dialog = Some(Dialog::Task(f));
    drawn_at(&ctx, &mut a, "Start time");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let boxes: Vec<(Option<String>, Option<String>)> = named(&ctx, &mut a, size)
        .into_iter()
        .filter(|n| n.role == egui::accesskit::Role::TextInput && n.label.as_deref().is_some_and(|l| l.ends_with(" time")))
        .map(|n| (n.label, n.value))
        .collect();
    assert!(
        boxes.contains(&(Some("Start time".into()), Some(String::new()))) && boxes.contains(&(Some("Due time".into()), Some("17:30".into()))),
        "{boxes:?}"
    );
}
