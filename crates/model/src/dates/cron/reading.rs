//! A schedule said in plain words ("Every 2 hours on weekdays"), and why one can't be read: each
//! a [`Phrase`], whose English is `Phrase::text` and which the window says in its language. The
//! templates are [`TEMPLATES`], so the window's tests can check every catalog has each.
//!
//! What's said is built from the inside out: when in the day it runs, then that wrapped in the
//! days it runs on, then in its months, so a language may put each where it reads best. The
//! common shapes have their own words (every so many minutes or hours, a few times a day, an
//! hour's or minutes' steps between two times); any other is said by its minutes and hours.

use super::parse::runs;
use super::{Cron, CronError, Field, HOURS_ALL, MONTHS_ALL, WORK_DAYS, bits};
use crate::dates::{DateStyle, WEEKDAYS, month_short, time_text};
use crate::phrase::{Part, Phrase};

const EVERY_MINUTE: &str = "Every minute";
const EVERY_MINUTES: &str = "Every {n} minutes";
const EVERY_HOUR: &str = "Every hour";
const EVERY_HOURS: &str = "Every {n} hours";
const AT_TIMES: &str = "At {times}";
const MINUTES_BETWEEN: &str = "Every {n} minutes from {from} to {to}";
const HOURLY_BETWEEN: &str = "Every hour from {from} to {to}";
const MINUTE_OF_EVERY_HOUR: &str = "At minute {minutes} of every hour";
const MINUTE_OF_HOURS: &str = "At minute {minutes} of hour {hours}";
const ON_WEEKDAYS: &str = "{when} on weekdays";
const ON_DAYS: &str = "{when} on {days}";
const ON_DATES: &str = "{when} on day {days} of the month";
const NEAR_DATE: &str = "{when} on the weekday nearest day {day} of the month";
const AND_EVERY: &str = "{when} and every {weekdays}";
const IN_MONTHS: &str = "{when} in {months}";

const NOT_FIVE: &str = "A schedule has five parts: minute, hour, day of the month, month and day of the week";
const TOO_LONG: &str = "A schedule is at most {n} characters";
const NOT_A_FIELD: &str = "{field} is from {least} to {most}, as one number, a range (1-5), steps (*/2) or a list (1,15): {found} isn't";
const NEVER_RUNS: &str = "This schedule never runs: no month it names has that day";
const THE_MINUTE: &str = "The minute";
const THE_HOUR: &str = "The hour";
const THE_DAY: &str = "The day of the month";
const THE_MONTH: &str = "The month";
const THE_WEEKDAY: &str = "The day of the week";

/// Every template a schedule is said with, or refused with: the window's catalogs have each.
pub const TEMPLATES: [&str; 24] = [
    EVERY_MINUTE,
    EVERY_MINUTES,
    EVERY_HOUR,
    EVERY_HOURS,
    AT_TIMES,
    MINUTES_BETWEEN,
    HOURLY_BETWEEN,
    MINUTE_OF_EVERY_HOUR,
    MINUTE_OF_HOURS,
    ON_WEEKDAYS,
    ON_DAYS,
    ON_DATES,
    NEAR_DATE,
    AND_EVERY,
    IN_MONTHS,
    NOT_FIVE,
    TOO_LONG,
    NOT_A_FIELD,
    NEVER_RUNS,
    THE_MINUTE,
    THE_HOUR,
    THE_DAY,
    THE_MONTH,
    THE_WEEKDAY,
];

/// The most times of day said one by one ("At 09:00, 17:00").
const TIMES_MOST: usize = 6;

/// `template` with `args`: MailCraft's own words.
fn said(template: &'static str, args: Vec<(&'static str, Part)>) -> Phrase {
    Phrase::new("", template, args)
}

/// `parts` between commas: no words of its own, so each part is said as its kind is (a
/// weekday's name in the window's language).
fn listed(parts: Vec<Part>) -> Part {
    let template = (0..parts.len()).map(|i| format!("{{a{i}}}")).collect::<Vec<_>>().join(", ");
    let args = parts.into_iter().enumerate().map(|(i, part)| (format!("a{i}"), part)).collect();
    Part::Phrase(Phrase { context: String::new(), template, args })
}

/// The values `mask` holds from `least` to `most` as numbers, runs of them as ranges: `1–5, 15`.
fn numbers(mask: u64, least: u32, most: u32) -> Part {
    let written: Vec<String> = runs(mask, least, most).into_iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}–{b}") }).collect();
    Part::Text(written.join(", "))
}

/// The step `mask` counts in from 0, where it holds exactly 0, n, 2n… below `size` and `n`
/// divides `size`: `*/15` of an hour's minutes is 15. `size` itself for 0 alone.
fn step_of(mask: u64, size: u32) -> Option<u32> {
    let count = mask.count_ones();
    if count == 0 || !size.is_multiple_of(count) {
        return None;
    }
    let step = size / count;
    let stepped = (0..count).filter_map(|i| 1u64.checked_shl(i.saturating_mul(step))).fold(0, |all, bit| all | bit);
    (mask == stepped).then_some(step)
}

