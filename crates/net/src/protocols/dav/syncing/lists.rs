//! Task lists renamed and deleted here (gap 14), changed on the server before its collections are
//! read: each one the server lists in the calendars' home as a task list of the user's own.

use super::*;

/// Most renames, and most deletions, tried in one sync; the rest wait for the next.
const CHANGES_MAX: usize = 10;

impl Run<'_> {
    /// Rename and delete the task lists asked for. A collection is deleted only when the server
    /// says it takes to-dos alone (`VTODO`), never a calendar that holds events too, nor one it
    /// says nothing of, someone else's or one the user may only read: deleting it deletes all it
    /// holds, for good. What wasn't done is said; each is tried once.
    pub(super) fn change_task_lists(&self, out: &mut DavSync) -> Result<()> {
        let renames: Vec<&(String, String)> = self.pim.renamed_task_lists.iter().take(CHANGES_MAX).collect();
        let deletions: Vec<&String> = self.pim.deleted_task_lists.iter().take(CHANGES_MAX).collect();
        if renames.is_empty() && deletions.is_empty() {
            return Ok(());
        }
        let Some(home) = out.caldav_home.clone().filter(|h| !h.is_empty()) else { return Ok(()) };
        let listed = self.dav.all_collections(Kind::Calendars, &home)?;
        let own = |id: &str| listed.iter().find(|c| c.href == id && holds_tasks(c) && !c.foreign && c.writable != Some(false) && self.ours(id));
        for (id, name) in renames {
            out.renamed_task_lists.push((id.clone(), name.clone()));
            let done = match own(id) {
                Some(_) => self.dav.rename_collection(id, name)?.map_err(|s| format!("the server didn't rename it (HTTP {s})")),
                None => Err("it isn't a task list of yours on the server".to_string()),
            };
            if let Err(why) = done {
                out.errors.push(format!("{name}: {why}"));
            }
        }
        for id in deletions {
            out.deleted_task_lists.push(id.clone());
            // Gone already (deleted elsewhere): nothing to do.
            let Some(c) = listed.iter().find(|c| &c.href == id) else { continue };
            // The server's words: on one line, and not too long to say.
            let said: String = c.props.get("displayname").map(|n| n.chars().filter(|c| !c.is_control()).take(100).collect()).unwrap_or_default();
            let name = if said.trim().is_empty() { "A task list" } else { said.trim() };
            let done = match own(id) {
                Some(c) if holds_events(c) => Err("it holds events too, so it isn't deleted from Tasks".to_string()),
                Some(_) => self.dav.remove_collection(id)?.map_err(|s| format!("the server didn't delete it (HTTP {s})")),
                None => Err("it isn't a task list of yours on the server".to_string()),
            };
            if let Err(why) = done {
                out.errors.push(format!("{name}: {why}"));
            }
        }
        Ok(())
    }
}
