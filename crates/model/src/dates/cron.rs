//! Schedules written as cron's five fields (issue #220): minute, hour, day of the month, month
//! and day of the week, as `0 9 * * 1-5` ("at 09:00 on weekdays"). MailCraft's own reader of
//! them: what a person typed, or a file kept, is hostile, so every field is bounded and nothing
//! here panics. Pure: no clock is read, and a time zone is given by whoever asks.
//!
//! What a field takes: `*` (every value), one number, a range (`1-5`), steps over either
//! (`*/15`, `9-17/2`, and `5/15`: from 5 on), and a list of those between commas. Months and
//! days of the week may be named by their first three English letters (`JAN`, `MON`), in either
//! case. Sunday is `0` or `7`. The day of the month may be one day followed by `W` (`1W`): the
//! weekday (Monday to Friday) nearest that day, never leaving its month, which is how "the first
//! weekday of the month" is written.
//!
//! Where both the day of the month and the day of the week are narrowed, a day matching either
//! runs, as cron has always read them. A field naming every one of its values is `*`.
//!
//! Daylight saving ([`Cron::next_after`]): a time the clocks skip runs at the first minute after
//! they went forward, once however many of its times were skipped; a time that happens twice
//! runs the first time only.
//!
//! [`Cron::reading`] says a schedule in plain words, as a [`Phrase`](crate::phrase::Phrase) the
//! window says in its language; [`CronError::said`] says why one can't be read.

use super::zone::Zone;

mod next;
mod parse;
mod reading;
#[cfg(test)]
mod tests;

pub use parse::{CronError, Field};
pub use reading::TEMPLATES;

/// The longest schedule read, in bytes.
pub const CRON_MOST: usize = 120;
/// The most runs [`Cron::next_runs`] gives.
pub const RUNS_MOST: usize = 16;

/// Every minute of an hour, hour of a day, day of a month, month and day of the week, each a bit.
const MINUTES_ALL: u64 = (1 << 60) - 1;
const HOURS_ALL: u32 = (1 << 24) - 1;
const DAYS_ALL: u32 = 0xffff_fffe;
const MONTHS_ALL: u16 = 0x1ffe;
const WEEKDAYS_ALL: u8 = 0x7f;
/// Monday to Friday, Monday the lowest bit.
const WORK_DAYS: u8 = 0x1f;

/// A schedule: the minutes, hours, days and months it runs in, where the person is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cron {
    /// Bit `m`: minute `m` of the hour (0 to 59).
    minutes: u64,
    /// Bit `h`: hour `h` of the day (0 to 23).
    hours: u32,
    /// Bit `d`: day `d` of the month (1 to 31). Every one where [`Cron::near`] is set.
    days: u32,
    /// The day of the month whose nearest weekday it runs on (`15W`); 0: none.
    near: u8,
    /// Bit `m`: month `m` (1 to 12).
    months: u16,
    /// Bit `d`: day `d` of the week, Monday 0 to Sunday 6 (as `dates::weekday_index`).
    weekdays: u8,
}

impl Cron {
    /// Each day at `at` (minutes after midnight) on the days of `days` (Monday the lowest bit):
    /// what MailCraft's daily schedules always were, as a schedule. None for a time outside the
    /// day, or no day.
    pub fn daily(at: u16, days: u8) -> Option<Cron> {
        let (hour, minute) = (u32::from(at / 60), u32::from(at % 60));
        let weekdays = days & WEEKDAYS_ALL;
        if hour >= 24 || weekdays == 0 {
            return None;
        }
        Some(Cron { minutes: 1u64.checked_shl(minute)?, hours: 1u32.checked_shl(hour)?, days: DAYS_ALL, near: 0, months: MONTHS_ALL, weekdays })
    }

    /// Whether any day of the month will do.
    fn any_day(&self) -> bool {
        self.days == DAYS_ALL && self.near == 0
    }

    /// Whether any day of the week will do.
    fn any_weekday(&self) -> bool {
        self.weekdays == WEEKDAYS_ALL
    }

    /// The first `most` times (Unix seconds) it runs after `after`, in `zone`: fewer where it
    /// runs no more in the years looked through; at most [`RUNS_MOST`].
    pub fn next_runs(&self, after: i64, zone: Zone, most: usize) -> Vec<i64> {
        let mut out = Vec::new();
        let mut from = after;
        while out.len() < most.min(RUNS_MOST) {
            let Some(next) = self.next_after(from, zone) else { break };
            out.push(next);
            from = next;
        }
        out
    }

    /// How many of its times came after `after` and by `until`, counting no further than
    /// `most`, and the last of those counted.
    pub fn passed(&self, after: i64, until: i64, zone: Zone, most: u32) -> (u32, Option<i64>) {
        let (mut count, mut last, mut from) = (0u32, None, after);
        while count < most {
            match self.next_after(from, zone) {
                Some(next) if next <= until => {
                    count = count.saturating_add(1);
                    last = Some(next);
                    from = next;
                }
                _ => break,
            }
        }
        (count, last)
    }
}

/// The values `mask` holds from `least` to `most`, in order.
fn bits(mask: u64, least: u32, most: u32) -> impl Iterator<Item = u32> {
    (least..=most).filter(move |i| 1u64.checked_shl(*i).is_some_and(|bit| mask & bit != 0))
}