impl Cron {
    /// It in plain words, its times written as `style` says ("Every 2 hours on weekdays", "At
    /// 09:00, 17:00 on weekdays", "At 09:00 on the weekday nearest day 1 of the month").
    pub fn reading(&self, style: DateStyle) -> Phrase {
        let days = self.days_said(self.time_said(style));
        if self.months == MONTHS_ALL {
            return days;
        }
        let months = bits(u64::from(self.months), 1, 12).map(|m| Part::Date(month_short(m).to_string())).collect();
        said(IN_MONTHS, vec![("when", days.into()), ("months", listed(months))])
    }

    /// When in the day it runs.
    fn time_said(&self, style: DateStyle) -> Phrase {
        let time = |hour: u32, minute: u32| Part::Date(time_text(hour, minute, style));
        let minutes: Vec<u32> = bits(self.minutes, 0, 59).collect();
        let hours: Vec<u32> = bits(u64::from(self.hours), 0, 23).collect();
        let every_hour = self.hours == HOURS_ALL;
        let on_the_hour = minutes == [0];
        let minute_step = step_of(self.minutes, 60).filter(|n| *n < 60);
        let hour_step = step_of(u64::from(self.hours), 24).filter(|n| *n < 24);
        // The hours as one run, first to last: none where they're apart.
        let span = match runs(u64::from(self.hours), 0, 23).as_slice() {
            [(first, last)] if first != last => Some((*first, *last)),
            _ => None,
        };
        let last_minute = minutes.last().copied().unwrap_or(0);
        match (minute_step, hour_step, span) {
            (Some(1), _, _) if every_hour => said(EVERY_MINUTE, Vec::new()),
            (Some(n), _, _) if every_hour => said(EVERY_MINUTES, vec![("n", n.into())]),
            _ if on_the_hour && every_hour => said(EVERY_HOUR, Vec::new()),
            (_, Some(n), _) if on_the_hour => said(EVERY_HOURS, vec![("n", n.into())]),
            _ if minutes.len().saturating_mul(hours.len()) <= TIMES_MOST => {
                let times = hours.iter().flat_map(|h| minutes.iter().map(move |m| (*h, *m))).map(|(h, m)| time(h, m)).collect();
                said(AT_TIMES, vec![("times", listed(times))])
            }
            (Some(n), _, Some((first, last))) if n > 1 => {
                said(MINUTES_BETWEEN, vec![("n", n.into()), ("from", time(first, 0)), ("to", time(last, last_minute))])
            }
            (_, _, Some((first, last))) if on_the_hour => said(HOURLY_BETWEEN, vec![("from", time(first, 0)), ("to", time(last, 0))]),
            _ if every_hour => said(MINUTE_OF_EVERY_HOUR, vec![("minutes", numbers(self.minutes, 0, 59))]),
            _ => said(MINUTE_OF_HOURS, vec![("minutes", numbers(self.minutes, 0, 59)), ("hours", numbers(u64::from(self.hours), 0, 23))]),
        }
    }

    /// `when` on the days it runs: as it is where that's every day.
    fn days_said(&self, when: Phrase) -> Phrase {
        let names = || {
            listed(
                bits(u64::from(self.weekdays), 0, 6)
                    .filter_map(|d| WEEKDAYS.get(usize::try_from(d).ok()?))
                    .map(|d| Part::Date((*d).to_string()))
                    .collect(),
            )
        };
        if self.any_day() {
            return match self.weekdays {
                _ if self.any_weekday() => when,
                WORK_DAYS => said(ON_WEEKDAYS, vec![("when", when.into())]),
                _ => said(ON_DAYS, vec![("when", when.into()), ("days", names())]),
            };
        }
        let dated = if self.near > 0 {
            said(NEAR_DATE, vec![("when", when.into()), ("day", u32::from(self.near).into())])
        } else {
            said(ON_DATES, vec![("when", when.into()), ("days", numbers(u64::from(self.days), 1, 31))])
        };
        // Both narrowed: a day matching either runs.
        if self.any_weekday() { dated } else { said(AND_EVERY, vec![("when", dated.into()), ("weekdays", names())]) }
    }
}

impl Field {
    /// What the person calls it, at the start of a sentence.
    fn said(self) -> Phrase {
        said(
            match self {
                Field::Minute => THE_MINUTE,
                Field::Hour => THE_HOUR,
                Field::Day => THE_DAY,
                Field::Month => THE_MONTH,
                Field::Weekday => THE_WEEKDAY,
            },
            Vec::new(),
        )
    }
}

impl CronError {
    /// Why the schedule can't be read, for the person: which part, what it takes, and what
    /// was found there.
    pub fn said(&self) -> Phrase {
        match self {
            CronError::Parts => said(NOT_FIVE, Vec::new()),
            CronError::TooLong => said(TOO_LONG, vec![("n", super::CRON_MOST.into())]),
            CronError::Never => said(NEVER_RUNS, Vec::new()),
            CronError::Field { field, found } => {
                let (least, most) = field.bounds();
                said(
                    NOT_A_FIELD,
                    vec![("field", field.said().into()), ("least", least.into()), ("most", most.into()), ("found", found.as_str().into())],
                )
            }
        }
    }
}
