//! An archive's old calendar items and completed tasks (`mailcraft_model::pim::OldItems`) taken
//! out of the account once the file has them, or deleted for good with the old mail, as deleting
//! them by hand does: what's on the server is deleted there at the next sync. No Undo, as for the
//! mail: the file keeps them.

use std::collections::HashSet;

use mailcraft_model::pim::{ItemPlace, OldItems, StoredEvent, StoredTask, Tombstone};

use super::*;

/// Where an event is, as [`ItemPlace`] says it.
fn event_place(e: &StoredEvent) -> (&str, &str) {
    (&e.calendar, &e.event.uid)
}

fn task_place(t: &StoredTask) -> (&str, &str) {
    (&t.list, &t.task.uid)
}

fn places(items: &[ItemPlace]) -> HashSet<(&str, &str)> {
    items.iter().map(|i| (i.place.as_str(), i.uid.as_str())).collect()
}

impl Session {
    /// Take `items` (those the archive's file has, as the worker read them:
    /// [`mailcraft_model::pim::Pim::summed`]) out of `account`: only those still old by `before`
    /// and unchanged since. One edited while the file was written, here or by a sync, stays as it
    /// is now (the file has it as it was); one named without what it held stays too. How many
    /// went.
    pub(in crate::session) fn remove_old_items(&mut self, account: &str, items: &OldItems, before: i64) -> usize {
        // What couldn't be read isn't changed (nor written over when saved).
        if items.is_empty() || self.pim_unread.contains(account) {
            return 0;
        }
        let Some(p) = self.pim.get(account) else { return 0 };
        // Where and what each holds, compared whole.
        let still = p.summed(p.old_items(before));
        let (events, tasks): (HashSet<&ItemPlace>, HashSet<&ItemPlace>) = (still.events.iter().collect(), still.tasks.iter().collect());
        let gone = OldItems {
            events: items.events.iter().filter(|i| i.sum != 0 && events.contains(i)).cloned().collect(),
            tasks: items.tasks.iter().filter(|i| i.sum != 0 && tasks.contains(i)).cloned().collect(),
        };
        self.drop_items(account, &gone)
    }

    /// Delete `account`'s calendar items and tasks old by `before` for good (AutoArchive set to
    /// delete old mail). How many went.
    pub(in crate::session) fn delete_old_items(&mut self, account: &str, before: i64) -> usize {
        if self.pim_unread.contains(account) {
            return 0;
        }
        let Some(old) = self.pim.get(account).map(|p| p.old_items(before)) else { return 0 };
        self.drop_items(account, &old)
    }

    /// `items` out of `account`'s calendar and tasks, those on the server to be deleted there.
    fn drop_items(&mut self, account: &str, items: &OldItems) -> usize {
        if items.is_empty() {
            return 0;
        }
        let (events, tasks) = (places(&items.events), places(&items.tasks));
        let Some(p) = self.pim.get_mut(account) else { return 0 };
        let gone: Vec<StoredEvent> = p.events.iter().filter(|e| events.contains(&event_place(e))).cloned().collect();
        p.events.retain(|e| !events.contains(&event_place(e)));
        let mut remote = crate::session::pim::invite::delete_items(p, &gone);
        let done: Vec<StoredTask> = p.tasks.iter().filter(|t| tasks.contains(&task_place(t))).cloned().collect();
        p.tasks.retain(|t| !tasks.contains(&task_place(t)));
        for t in done.iter().filter(|t| !t.href.is_empty()) {
            p.deleted.push(Tombstone { href: t.href.clone(), etag: t.etag.clone(), ..Default::default() });
            remote = true;
        }
        let n = gone.iter().map(event_place).collect::<HashSet<_>>().len().saturating_add(done.len());
        if !gone.is_empty() || !done.is_empty() {
            self.after_pim_change(account, remote);
        }
        n
    }
}
