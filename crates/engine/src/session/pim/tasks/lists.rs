//! A CalDAV task list renamed or deleted from Tasks (gap 14): changed here at once, and on the
//! server at the account's next sync, which says what it couldn't do.

use mailcraft_model::pim::TaskList;

use super::*;

impl Session {
    /// The account with the task list `list`, and the list: one of the user's own they may change.
    fn own_task_list(&self, list: &str) -> Result<(String, TaskList), CmdError> {
        let Some((account, l)) = self.task_lists().into_iter().find(|(_, l)| l.id == list) else {
            return Err(CmdError::Params(format!("no task list `{}`", list.chars().take(200).collect::<String>())));
        };
        if l.read_only || l.foreign {
            return Err(CmdError::Disabled(format!("the task list “{}” can't be changed here", l.name)));
        }
        Ok((account.to_string(), l.clone()))
    }

    /// Rename the task list `list` `name`: here at once, on the server at the next sync.
    pub fn rename_task_list(&mut self, list: &str, name: &str) -> CmdResult {
        let name = task_list_name(name)?;
        let (account, l) = self.own_task_list(list)?;
        if l.name == name {
            return Ok(serde_json::json!({"list": list, "name": name, "changed": false}));
        }
        let p = self.pim_mut(&account);
        let taken = p
            .task_lists
            .iter()
            .filter(|x| x.id != list)
            .map(|x| x.name.as_str())
            .chain(p.new_task_lists.iter().map(String::as_str))
            .any(|n| n.trim().eq_ignore_ascii_case(name));
        if taken {
            return Err(CmdError::Params(format!("there's a task list called “{name}” already")));
        }
        for x in p.task_lists.iter_mut().filter(|x| x.id == list) {
            x.name = name.to_string();
        }
        p.renamed_task_lists.retain(|(id, _)| id != list);
        p.renamed_task_lists.push((list.to_string(), name.to_string()));
        self.after_pim_change(&account, true);
        Ok(serde_json::json!({"list": list, "name": name}))
    }

    /// Delete the task list `list` with its tasks: gone from here at once, and from the server at
    /// the next sync, for good (the UI asks first). A calendar that holds events as well isn't
    /// deleted from Tasks: its events would go with it.
    pub fn delete_task_list(&mut self, list: &str) -> CmdResult {
        let (account, l) = self.own_task_list(list)?;
        if !l.tasks_only {
            return Err(CmdError::Disabled(format!("“{}” is a calendar too: its events would go with it, so it isn't deleted from Tasks", l.name)));
        }
        let p = self.pim_mut(&account);
        let before = p.tasks.len();
        p.tasks.retain(|t| t.list != list);
        let tasks = before.saturating_sub(p.tasks.len());
        // Its items' deletions go with it.
        p.deleted.retain(|g| !g.href.starts_with(list));
        p.task_lists.retain(|x| x.id != list);
        p.renamed_task_lists.retain(|(id, _)| id != list);
        if !p.deleted_task_lists.iter().any(|d| d == list) {
            p.deleted_task_lists.push(list.to_string());
        }
        if self.prefs.tasks_list.as_deref() == Some(list) {
            self.prefs.tasks_list = None;
        }
        self.after_pim_change(&account, true);
        Ok(serde_json::json!({"list": list, "name": l.name, "tasks": tasks}))
    }
}

/// A task list's name as typed: up to 100 characters, on one line.
pub(super) fn task_list_name(name: &str) -> Result<&str, CmdError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(CmdError::Params("a task list's name: up to 100 characters, on one line".into()));
    }
    Ok(name)
}
