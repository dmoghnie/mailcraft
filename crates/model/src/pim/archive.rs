//! What of an account's calendar and tasks is old enough to archive (Clean up old items and
//! AutoArchive, issues #179 and #180), as Outlook takes them: an event that ended before a time
//! (a series only once its last occurrence has, its changed occurrences with it), and a task
//! completed before it. Only what the user may change: not someone else's calendar or task list,
//! one only read, one subscribed to by its link, a colleague's free/busy times, nor a task whose
//! item on the server holds more than it.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{LOCAL, Pim, StoredEvent, is_server_calendar};
use crate::ical::{self, CalEvent};

/// The most events, and the most tasks, one archive takes: the rest wait for the next.
pub const OLD_ITEMS_MAX: usize = 20_000;

/// An item by where it is: an event's calendar or a task's list (empty for one kept here), and
/// its uid.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ItemPlace {
    pub place: String,
    pub uid: String,
}

/// Old events (each a whole series, with its changed occurrences) and completed tasks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldItems {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<ItemPlace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ItemPlace>,
}

impl OldItems {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.tasks.is_empty()
    }

    /// How many items: events (a series one) and tasks.
    pub fn len(&self) -> usize {
        self.events.len().saturating_add(self.tasks.len())
    }
}

/// Where each of `items` is, as a set: an item looked for among them at once.
fn keys(items: &[ItemPlace]) -> HashSet<(&str, &str)> {
    items.iter().map(|i| (i.place.as_str(), i.uid.as_str())).collect()
}

/// Whether a series' rule ends (`COUNT` or `UNTIL`), or it has none (its dates listed): one
/// that doesn't always has occurrences to come.
fn ends(e: &CalEvent) -> bool {
    e.rrule.as_deref().is_none_or(|r| {
        r.split(';').filter_map(|p| p.split_once('=')).any(|(k, _)| k.trim().eq_ignore_ascii_case("COUNT") || k.trim().eq_ignore_ascii_case("UNTIL"))
    })
}

/// When `e` ends, the last occurrence of a series: `None` when that can't be told (a rule that
/// doesn't end, or one followed only so far: `ical::whole_starts`), or it never started (no date). A series
/// of more occurrences than an archive's file takes one by one (`ical::MAX_OCCURRENCES`, those
/// taken out not counted) has none either: written so, as one whose rule Outlook's pattern can't
/// say is, the rest would be lost once it leaves the account.
fn last_end(e: &CalEvent) -> Option<i64> {
    let len = e.end.saturating_sub(e.start).max(0);
    if e.rrule.is_none() && e.rdates.is_empty() {
        return (e.start > 0).then(|| e.start.saturating_add(len));
    }
    if !ends(e) {
        return None;
    }
    // Only when they're all known: a walk through them stopped first isn't where they end.
    let starts = ical::whole_starts(e)?;
    let gone: HashSet<i64> = e.exdates.iter().copied().collect();
    if starts.iter().filter(|s| !gone.contains(s)).count() > ical::MAX_OCCURRENCES {
        return None;
    }
    starts.last().filter(|s| **s > 0).map(|s| s.saturating_add(len))
}

impl Pim {
    /// Whether the events of calendar `id` may be archived: the account's own, which it may
    /// change.
    pub fn calendar_archivable(&self, id: &str) -> bool {
        (id == LOCAL || is_server_calendar(id)) && self.calendars.iter().any(|c| c.id == id && !c.read_only && !c.foreign && !c.free_busy)
    }

    /// Whether the tasks of list `id` may be archived: kept here (empty) or the account's own
    /// list, which it may change.
    pub fn task_list_archivable(&self, id: &str) -> bool {
        id.is_empty() || self.task_lists.iter().any(|l| l.id == id && !l.read_only && !l.foreign)
    }

