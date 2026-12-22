//! When a schedule runs next: the first of its minutes after a moment, in a time zone.

use super::{Cron, bits};
use crate::dates::zone::Zone;
use crate::dates::{civil_from_days, days_from_civil, month_len, weekday_index};

/// The days looked through for a schedule's next time: eight years and a little, since a leap
/// day is that far off across a century that has none (1896 to 1904, 2096 to 2104).
const DAYS_AHEAD_MOST: i64 = 366 * 8 + 8;
/// The year 10000 (Unix seconds): no time is looked for from a moment further off than that
/// either way (one read from a file may be any number).
const FAR: i64 = 253_402_300_800;
/// The longest the clocks are looked back for the moment they went forward: two days (a zone
/// that crossed the date line skipped one whole).
const SKIPPED_MOST: i64 = 2 * 86_400;
const DAY: i64 = 86_400;
/// Saturday and Sunday, as `weekday_index` counts.
const SATURDAY: u32 = 5;
const SUNDAY: u32 = 6;

/// The moment (Unix seconds) the local wall-clock time `local` comes in `zone`: its first where
/// it comes twice; where the clocks skip it, the first whole minute after they went forward.
fn moment(zone: Zone, local: i64) -> i64 {
    let at = zone.to_utc(local);
    if zone.local(at) == local {
        return at;
    }
    // `at` is past the change. The change itself is the first moment the new offset holds.
    let new = zone.offset_at(at);
    let (mut before, mut changed) = (at.saturating_sub(SKIPPED_MOST), at);
    if zone.offset_at(before) == new {
        return at;
    }
    while changed.saturating_sub(before) > 1 {
        let middle = before.saturating_add(changed.saturating_sub(before) / 2);
        if zone.offset_at(middle) == new {
            changed = middle;
        } else {
            before = middle;
        }
    }
    // Clocks change on a whole minute; where one once didn't, the next whole minute.
    let over = zone.local(changed).rem_euclid(60);
    if over == 0 { changed } else { changed.saturating_add(60 - over) }
}

/// The weekday (Monday to Friday) nearest day `target` of month `month` of `year`, inside that
/// month: the day itself, the Friday before a Saturday or the Monday after a Sunday, and the
/// other way round at the month's ends. None in a month that has no such day.
fn nearest_weekday(year: i64, month: u32, target: u32) -> Option<u32> {
    let length = u32::try_from(month_len(year, month)).ok()?;
    if target == 0 || target > length {
        return None;
    }
    Some(match weekday_index(days_from_civil(year, month, target)) {
        SATURDAY if target > 1 => target - 1,
        SATURDAY => target + 2,
        SUNDAY if target < length => target + 1,
        SUNDAY => target.saturating_sub(2),
        _ => target,
    })
}

impl Cron {
    /// Whether it runs on local day `day` (days since 1970-01-01).
    fn on_day(&self, day: i64) -> bool {
        let (year, month, of_month) = civil_from_days(day);
        let has = |mask: u64, n: u32| 1u64.checked_shl(n).is_some_and(|bit| mask & bit != 0);
        if !has(u64::from(self.months), month) {
            return false;
        }
        let on_weekday = has(u64::from(self.weekdays), weekday_index(day));
        let on_date =
            if self.near > 0 { nearest_weekday(year, month, u32::from(self.near)) == Some(of_month) } else { has(u64::from(self.days), of_month) };
        match (self.any_day(), self.any_weekday()) {
            (true, true) => true,
            (true, false) => on_weekday,
            (false, true) => on_date,
            // Both narrowed: either will do, as cron reads them.
            (false, false) => on_date || on_weekday,
        }
    }

    /// The first of its times on local day `day`, from minute `from` of that day on, that comes
    /// after the moment `after`.
    fn first_on(&self, day: i64, from: u32, after: i64, zone: Zone) -> Option<i64> {
        let midnight = day.saturating_mul(DAY);
        for hour in bits(u64::from(self.hours), from / 60, 23) {
            let least = if hour == from / 60 { from % 60 } else { 0 };
            for minute in bits(self.minutes, least, 59) {
                let local = midnight.saturating_add(i64::from(hour) * 3600).saturating_add(i64::from(minute) * 60);
                let at = moment(zone, local);
                if at > after {
                    return Some(at);
                }
            }
        }
        None
    }

    /// The first moment (Unix seconds) after `after` it runs, where the person's clocks are in
    /// `zone`. A time the clocks skip that day runs at the first minute after they went
    /// forward, once; a time that happens twice runs the first time only. None where it runs
    /// no more in the years looked through, or `after` is no date a calendar has.
    pub fn next_after(&self, after: i64, zone: Zone) -> Option<i64> {
        if after <= -FAR || after >= FAR {
            return None;
        }
        let local = zone.local(after);
        let first_day = local.div_euclid(DAY);
        // A time on that day before `after`'s own never comes after it.
        let first_minute = u32::try_from(local.rem_euclid(DAY) / 60).unwrap_or(0);
        (0..DAYS_AHEAD_MOST).find_map(|ahead| {
            let day = first_day.saturating_add(ahead);
            if !self.on_day(day) {
                return None;
            }
            self.first_on(day, if ahead == 0 { first_minute } else { 0 }, after, zone)
        })
    }
}
