//! Commands: tasks (Outlook's Tasks).

use mailcraft_model::pim::{Task, TaskPriority, TaskStatus};

use super::*;
use crate::session::pim::{TaskHeading, TaskLine, TasksOrder, set_parent};

mod commitments;
mod loops;
pub(super) use commitments::commands as commitment_commands;
pub(super) use loops::commands as loop_commands;

/// What a task's params look like (create and update; update also takes its `uid`).
const TASK_PARAMS: &str = r#"{"title": string, "notes"?: string, "start"?: "YYYY-MM-DD" | "" (none), "due"?: "YYYY-MM-DD" | "" (none), "startTime"?: "HH:MM" | "" (the day alone), "dueTime"?: "HH:MM" | "" (a CalDAV task list's tasks: a start day without a time beside a due time starts at the start of its day), "status"?: "notStarted"|"inProgress"|"completed"|"waiting"|"deferred", "percent"?: 0-100, "priority"?: "low"|"normal"|"high", "categories"?: [string] | "Work, Clients", "reminder"?: "YYYY-MM-DDTHH:MM" | "none", "repeat"?: "daily"|"weekly"|"monthly"|"yearly"|RRULE|"none", "account"?: string, "list"?: string (a task list's id, from task.lists; else the account's default), "message"?: string (task.create: the Message-ID of the message it's made from, kept as its link but in an Exchange account), "parent"?: string (a CalDAV task's: the uid of a task in its list to go under, never one under it; task.create puts it in that task's list) | "" (none)}"#;

fn has_task(s: &Session) -> Option<&'static str> {
    if s.pim.values().any(|p| !p.tasks.is_empty()) { None } else { Some("there are no tasks") }
}

