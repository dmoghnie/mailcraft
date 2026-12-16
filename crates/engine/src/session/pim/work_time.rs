//! Work time (issue #185), as Outlook's Calendar options keep it: the days of the week worked and
//! the hours between, the same each day or each day's own, which the work week shows and the day
//! and week views shade outside of; and the day the calendar's weeks start on.

use mailcraft_model::pim::work_hours::{WorkPeriod, work_spans};

use super::*;

/// The weekdays worked (0 Monday … 6 Sunday), from the one that starts the working week: the
/// first worked after one that isn't (Sunday for Sunday to Thursday), looked for from the day
/// weeks start on (`first`), which starts it when every day is worked.
fn week_from(days: u8, first: u32) -> Vec<u32> {
    let worked = |w: u32| days & (1 << (w % 7)) != 0;
    let first = first % 7;
    let start = (first..first + 7).find(|w| worked(*w) && !worked(w + 6)).unwrap_or(first);
    (start..start + 7).filter(|w| worked(*w)).map(|w| w % 7).collect()
}

/// A change to each day's own hours (`calendar.workDayHours`): what isn't given is kept.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorkDayHoursChange {
    /// Each day has its own hours (`true`, every day's starting as the work time's) or they're
    /// the same each day (`false`).
    pub each_day: Option<bool>,
    /// The day whose own hours `start` and `end` are (0 Monday … 6 Sunday).
    pub day: Option<u32>,
    /// Minutes past midnight.
    pub start: Option<u16>,
    pub end: Option<u16>,
}

/// Hours of a day that can be worked: starting before they end, by midnight.
fn hours_ok(start: u16, end: u16) -> bool {
    start < end && end <= 24 * 60
}

fn hours_refused() -> CmdError {
    CmdError::Params("the work day ends after it starts, by midnight".into())
}

impl Session {
    /// The work time, as set: Monday to Friday, 08:00 to 17:00, when none is.
    pub fn work_time(&self) -> WorkPeriod {
        let w = self.prefs.work_time;
        if w.days & 0x7f == 0 || w.end <= w.start { WorkPeriod::default() } else { w }
    }

    /// Whether each day worked has its own hours.
    pub fn work_hours_by_day(&self) -> bool {
        !self.prefs.work_day_hours.is_empty()
    }

    /// The hours worked on a weekday (0 Monday … 6 Sunday): its own when each day has them,
    /// else the work time's (also for a day not worked, and one whose kept hours are amiss).
    pub fn work_hours_on(&self, weekday: u32) -> (u16, u16) {
        let w = self.work_time();
        u8::try_from(weekday)
            .ok()
            .and_then(|d| self.prefs.work_day_hours.get(&d))
            .copied()
            .filter(|(a, b)| hours_ok(*a, *b))
            .unwrap_or((w.start, w.end))
    }

    /// The work time as periods: the whole week's one, or one a day worked when each day has its
    /// own hours.
    pub fn work_periods(&self) -> Vec<WorkPeriod> {
        let w = self.work_time();
        if !self.work_hours_by_day() {
            return vec![w];
        }
        (0..7u32)
            .filter(|d| w.works_on(*d))
            .map(|d| {
                let (start, end) = self.work_hours_on(d);
                WorkPeriod { days: 1 << d, start, end }
            })
            .collect()
    }

    /// The day the calendar's weeks start on (0 Monday … 6 Sunday): the one chosen, else the
    /// system's.
    pub fn first_day(&self) -> u32 {
        self.prefs.first_day.filter(|d| *d < 7).map_or(self.system_first_day % 7, u32::from)
    }

    /// Set the day the calendar's weeks start on (0 Monday … 6 Sunday).
    pub fn set_first_day(&mut self, day: u32) -> CmdResult {
        let d = u8::try_from(day).ok().filter(|d| *d < 7).ok_or_else(|| CmdError::Params(format!("a day is 0 (Monday) to 6 (Sunday), not {day}")))?;
        self.prefs.first_day = Some(d);
        self.clock = self.clock.weeks_from(u32::from(d));
        Ok(serde_json::json!({"day": d}))
    }

    /// The local days the work week shows, in order: the week's worked days, the week starting
    /// on the first of them on or before the day shown; or the next one, when that ended before
    /// the calendar's week of the day shown starts (a Sunday off that starts the week shows the
    /// Monday to Friday after it, as the Week view does).
    pub fn work_week_days(&self) -> Vec<i64> {
        let d = self.cal_day();
        let first_day = self.first_day();
        let week = week_from(self.work_time().days, first_day);
        let (Some(first), Some(last)) = (week.first().copied(), week.last().copied()) else { return Vec::new() };
        let after = |from: u32, to: u32| (i64::from(to) - i64::from(from)).rem_euclid(7);
        let mut start = d - after(first, weekday_index(d));
        let week_starts = d - after(first_day, weekday_index(d));
        if start + after(first, last) < week_starts {
            start += 7;
        }
        week.iter().map(|w| start + after(first, *w)).collect()
    }

    /// The local days the day and week views show, in order (the work week's may skip days).
    pub fn cal_day_list(&self) -> Vec<i64> {
        if self.cal_mode == CalMode::WorkWeek {
            return self.work_week_days();
        }
        let (d0, d1) = self.cal_days();
        (d0..d1).collect()
    }

    /// When the user works between `from` and `to` (Unix seconds), in this computer's time.
    pub fn work_spans(&self, from: i64, to: i64) -> Vec<(i64, i64)> {
        work_spans(&self.work_periods(), from, to, |t| self.clock.offset_at(t))
    }

