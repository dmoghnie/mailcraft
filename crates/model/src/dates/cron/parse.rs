//! Reading a schedule's five fields, and writing one back as it's read.

use super::{CRON_MOST, Cron, DAYS_ALL, HOURS_ALL, MINUTES_ALL, MONTHS_ALL, WEEKDAYS_ALL, bits};

/// The most of a field that couldn't be read that's said back, in characters.
const FOUND_MOST: usize = 24;
/// The longest month, by month (February in a leap year): a day past it never comes.
const MONTH_DAYS: [u32; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const MONTH_NAMES: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
/// The days of the week as cron counts them: Sunday is 0.
const WEEKDAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// One of a schedule's five fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Minute,
    Hour,
    Day,
    Month,
    Weekday,
}

impl Field {
    /// The least and the most it takes.
    pub fn bounds(self) -> (u32, u32) {
        match self {
            Field::Minute => (0, 59),
            Field::Hour => (0, 23),
            Field::Day => (1, 31),
            Field::Month => (1, 12),
            // Sunday is 0, and 7 too.
            Field::Weekday => (0, 7),
        }
    }

    /// The names its values may be written by, the first standing for its least value.
    fn names(self) -> &'static [&'static str] {
        match self {
            Field::Month => &MONTH_NAMES,
            Field::Weekday => &WEEKDAY_NAMES,
            Field::Minute | Field::Hour | Field::Day => &[],
        }
    }
}

/// Why a schedule can't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CronError {
    /// It hasn't five fields.
    Parts,
    /// It's longer than [`CRON_MOST`].
    TooLong,
    /// One of its fields isn't a value, a range, steps or a list of them within its bounds:
    /// which, and what was found there (cut short).
    Field { field: Field, found: String },
    /// Every field reads, but no date matches: the 31st of a month of 30 days.
    Never,
}

impl std::fmt::Display for CronError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said().text())
    }
}

/// A value of a field: digits, or one of `names` in either case (the first is `least`).
fn value(text: &str, least: u32, most: u32, names: &[&str]) -> Option<u32> {
    if text.is_empty() || text.len() > 3 {
        return None;
    }
    let n = if text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse::<u32>().ok()?
    } else {
        let lower = text.to_ascii_lowercase();
        let at = names.iter().position(|name| *name == lower)?;
        least.saturating_add(u32::try_from(at).ok()?)
    };
    (least..=most).contains(&n).then_some(n)
}

/// The values one item of a field names (`*`, `5`, `1-5`, `*/15`, `9-17/2`, `5/15`), each a bit.
fn item(text: &str, least: u32, most: u32, names: &[&str]) -> Option<u64> {
    let (range, step) = match text.split_once('/') {
        Some((range, step)) => (range, Some(step)),
        None => (text, None),
    };
    let step = match step {
        Some(digits) if !digits.is_empty() && digits.len() <= 2 && digits.bytes().all(|b| b.is_ascii_digit()) => {
            Some(digits.parse::<u32>().ok().filter(|n| (1..=most.max(1)).contains(n))?)
        }
        Some(_) => return None,
        None => None,
    };
    let (from, to) = match range.split_once('-') {
        _ if range == "*" => (least, most),
        Some((a, b)) => (value(a, least, most, names)?, value(b, least, most, names)?),
        // One value with steps runs from it to the field's end.
        None if step.is_some() => (value(range, least, most, names)?, most),
        None => {
            let one = value(range, least, most, names)?;
            (one, one)
        }
    };
    if from > to {
        return None;
    }
    let step = usize::try_from(step.unwrap_or(1)).ok()?;
    Some((from..=to).step_by(step).filter_map(|n| 1u64.checked_shl(n)).fold(0, |mask, bit| mask | bit))
}

/// The values a field names, each a bit.
fn field(text: &str, which: Field) -> Result<u64, CronError> {
    let (least, most) = which.bounds();
    let read = text.split(',').try_fold(0u64, |mask, one| item(one, least, most, which.names()).map(|named| mask | named));
    read.filter(|mask| *mask != 0).ok_or_else(|| CronError::Field { field: which, found: text.chars().take(FOUND_MOST).collect() })
}