/// A task as commands answer it.
fn task_json(account: &str, list: &str, t: &Task) -> Value {
    json!({
        "uid": t.uid, "account": account, "list": list, "title": t.title, "notes": t.notes, "start": t.start, "due": t.due,
        "completed": t.completed, "status": t.status.code(), "percent": t.percent, "priority": t.priority.code(),
        "startAt": t.start_at(), "dueAt": t.due_at(), "categories": t.categories, "reminder": t.reminder, "repeat": t.rrule, "modified": t.modified,
        "parent": t.parent(), "message": t.message_id(),
    })
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        // Outlook's key for Tasks.
        CommandSpec::new("view.tasks", "Tasks", "Navigation", |s, _| set_module(s, crate::Module::Tasks)).agents_free(MOVES).key("Mod+4"),
        CommandSpec::new("task.list", "Tasks", "Tasks", |s, v| {
            let list: Vec<Value> = s.tasks(p::str(v, "query").unwrap_or("")).iter().map(|r| task_json(r.account, r.list, r.task)).collect();
            Ok(json!({"tasks": list}))
        }).agents_free(READS)
        .params(r#"{"query"?: string (words of its title, notes or categories)}"#),
        // The server's task lists (issue #201).
        CommandSpec::new("task.lists", "Task lists", "Tasks", |s, _| {
            let lists: Vec<Value> = s
                .task_lists()
                .into_iter()
                .map(|(account, l)| {
                    let default = s.pim.get(account).and_then(|p| p.default_task_list()).is_some_and(|d| d.id == l.id);
                    json!({"account": account, "id": l.id, "name": l.name, "readOnly": l.read_only, "default": default})
                })
                .collect();
            Ok(json!({"lists": lists}))
        }).agents_free(READS),
        CommandSpec::new("task.create", "New task", "Tasks", |s, v| {
            let mut t = task_from(s, v, Task::default())?;
            // Made from a message (issue #325): linked to it where the link is kept.
            if let Some(id) = p::str(v, "message").filter(|_| s.task_keeps_link(p::str(v, "account"))) {
                t.set_message(id);
            }
            // A subtask (gap 14): in its parent's account, and list unless another is named.
            if let Some(parent) = parent_param(v)?.flatten() {
                let r = s.find_task_in(p::str(v, "account"), parent).ok_or_else(|| CmdError::Params(format!("no task `{}`", short(parent))))?;
                let list = p::str(v, "list").map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&r.list).to_string();
                let uid = s.subtask_parent(&r.account, &list, None, parent)?;
                set_parent(&mut t, Some(&uid))?;
                return s.create_task_in(Some(&r.account), Some(&list), t);
            }
            s.create_task_in(p::str(v, "account"), p::str(v, "list"), t)
        }).on_shown_account()
        .params(TASK_PARAMS)
        .when(has_mail_account),
        CommandSpec::new("task.update", "Edit task", "Tasks", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            let found = s.find_task(&uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
            let mut t = task_from(s, v, found.task)?;
            // Under another task, or none (gap 14): one of the list it's in, or goes to.
            match parent_param(v)? {
                Some(Some(parent)) => {
                    let list = p::str(v, "list").map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&found.list);
                    let parent = s.subtask_parent(&found.account, list, Some(&uid), parent)?;
                    set_parent(&mut t, Some(&parent))?;
                }
                Some(None) => set_parent(&mut t, None)?,
                None => {}
            }
            // Into another task list first (issue #201): stored there, deleted from the one it was
            // in. A list it can't go to refuses the whole change, nothing of it saved.
            if let Some(list) = p::str(v, "list").map(str::trim).filter(|l| !l.is_empty()) {
                s.move_task(&uid, list)?;
            }
            s.update_task(None, &uid, |x| *x = t)
        })
        .params(r#"{"uid": string, … as task.create (what's not given stays; "list" moves it)}"#)
        .when(has_task)
        // What the user wrote replaced or cleared, with no Undo (found in the twenty-second review).
        .asks(),
        // Dragged to another heading, as Outlook's groups take it (issue #325).
        CommandSpec::new("task.regroup", "Move to another heading", "Tasks (a task dragged)", |s, v| {
            let uid = p::req_str(v, "uid")?.to_string();
            let change = s.task_regrouped(&uid, p::str(v, "from"), p::req_str(v, "group")?)?;
            if change.as_object().is_none_or(serde_json::Map::is_empty) {
                return Ok(json!({"uid": uid, "changed": false}));
            }
            // Done: a repeating one goes on to its next time.
            if p::str(&change, "status") == Some("completed") {
                return s.complete_task(None, &uid, true);
            }
            if let Some(list) = p::str(&change, "list") {
                s.move_task(&uid, list)?;
            }
            let before = s.find_task(&uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?.task;
            let t = task_from(s, &change, before)?;
            s.update_task(None, &uid, |x| *x = t)
        })
        .params(r#"{"uid": string, "group": string (a heading's key, from task.lines), "from"?: string (the heading it's under now: the category it leaves; else every one)} (it takes the heading's status, priority, category, task list or due day)"#)
        .when(has_task)
        // As task.update.
        .asks(),
        CommandSpec::new("task.complete", "Mark complete", "Tasks", |s, v| {
            s.complete_task(None, p::req_str(v, "uid")?, p::bool(v, "done").unwrap_or(true))
        })
        .params(r#"{"uid": string, "done"?: bool (default true; false takes it back up)}"#)
        .when(has_task),
        CommandSpec::new("task.delete", "Delete task", "Tasks", |s, v| s.delete_task(None, p::req_str(v, "uid")?))
            .params(r#"{"uid": string}"#)
            .when(has_task)
            // Gone for good, from the server too: no Undo (found in the eighteenth review: unasked).
            .asks(),
        CommandSpec::new("task.arrange", "Arrange tasks", "Tasks › Arrange by", |s, v| {
            let by = p::req_str(v, "by")?;
            let codes: Vec<&str> = TasksOrder::ALL.iter().map(|o| o.code()).collect();
            s.prefs.tasks_order =
                TasksOrder::from_code(by).ok_or_else(|| CmdError::Params(format!("`by` is {}, not `{by}`", codes.join(", "))))?;
            Ok(json!({"by": s.prefs.tasks_order.code()}))
        }).agents_free(LOOKS)
        .setting("tasks_order")
        .params(r#"{"by": "due"|"priority"|"title"|"modified"|"categories"|"status"|"list" (all but title and modified under headings)}"#),
        // Outlook's views of Tasks (issue #325).
        CommandSpec::new("task.view", "Change view", "Tasks", |s, v| s.set_tasks_view(p::req_str(v, "view")?)).agents_free(LOOKS)
            .setting("tasks_view,tasks_hide_done")
            .params(r#"{"view": "all"|"active"|"next7Days"|"overdue"|"completed"}"#),
        CommandSpec::new("task.hideDone", "Hide completed tasks", "Tasks › View", |s, v| {
            let on = p::bool(v, "on").unwrap_or(s.tasks_view_code() != "active");
            s.set_tasks_view(if on { "active" } else { "all" })?;
            Ok(json!({"on": on}))
        }).agents_free(LOOKS)
        .setting("tasks_view,tasks_hide_done")
        .params(r#"{"on"?: bool (default: the other way)} (Active tasks, or All tasks)"#),
        // The task list's headings folded (issue #325), as the message list's.
        CommandSpec::new("task.foldGroup", "Collapse this group", "Tasks (a heading)", |s, v| {
            s.fold_task_group(p::req_str(v, "group")?, p::bool(v, "folded"))
        }).agents_free(MOVES)
        .params(r#"{"group": string (a heading's key, from task.lines), "folded"?: bool (default: the other way)}"#),
        CommandSpec::new("task.foldAll", "Collapse all groups", "Tasks (a heading)", |s, v| s.fold_task_groups(p::bool(v, "folded").unwrap_or(true))).agents_free(MOVES)
            .params(r#"{"folded"?: bool (default true; false expands them all)}"#),
        CommandSpec::new("task.lines", "Task list", "Tasks", |s, v| {
            let lines: Vec<Value> = s
                .task_lines(p::str(v, "query").unwrap_or(""))
                .into_iter()
                .map(|l| match l {
                    TaskLine::Heading { heading, key, count, folded } => {
                        let text = match heading {
                            TaskHeading::Fixed(w) => w.to_string(),
                            TaskHeading::Category(n) | TaskHeading::Name(n) => n,
                        };
                        json!({"heading": text, "group": key, "count": count, "folded": folded})
                    }
                    TaskLine::Task { account, at, depth, subtasks } => {
                        let t = s.pim.get(&account).and_then(|p| p.tasks.get(at));
                        json!({"uid": t.map(|t| t.task.uid.clone()), "title": t.map(|t| t.task.title.clone()), "depth": depth,
                            "subtasks": subtasks.map(|(done, of)| json!({"done": done, "of": of}))})
                    }
                })
                .collect();
            Ok(json!({"by": s.prefs.tasks_order.code(), "view": s.tasks_view_code(), "lines": lines}))
        }).agents_free(READS)
        .params(r#"{"query"?: string} (the list as Tasks shows it: its headings, and its tasks with how deep a subtask each is)"#),
        // The message a task was made from (issue #325), in a window of its own.
        CommandSpec::new("task.openMessage", "Open the message", "Tasks", |s, v| {
            let uid = p::req_str(v, "uid")?;
            let t = s.find_task(uid).ok_or_else(|| CmdError::Params(format!("no task `{uid}`")))?;
            let id = t.task.message_id().ok_or_else(|| CmdError::Params("this task wasn't made from a message".into()))?;
            let key = s.message_by_id(&id, Some(&t.account)).ok_or_else(|| CmdError::Disabled("the message isn't on this computer".into()))?;
            s.pop_out(&key)
        })
        .params(r#"{"uid": string (a task made from a message)}"#)
        .when(has_task),
        // One task list alone, or all of them (issue #201).
        // A task list made on the server (issue #294).
        CommandSpec::new("task.newList", "New task list", "Tasks", |s, v| s.new_task_list(p::str(v, "account"), p::req_str(v, "name")?))
            .on_shown_account()
            .params(r#"{"name": string, "account"?: string (an account with server task lists, CalDAV or Microsoft To Do; else the one on screen's)} (made at its next sync)"#),
        // A task list renamed, or deleted with its tasks (gap 14), on the server at its next sync.
        CommandSpec::new("task.renameList", "Rename task list", "Tasks (a task list)", |s, v| {
            s.rename_task_list(p::req_str(v, "list")?, p::req_str(v, "name")?)
        })
        .params(r#"{"list": string (a task list's id, from task.lists), "name": string}"#),
        CommandSpec::new("task.deleteList", "Delete task list", "Tasks (a task list)", |s, v| s.delete_task_list(p::req_str(v, "list")?))
            .params(r#"{"list": string (a task list's id, from task.lists: one of tasks alone)} (with its tasks, for good: asked about first)"#),
        CommandSpec::new("task.showList", "Show a task list", "Tasks › View", |s, v| {
            let list = p::str(v, "list").map(str::trim).filter(|l| !l.is_empty());
            if let Some(l) = list
                && !s.task_lists().iter().any(|(_, x)| x.id == l)
            {
                return Err(CmdError::Params(format!("no task list `{l}`")));
            }
            s.prefs.tasks_list = list.map(str::to_string);
            Ok(json!({"list": s.prefs.tasks_list}))
        }).agents_free(MOVES)
        .params(r#"{"list"?: string (a task list's id, from task.lists; none or empty: every task)}"#),
        // What a deal of the business hub links to, opened as an answer's link opens it.
        CommandSpec::new("hub.open", "Open what a deal links to", "Tasks › Deals", open_deal_link)
            .params(r#"{"deal": string (its uid), "link"?: number (its task or conversation, from 0), "contact"?: true (the person it's with)} → {"key"} a message, {"task"} or {"person"} for the window to open"#)
            .when(|s| if s.hub.deals().is_empty() { Some("there are no deals") } else { None }),
        // A deal made, changed or closed by hand (the form in Tasks › Deals), as MailCraft's AI
        // and agents change deals: a change to one there is can be undone; none is deleted.
        CommandSpec::new("hub.save", "Save a deal", "Tasks › Deals", |s, v| s.save_deal(v))
            .params(r#"{"deal"?: string (its uid; none: a new deal), "title"?: string (a new deal's is required), "organisation"?: string, "contact"?: {"account": string, "uid": string} | null (the person it's with, one of the contacts), "stage"?: "lead"|"proposal"|"won"|"lost" (won or lost closes it), "value"?: string (an amount, such as 12500.00; "" for none), "currency"?: string (its three-letter code), "nextStep"?: "YYYY-MM-DD" | "", "links"?: [{"kind": "task"|"message", "account": string, "item": string (a task's uid or a message's key)}] (every link it should have; none given: they stay)} (what's given changes, the rest stays) → {"deal", "made", "changed", "undo", "closed" (won or lost now, open before), "stage"}"#)
            .when(|s| if s.hub.available() { None } else { Some("the business hub is MailCraft's on a computer") }),
    ]
}

/// `hub.open`: a deal's task, conversation or contact, gone to.
fn open_deal_link(s: &mut Session, v: &Value) -> CmdResult {
    use crate::hub::LinkKind;
    let uid = p::req_str(v, "deal")?;
    let deal = s.hub.deal(uid).cloned().ok_or_else(|| CmdError::Params(format!("no deal `{}`", uid.chars().take(80).collect::<String>())))?;
    if p::bool(v, "contact") == Some(true) {
        let c = deal.contact.ok_or_else(|| CmdError::Disabled("the deal names no one".into()))?;
        return go_to_person(s, &c.account, &c.uid);
    }
    let at = p::u64(v, "link")
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| CmdError::Params("`link` (a number from 0) or `contact` is required".into()))?;
    let link = deal.links.get(at).ok_or_else(|| CmdError::Params(format!("the deal links to {} things", deal.links.len())))?;
    match link.kind {
        LinkKind::Task => go_to_task(s, &link.account, &link.item),
        LinkKind::Message => {
            let key = mailcraft_model::MessageKey::from_id(&link.item).ok_or_else(|| CmdError::Failed("the message's key can't be read".into()))?;
            go_to_message(s, &key)
        }
    }
}

/// The task a task goes under (gap 14): a uid, `""`, `"none"` or null for none; `None` when not
/// given.
fn parent_param(v: &Value) -> Result<Option<Option<&str>>, CmdError> {
    match v.get("parent") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(x)) if matches!(x.trim(), "" | "none") => Ok(Some(None)),
        Some(Value::String(x)) => Ok(Some(Some(x.trim()))),
        Some(_) => Err(CmdError::Params("`parent` is a task's uid".into())),
    }
}

/// At most 200 characters of what was given, to say it back.
fn short(x: &str) -> String {
    x.chars().take(200).collect()
}

/// A day from params: `YYYY-MM-DD` (or a date and time: its local day), `""` or null for none;
/// `Err` for anything else. `None` when not given.
fn day_param(s: &Session, v: &Value, k: &str) -> Result<Option<Option<i64>>, CmdError> {
    match v.get(k) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(x)) if x.trim().is_empty() || x.trim() == "none" => Ok(Some(None)),
        Some(Value::String(x)) => match parse_local(x, &s.clock) {
            Some((t, true)) => Ok(Some(Some(t))),
            Some((t, false)) => Ok(Some(Some(s.clock.local(t).div_euclid(86_400).saturating_mul(86_400)))),
            None => Err(CmdError::Params(format!("`{x}` is not a date (YYYY-MM-DD)"))),
        },
        Some(_) => Err(CmdError::Params(format!("`{k}` is a date (YYYY-MM-DD)"))),
    }
}

/// A time of day from params: `HH:MM` as (hour, minute), `""`, `"none"` or null for none (the
/// day alone); `None` when not given.
fn time_param(v: &Value, k: &str) -> Result<Option<Option<(i64, i64)>>, CmdError> {
    let typed = match v.get(k) {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(None)),
        Some(Value::String(x)) if matches!(x.trim(), "" | "none") => return Ok(Some(None)),
        Some(Value::String(x)) => x.trim(),
        Some(_) => return Err(CmdError::Params(format!("`{k}` is a time of day (HH:MM)"))),
    };
    let hm = typed
        .split_once(':')
        .filter(|(h, m)| (1..=2).contains(&h.len()) && m.len() == 2)
        .and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)))
        .filter(|(h, m)| (0..24).contains(h) && (0..60).contains(m));
    hm.map(|x| Some(Some(x)))
        .ok_or_else(|| CmdError::Params(format!("`{k}` is a time of day (HH:MM), not `{}`", typed.chars().take(40).collect::<String>())))
}

/// The time a day (UTC midnight, a local day) at `hm` is, as `before` had it when that's the
/// same time of day (a server's time with seconds isn't cut to the minute).
fn at_time(s: &Session, day: i64, (h, m): (i64, i64), before: Option<i64>) -> i64 {
    let at = s.clock.utc(day.saturating_add(h * 3600 + m * 60));
    before.filter(|b| b.div_euclid(60) == at.div_euclid(60)).unwrap_or(at)
}

/// A task's start and due times of day from params (`startTime`, `dueTime`, gap 14), on the days
/// it has now. A task's start and due have a time of day both or neither (RFC 5545 §3.8.2.3):
/// a due time taken off takes the start's with it, and a start time given beside a due day alone
/// is refused, as is a time with no day (a start day beside a due time starts at the start of
/// its day: [`Session::update_task`]).
fn times_from(s: &Session, v: &Value, t: &mut Task) -> Result<(), CmdError> {
    let (start, due) = (time_param(v, "startTime")?, time_param(v, "dueTime")?);
    if start.is_none() && due.is_none() {
        return Ok(());
    }
    if let Some(hm) = start {
        let at = match (t.start, hm) {
            (Some(day), Some(hm)) => Some(at_time(s, day, hm, t.start_at())),
            (None, Some(_)) => return Err(CmdError::Params("a start time needs a start date".into())),
            (_, None) => None,
        };
        // The same time kept as it's kept (its day moved since is no change).
        if at != t.start_at() {
            t.set_start_at(at);
        }
    }
    if let Some(hm) = due {
        let at = match (t.due, hm) {
            (Some(day), Some(hm)) => Some(at_time(s, day, hm, t.due_at())),
            (None, Some(_)) => return Err(CmdError::Params("a due time needs a due date".into())),
            (_, None) => None,
        };
        // The same time kept as it's kept (its day moved since is no change).
        if at != t.due_at() {
            t.set_due_at(at);
        }
    }
    if t.start_at().is_some() && t.due.is_some() && t.due_at().is_none() {
        if matches!(start, Some(Some(_))) {
            return Err(CmdError::Params("give the due date a time too: a task's start and due have a time both or neither".into()));
        }
        if due == Some(None) {
            t.set_start_at(None);
        }
    }
    if let (Some(a), Some(b)) = (t.start_at(), t.due_at())
        && b < a
    {
        return Err(CmdError::Params("the task is due before it starts".into()));
    }
    Ok(())
}

/// A task from command params, starting from `t` (what's not given stays).
pub(crate) fn task_from(s: &Session, v: &Value, mut t: Task) -> Result<Task, CmdError> {
    if let Some(x) = p::str(v, "title") {
        t.title = x.chars().take(1_000).collect();
    }
    if let Some(x) = p::str(v, "notes") {
        t.notes = x.chars().take(100_000).collect();
    }
    if let Some(d) = day_param(s, v, "start")? {
        t.start = d;
    }
    if let Some(d) = day_param(s, v, "due")? {
        t.due = d;
    }
    // A day taken off takes its time with it.
    if t.start.is_none() {
        t.set_start_at(None);
    }
    if t.due.is_none() {
        t.set_due_at(None);
    }
    times_from(s, v, &mut t)?;
    if let Some(x) = p::str(v, "priority") {
        t.priority = TaskPriority::from_code(x).ok_or_else(|| CmdError::Params(format!("`{x}` is not low, normal or high")))?;
    }
    if let Some(n) = v.get("percent") {
        let n = n.as_u64().filter(|n| *n <= 100).ok_or_else(|| CmdError::Params("`percent` is 0 to 100".into()))?;
        t.percent = u8::try_from(n).unwrap_or(100);
        // Less than all of it: not done, whatever it was.
        if t.percent < 100 && t.is_done() {
            t.status = if t.percent > 0 { TaskStatus::InProgress } else { TaskStatus::NotStarted };
        }
    }
    if let Some(x) = p::str(v, "status") {
        let status = TaskStatus::from_code(x).ok_or_else(|| CmdError::Params(format!("`{x}` is not a task status")))?;
        // Taken out of done without a percent of its own: it starts again.
        if t.is_done() && status != TaskStatus::Completed && v.get("percent").is_none() {
            t.percent = 0;
        }
        t.status = status;
    }
    if let Some(list) = categories_param(v) {
        t.categories = list;
    }
    match v.get("reminder") {
        None => {}
        Some(Value::Null) => t.reminder = None,
        Some(Value::String(x)) if matches!(x.trim(), "" | "none") => t.reminder = None,
        Some(Value::String(x)) => match parse_local(x, &s.clock) {
            // A day alone reminds at nine in its morning, as Outlook's task reminders do by default.
            Some((day, true)) => t.reminder = Some(s.clock.utc(day.saturating_add(9 * 3600))),
            Some((at, false)) => t.reminder = Some(at),
            None => return Err(CmdError::Params(format!("`{x}` is not a date and time (YYYY-MM-DDTHH:MM)"))),
        },
        Some(_) => return Err(CmdError::Params("`reminder` is a date and time (YYYY-MM-DDTHH:MM) or none".into())),
    }
    if let Some(rule) = repeat_param(v)? {
        t.rrule = rule;
    }
    Ok(t)
}

/// Go to Tasks, for the window to open a task's form.
pub(crate) fn go_to_task(s: &mut Session, account: &str, uid: &str) -> CmdResult {
    if !s.find_task(uid).is_some_and(|t| t.account == account) {
        return Err(CmdError::Failed("the task isn't in the tasks any more".into()));
    }
    set_module(s, crate::Module::Tasks)?;
    Ok(json!({"task": uid}))
}