    /// The events that ended before `before` (Unix seconds), each with its changed occurrences,
    /// and the tasks completed before it, of the calendars and lists that may be archived;
    /// [`OLD_ITEMS_MAX`] of each at most. The calendar is looked through once: each series' events
    /// are gathered in one pass (looked for among all of them for each, a calendar of years of
    /// meetings froze the window as AutoArchive ran).
    pub fn old_items(&self, before: i64) -> OldItems {
        let mut out = OldItems::default();
        // Each (calendar, uid) once, in the order first met, with its events.
        let mut at: HashMap<(&str, &str), usize> = HashMap::new();
        let mut series: Vec<((&str, &str), Vec<&StoredEvent>)> = Vec::new();
        for e in &self.events {
            crate::work::steps(1);
            let key = (e.calendar.as_str(), e.event.uid.as_str());
            if key.1.trim().is_empty() {
                continue;
            }
            match at.get(&key).and_then(|i| series.get_mut(*i)) {
                Some((_, all)) => all.push(e),
                None => {
                    at.insert(key, series.len());
                    series.push((key, vec![e]));
                }
            }
        }
        for ((calendar, uid), all) in series {
            crate::work::steps(all.len());
            if out.events.len() >= OLD_ITEMS_MAX {
                break;
            }
            // The series and its changed occurrences: all of them over.
            if self.calendar_archivable(calendar) && all.iter().all(|x| last_end(&x.event).is_some_and(|t| t < before)) {
                out.events.push(ItemPlace { place: calendar.to_string(), uid: uid.to_string() });
            }
        }
        for t in &self.tasks {
            crate::work::steps(1);
            if out.tasks.len() >= OLD_ITEMS_MAX {
                break;
            }
            let done = t.task.is_done() && t.task.completed.is_some_and(|c| c > 0 && c < before);
            if done && !t.partial && !t.task.uid.trim().is_empty() && self.task_list_archivable(&t.list) {
                out.tasks.push(ItemPlace { place: t.list.clone(), uid: t.task.uid.clone() });
            }
        }
        out
    }

