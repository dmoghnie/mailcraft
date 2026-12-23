//! When an automation that runs on the clock is due (issue #220): each day at a time, on a
//! schedule written as cron's five fields, or once at a moment.
//!
//! MailCraft may have been closed at a run's time, and at several in a row. Whatever was missed,
//! it runs **once**, for the latest of its times, and says how many came unrun before it: never
//! once for each. How late that latest time may be and still begin: [`LATE_DAILY`] for a daily
//! one, as it always was; [`LATE_CRON`] for a schedule, past which the run is kept as skipped;
//! a one-time automation runs however late it is. An automation's `after` moves to the time
//! handled, so none runs twice for one.

use mailcraft_model::dates::cron::Cron as Schedule;

use super::{Automation, AutomationWhen};
use crate::Session;

/// How late a daily run may still begin (MailCraft was closed at its time).
const LATE_DAILY: i64 = 4 * 3600;
/// How late a run on a schedule may still begin: past it, it's kept as skipped.
const LATE_CRON: i64 = 24 * 3600;
/// The most times looked through for the latest that may still begin: a schedule's every
/// minute for [`LATE_CRON`], and a few.
const LATE_TIMES_MOST: u32 = 1500;
/// The most missed times counted: every minute for some ten weeks. Past it the count stays
/// there, and the run is still one.
const MISSED_MOST: u32 = 100_000;

/// What's to be done for an automation whose time came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Due {
    /// It runs for `slot`; `missed` earlier times of it came unrun.
    Run { slot: i64, missed: u32 },
    /// Every time of it that came is too old to begin: `missed` of them, the latest `slot`.
    TooLate { slot: i64, missed: u32 },
}

/// The schedule `when` runs on, and how late a run of it may still begin: none for one that
/// runs once or as mail arrives, or a schedule kept that can't be read.
fn schedule_of(when: &AutomationWhen) -> Option<(Schedule, i64)> {
    match when {
        AutomationWhen::Daily { at, days } => Schedule::daily(*at, *days).map(|s| (s, LATE_DAILY)),
        AutomationWhen::Cron { expr } => Schedule::parse(expr).ok().map(|s| (s, LATE_CRON)),
        AutomationWhen::Once { .. } | AutomationWhen::Arrives { .. } => None,
    }
}

impl Session {
    /// What's due of automation `a` now, on its schedule. Cheap while nothing is: its next time
    /// after the last handled is still to come.
    pub(super) fn automation_due(&self, a: &Automation) -> Option<Due> {
        let now = self.clock.now;
        if let AutomationWhen::Once { at } = a.when {
            return (at > a.after && at <= now).then_some(Due::Run { slot: at, missed: 0 });
        }
        let (schedule, late) = schedule_of(&a.when)?;
        let zone = self.clock.local_zone();
        let first = schedule.next_after(a.after, zone)?;
        if first > now {
            return None;
        }
        // The latest of its times that may still begin.
        let from = now.saturating_sub(late).saturating_sub(1).max(a.after);
        let (_, latest) = schedule.passed(from, now, zone, LATE_TIMES_MOST);
        // A daily one too late waits for its next time, as it always did: nothing is kept, so
        // nothing is counted each time this is asked. So does one kept with no time handled
        // yet (a plugin's, as it came): nothing of it was missed before it was there.
        let unrun = a.after <= 0;
        if latest.is_none() && (unrun || matches!(a.when, AutomationWhen::Daily { .. })) {
            return None;
        }
        if unrun {
            return latest.map(|slot| Due::Run { slot, missed: 0 });
        }
        let (came, last) = schedule.passed(a.after, now, zone, MISSED_MOST);
        Some(match latest {
            Some(slot) => Due::Run { slot, missed: came.saturating_sub(1) },
            None => Due::TooLate { slot: last.unwrap_or(first), missed: came },
        })
    }

    /// When automation `a` runs next on its schedule (Unix seconds), as
    /// [`Self::automations_due`] would begin it: the first of its times after now. None for
    /// one turned off, one that runs as mail arrives, and a one-time automation whose time came.
    /// Read only: the Agents board says it.
    pub fn automation_next_run(&self, a: &Automation) -> Option<i64> {
        if a.off {
            return None;
        }
        let now = self.clock.now.max(a.after);
        if let AutomationWhen::Once { at } = a.when {
            return (at > now).then_some(at);
        }
        let (schedule, _) = schedule_of(&a.when)?;
        schedule.next_after(now, self.clock.local_zone())
    }
}