    /// When a calendar's owner works between `from` and `to`: a colleague's hours when their
    /// server gave them with their free/busy time, else the user's own.
    pub fn calendar_work_spans(&self, account: &str, calendar: &str, from: i64, to: i64) -> Vec<(i64, i64)> {
        match self.calendar_work(account, calendar) {
            Some(hours) => hours.spans(from, to),
            None => self.work_spans(from, to),
        }
    }

    /// Change the work time: the days worked (0 Monday … 6 Sunday) and the hours between
    /// (minutes past midnight) the same each day; what isn't given kept. Nothing changes when
    /// any of it is refused, and hours aren't taken while each day has its own: they'd change
    /// none of them.
    pub fn set_work_time(&mut self, days: Option<&[u32]>, start: Option<u16>, end: Option<u16>) -> CmdResult {
        if (start.is_some() || end.is_some()) && self.work_hours_by_day() {
            return Err(CmdError::Params("each day has its own hours: calendar.workDayHours sets them".into()));
        }
        let mut w = self.work_time();
        if let Some(days) = days {
            if let Some(bad) = days.iter().find(|d| **d > 6) {
                return Err(CmdError::Params(format!("a day is 0 (Monday) to 6 (Sunday), not {bad}")));
            }
            w.days = days.iter().fold(0, |b, d| b | (1 << d));
            if w.days == 0 {
                return Err(CmdError::Params("at least one day is worked".into()));
            }
        }
        w.start = start.unwrap_or(w.start);
        w.end = end.unwrap_or(w.end);
        if !hours_ok(w.start, w.end) {
            return Err(hours_refused());
        }
        self.prefs.work_time = w;
        Ok(self.work_json())
    }

    /// Change each day's own hours: whether each day has them, and one day's (minutes past
    /// midnight); what isn't given kept. Nothing changes when any of it is refused.
    pub fn set_work_day_hours(&mut self, c: WorkDayHoursChange) -> CmdResult {
        let w = self.work_time();
        let mut by_day = self.prefs.work_day_hours.clone();
        match c.each_day {
            Some(true) if by_day.is_empty() => by_day = (0..7u8).map(|d| (d, (w.start, w.end))).collect(),
            Some(false) => by_day.clear(),
            _ => {}
        }
        if let Some(day) = c.day {
            let d =
                u8::try_from(day).ok().filter(|d| *d < 7).ok_or_else(|| CmdError::Params(format!("a day is 0 (Monday) to 6 (Sunday), not {day}")))?;
            if by_day.is_empty() {
                return Err(CmdError::Params("each day has the same hours: calendar.workTime sets them".into()));
            }
            let (start, end) = self.work_hours_on(day);
            let hours = (c.start.unwrap_or(start), c.end.unwrap_or(end));
            if !hours_ok(hours.0, hours.1) {
                return Err(hours_refused());
            }
            by_day.insert(d, hours);
        } else if c.start.is_some() || c.end.is_some() {
            return Err(CmdError::Params("`start` and `end` are a day's: give `day` too".into()));
        }
        // Days kept from a file are only weekdays with hours a day can have.
        by_day.retain(|d, (a, b)| *d < 7 && hours_ok(*a, *b));
        self.prefs.work_day_hours = by_day;
        Ok(self.work_json())
    }

    /// The work time as the command gives it back.
    fn work_json(&self) -> serde_json::Value {
        let hm = |m: u16| format!("{:02}:{:02}", m / 60, m % 60);
        let w = self.work_time();
        let days: Vec<u32> = (0..7).filter(|d| w.works_on(*d)).collect();
        let mut out = serde_json::json!({ "days": days, "start": hm(w.start), "end": hm(w.end), "eachDay": self.work_hours_by_day() });
        if self.work_hours_by_day() {
            let hours: Vec<serde_json::Value> = days
                .iter()
                .map(|d| {
                    let (a, b) = self.work_hours_on(*d);
                    serde_json::json!({"day": d, "start": hm(a), "end": hm(b)})
                })
                .collect();
            out["hours"] = serde_json::Value::Array(hours);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::week_from;

    #[test]
    fn the_working_week_starts_after_the_days_off() {
        assert_eq!(week_from(0b001_1111, 0), [0, 1, 2, 3, 4], "Monday to Friday");
        assert_eq!(week_from(0b100_1111, 0), [6, 0, 1, 2, 3], "Sunday to Thursday");
        assert_eq!(week_from(0b111_1111, 0), [0, 1, 2, 3, 4, 5, 6], "every day: from Monday");
        assert_eq!(week_from(0b001_0101, 0), [0, 2, 4], "Monday, Wednesday, Friday");
        assert!(week_from(0, 0).is_empty());
    }

    #[test]
    fn the_working_week_follows_the_first_day_of_the_week() {
        // Weeks from Sunday: Monday to Friday stays so, and every day starts on Sunday.
        assert_eq!(week_from(0b001_1111, 6), [0, 1, 2, 3, 4]);
        assert_eq!(week_from(0b111_1111, 6), [6, 0, 1, 2, 3, 4, 5]);
        assert_eq!(week_from(0b100_1111, 6), [6, 0, 1, 2, 3], "Sunday to Thursday");
        // Weeks from Saturday: every day from it.
        assert_eq!(week_from(0b111_1111, 5), [5, 6, 0, 1, 2, 3, 4]);
        // Days apart: from the first of them in the week.
        assert_eq!(week_from(0b101_0100, 5), [6, 2, 4], "Sunday, Wednesday and Friday");
        assert_eq!(week_from(0b101_0100, 0), [2, 4, 6], "Wednesday, Friday and Sunday");
        assert_eq!(week_from(0b001_0101, 6), [0, 2, 4]);
    }
}