    /// A copy holding only `items` of its events and tasks (and its calendars and task lists),
    /// as they go into an archive's data file.
    pub fn only(&self, items: &OldItems) -> Pim {
        let (events, tasks) = (keys(&items.events), keys(&items.tasks));
        Pim {
            calendars: self.calendars.clone(),
            events: self
                .events
                .iter()
                .inspect(|_| crate::work::steps(1))
                .filter(|e| events.contains(&(e.calendar.as_str(), e.event.uid.as_str())))
                .cloned()
                .collect(),
            task_lists: self.task_lists.clone(),
            tasks: self
                .tasks
                .iter()
                .inspect(|_| crate::work::steps(1))
                .filter(|t| tasks.contains(&(t.list.as_str(), t.task.uid.as_str())))
                .cloned()
                .collect(),
            guest_copies: self.guest_copies.clone(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::{CalendarInfo, StoredTask, Task, TaskList, TaskStatus, web_calendar_id};

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_800_000_000;

    fn event(calendar: &str, uid: &str, start: i64, rrule: Option<&str>) -> StoredEvent {
        let event = CalEvent { uid: uid.into(), start, end: start + 3600, rrule: rrule.map(str::to_string), ..Default::default() };
        StoredEvent { calendar: calendar.into(), event, ..Default::default() }
    }

    fn task(list: &str, uid: &str, completed: Option<i64>) -> StoredTask {
        let status = if completed.is_some() { TaskStatus::Completed } else { TaskStatus::InProgress };
        StoredTask { list: list.into(), task: Task { uid: uid.into(), status, completed, ..Default::default() }, ..Default::default() }
    }

    fn uids(items: &[ItemPlace]) -> Vec<&str> {
        items.iter().map(|i| i.uid.as_str()).collect()
    }

    /// Events over before the day, each series once its last occurrence is; tasks completed
    /// before it. Never someone else's, nor what's only read.
    #[test]
    fn old_items_are_those_over_and_done_before_the_day() {
        let before = NOW - 30 * DAY;
        let old = NOW - 100 * DAY;
        let web = web_calendar_id("https://example.org/c.ics");
        let mut p = Pim {
            calendars: vec![
                CalendarInfo::local(),
                CalendarInfo { id: "https://dav.example.org/home/".into(), name: "Home".into(), ..Default::default() },
                CalendarInfo { id: "https://dav.example.org/theirs/".into(), foreign: true, ..Default::default() },
                CalendarInfo { id: web.clone(), read_only: true, ..Default::default() },
            ],
            ..Default::default()
        };
        p.events = vec![
            event(LOCAL, "over", old, None),
            event(LOCAL, "soon", NOW + DAY, None),
            // Ends just as the day starts: not before it.
            event(LOCAL, "edge", before - 3600, None),
            event("https://dav.example.org/home/", "server", old, None),
            event("https://dav.example.org/theirs/", "theirs", old, None),
            event(&web, "subscribed", old, None),
            // Three weekly occurrences, all over; one weekly for ever; three whose last is to come.
            event(LOCAL, "ended-series", old, Some("FREQ=WEEKLY;COUNT=3")),
            event(LOCAL, "endless", old, Some("FREQ=WEEKLY")),
            event(LOCAL, "running", before - 8 * DAY, Some("FREQ=WEEKLY;COUNT=3")),
        ];
        // An occurrence of the ended series moved past the day keeps the whole series.
        p.events.push(event(LOCAL, "moved", old, Some("FREQ=DAILY;COUNT=2")));
        let mut moved = event(LOCAL, "moved", NOW, None);
        moved.event.recurrence_id = Some(old + DAY);
        p.events.push(moved);
        let mut changed = event(LOCAL, "ended-series", old + 7 * DAY + 600, None);
        changed.event.recurrence_id = Some(old + 7 * DAY);
        p.events.push(changed);
        p.task_lists = vec![
            TaskList { id: "https://dav.example.org/tasks/".into(), ..Default::default() },
            TaskList { id: "https://dav.example.org/shared-tasks/".into(), read_only: true, ..Default::default() },
        ];
        let mut partial = task("", "partial", Some(old));
        partial.partial = true;
        p.tasks = vec![
            task("", "done", Some(old)),
            task("", "done-lately", Some(NOW - DAY)),
            task("", "open", None),
            task("", "done-unknown-when", None),
            task("https://dav.example.org/tasks/", "listed", Some(old)),
            task("https://dav.example.org/shared-tasks/", "read-only", Some(old)),
            partial,
        ];
        p.tasks[3].task.status = TaskStatus::Completed;
        let items = p.old_items(before);
        assert_eq!(uids(&items.events), ["over", "server", "ended-series"]);
        assert_eq!(uids(&items.tasks), ["done", "listed"]);
        assert_eq!(items.len(), 5);

        // The copy for the file: those alone, the series' changed occurrence with it.
        let only = p.only(&items);
        assert_eq!(only.events.iter().filter(|e| e.event.uid == "ended-series").count(), 2);
        assert_eq!(only.events.len(), 4);
        assert_eq!(only.tasks.len(), 2);
        assert!(only.cards.is_empty() && only.notes.is_empty());
        assert!(p.old_items(i64::MIN).is_empty());
    }

    /// A big calendar and task list are looked through once: each series' events gathered in
    /// one pass, not looked for again among all of them for each (50,000 past events froze the
    /// window as AutoArchive ran), and the copy for the file picked out by a set. The events
    /// looked at are counted, held in proportion to the calendar whatever the machine's load.
    #[test]
    fn a_big_calendar_is_looked_through_once() {
        let n = 5_000;
        let old = NOW - 100 * DAY;
        let p = Pim {
            calendars: vec![CalendarInfo::local()],
            events: (0..n).map(|i| event(LOCAL, &format!("e{i}"), old, None)).collect(),
            tasks: (0..n).map(|i| task("", &format!("t{i}"), Some(old))).collect(),
            ..Default::default()
        };
        let items = crate::work::linear(n, || p.old_items(NOW));
        assert_eq!((items.events.len(), items.tasks.len()), (n, n));
        let only = crate::work::linear(n, || p.only(&items));
        assert_eq!((only.events.len(), only.tasks.len()), (n, n));
    }

    /// A series the archive's file can hold only as its occurrences holds 2,000 of them at most
    /// (`ical::MAX_OCCURRENCES`): one with more isn't old, or the rest would be in neither the
    /// account nor the file. Occurrences taken out of it don't count.
    #[test]
    fn a_series_of_more_occurrences_than_a_file_takes_stays() {
        let old = NOW - 10_000 * DAY;
        let mut few = event(LOCAL, "few", old, Some("FREQ=DAILY;COUNT=2001"));
        few.event.exdates = vec![old + DAY];
        let p = Pim {
            calendars: vec![CalendarInfo::local()],
            events: vec![event(LOCAL, "many", old, Some("FREQ=DAILY;COUNT=2500")), few, event(LOCAL, "hourly", old, Some("FREQ=HOURLY;COUNT=2001"))],
            ..Default::default()
        };
        assert_eq!(uids(&p.old_items(NOW).events), ["few"]);
    }

    /// A series whose starts are followed only so far (an hourly rule's walk stops after 50,000
    /// hours, about five and a half years) isn't over where they stop: weekday mornings at 9
    /// from 2019 until 2030 are still to come in 2027.
    #[test]
    fn a_series_followed_only_so_far_is_not_over() {
        // Monday 7 January 2019, 09:00 UTC.
        let start = 1_546_851_600;
        let rule = "FREQ=HOURLY;BYHOUR=9;BYDAY=MO,TU,WE,TH,FR;UNTIL=20301231T000000Z";
        let p = Pim {
            calendars: vec![CalendarInfo::local()],
            events: vec![
                event(LOCAL, "mornings", start, Some(rule)),
                event(LOCAL, "short", start, Some("FREQ=HOURLY;BYHOUR=9;UNTIL=20190201T000000Z")),
            ],
            ..Default::default()
        };
        assert_eq!(uids(&p.old_items(NOW).events), ["short"]);
    }
}
