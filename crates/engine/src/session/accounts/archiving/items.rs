//! An archive's old calendar items and completed tasks (`mailcraft_model::pim::OldItems`) taken
//! out of the account once the file has them, or deleted for good with the old mail, as deleting
//! them by hand does: what's on the server is deleted there at the next sync. No Undo, as for the
//! mail: the file keeps them.

use std::collections::HashSet;

use mailcraft_model::pim::{ItemPlace, OldItems, StoredEvent, StoredTask, Tombstone};

use super::*;

fn event_place(e: &StoredEvent) -> ItemPlace {
    ItemPlace { place: e.calendar.clone(), uid: e.event.uid.clone() }
}

fn task_place(t: &StoredTask) -> ItemPlace {
    ItemPlace { place: t.list.clone(), uid: t.task.uid.clone() }
}

impl Session {
    /// Take `items` (those the archive's file has) out of `account`: only those still old by
    /// `before` (one changed since it was written may not be). How many went.
    pub(in crate::session) fn remove_old_items(&mut self, account: &str, items: &OldItems, before: i64) -> usize {
        // What couldn't be read isn't changed (nor written over when saved).
        if items.is_empty() || self.pim_unread.contains(account) {
            return 0;
        }
        let Some(p) = self.pim.get(account) else { return 0 };
        let still = p.old_items(before);
        let (events, tasks): (HashSet<&ItemPlace>, HashSet<&ItemPlace>) = (still.events.iter().collect(), still.tasks.iter().collect());
        let gone = OldItems {
            events: items.events.iter().filter(|i| events.contains(i)).cloned().collect(),
            tasks: items.tasks.iter().filter(|i| tasks.contains(i)).cloned().collect(),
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
        let (events, tasks): (HashSet<&ItemPlace>, HashSet<&ItemPlace>) = (items.events.iter().collect(), items.tasks.iter().collect());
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