/// A day of the month as `15W`: the day whose nearest weekday is meant.
fn near_day(text: &str) -> Option<Result<u8, CronError>> {
    let day = text.strip_suffix(['W', 'w'])?;
    let (least, most) = Field::Day.bounds();
    let read = value(day, least, most, &[]).and_then(|n| u8::try_from(n).ok());
    Some(read.ok_or_else(|| CronError::Field { field: Field::Day, found: text.chars().take(FOUND_MOST).collect() }))
}

/// Cron's days of the week (Sunday 0 or 7) as MailCraft counts them: Monday the lowest bit.
fn weekdays_from_cron(mask: u64) -> u8 {
    bits(mask, 0, 7).filter_map(|day| 1u8.checked_shl((day + 6) % 7)).fold(0, |all, bit| all | bit)
}

impl Cron {
    /// The schedule `text` writes, or why it can't be read.
    pub fn parse(text: &str) -> Result<Cron, CronError> {
        if text.len() > CRON_MOST {
            return Err(CronError::TooLong);
        }
        let mut parts = text.split_ascii_whitespace();
        let (Some(minute), Some(hour), Some(day), Some(month), Some(weekday), None) =
            (parts.next(), parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(CronError::Parts);
        };
        let minutes = field(minute, Field::Minute)?;
        let hours = u32::try_from(field(hour, Field::Hour)?).unwrap_or(HOURS_ALL);
        let (days, near) = match near_day(day) {
            Some(near) => (DAYS_ALL, near?),
            None => (u32::try_from(field(day, Field::Day)?).unwrap_or(DAYS_ALL), 0),
        };
        let months = u16::try_from(field(month, Field::Month)?).unwrap_or(MONTHS_ALL);
        let weekdays = weekdays_from_cron(field(weekday, Field::Weekday)?);
        let cron =
            Cron { minutes: minutes & MINUTES_ALL, hours: hours & HOURS_ALL, days: days & DAYS_ALL, near, months: months & MONTHS_ALL, weekdays };
        if cron.never() { Err(CronError::Never) } else { Ok(cron) }
    }

    /// Whether no date matches: no month it names has a day it names, and it names no day of
    /// the week to run on instead.
    fn never(&self) -> bool {
        if !self.any_weekday() {
            return false;
        }
        let comes = |month: u32| {
            let longest = month.checked_sub(1).and_then(|i| MONTH_DAYS.get(usize::try_from(i).ok()?)).copied().unwrap_or(0);
            if self.near > 0 { u32::from(self.near) <= longest } else { bits(u64::from(self.days), 1, longest).next().is_some() }
        };
        !bits(u64::from(self.months), 1, 12).any(comes)
    }

    /// The schedule as five fields that [`Cron::parse`] reads back as it: `*` for a field
    /// naming every value, else its values in order, runs of them as ranges.
    pub fn written(&self) -> String {
        let day = if self.near > 0 { format!("{}W", self.near) } else { runs_written(u64::from(self.days), 1, 31, u64::from(DAYS_ALL)) };
        // Back to cron's days of the week: Sunday 0.
        let cron_days = bits(u64::from(self.weekdays), 0, 6).filter_map(|day| 1u64.checked_shl((day + 1) % 7)).fold(0, |all, bit| all | bit);
        [
            runs_written(self.minutes, 0, 59, MINUTES_ALL),
            runs_written(u64::from(self.hours), 0, 23, u64::from(HOURS_ALL)),
            day,
            runs_written(u64::from(self.months), 1, 12, u64::from(MONTHS_ALL)),
            runs_written(cron_days, 0, 6, u64::from(WEEKDAYS_ALL)),
        ]
        .join(" ")
    }
}

/// The runs of values `mask` holds from `least` to `most`, each as (first, last).
pub(super) fn runs(mask: u64, least: u32, most: u32) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for n in bits(mask, least, most) {
        match out.last_mut() {
            Some((_, last)) if last.saturating_add(1) == n => *last = n,
            _ => out.push((n, n)),
        }
    }
    out
}

/// A field's values as it's written: `*` where it names every one (`all`).
fn runs_written(mask: u64, least: u32, most: u32, all: u64) -> String {
    if mask == all {
        return "*".to_string();
    }
    let written: Vec<String> = runs(mask, least, most).into_iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect();
    written.join(",")
}
