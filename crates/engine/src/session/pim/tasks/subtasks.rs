//! Subtasks made and moved here (gap 14), in a CalDAV task list alone: a task names its parent
//! (`RELATED-TO;RELTYPE=PARENT`, [`Task::set_parent`]), a task of the same list, never itself nor
//! one under it. Tasks kept on this computer or in Exchange have none, as Outlook's.

use std::collections::HashSet;

use super::*;

/// Why a task kept elsewhere isn't made a subtask.
const SUBTASKS_ON_CALDAV: &str = "subtasks are kept in a CalDAV server's task list alone: this task isn't in one";

impl Session {
    /// The task `parent` (a uid) as the parent of the task `uid` (`None`: one being made) in
    /// `account`'s task list `list`: a task of the same list, not the task itself nor one under
    /// it, which would make a loop. Its uid.
    pub(crate) fn subtask_parent(&self, account: &str, list: &str, uid: Option<&str>, parent: &str) -> Result<String, CmdError> {
        if list.is_empty() {
            return Err(CmdError::Disabled(SUBTASKS_ON_CALDAV.into()));
        }
        let tasks = self.pim.get(account).map(|p| p.tasks.as_slice()).unwrap_or_default();
        let in_list = |u: &str| tasks.iter().find(|t| t.list == list && t.task.uid == u);
        let Some(found) = in_list(parent.trim()) else {
            return Err(CmdError::Params(format!("no task `{}` in this task list", parent.chars().take(200).collect::<String>())));
        };
        // Up from the parent: the task itself there would put it under itself. Tasks the server
        // already has going round in a loop are no place for it either.
        let mut seen: HashSet<&str> = HashSet::new();
        let mut at = Some(found);
        while let Some(t) = at {
            if uid == Some(t.task.uid.as_str()) {
                return Err(CmdError::Params("a task can't go under itself or one of its own subtasks".into()));
            }
            if !seen.insert(t.task.uid.as_str()) {
                return Err(CmdError::Params("the tasks above that one go round in a loop".into()));
            }
            at = t.task.parent().and_then(|p| in_list(&p));
        }
        Ok(found.task.uid.clone())
    }
}

/// Make `t` a subtask of `parent` (a uid checked by [`Session::subtask_parent`]), or of none.
pub(crate) fn set_parent(t: &mut Task, parent: Option<&str>) -> Result<(), CmdError> {
    if t.parent().as_deref() == parent {
        return Ok(());
    }
    if t.set_parent(parent) { Ok(()) } else { Err(CmdError::Failed("the task holds too much to name its parent".into())) }
}
