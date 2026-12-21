//! Work time (issue #185), as Outlook's Calendar options keep it: the days of the week worked and
//! the hours between, which the work week shows and the day and week views shade outside of; or,
//! as new Outlook's may be, hours of each day's own (a shorter Friday). A mailbox keeps one set of
//! hours for all its days (Exchange's document and Graph's `workingHours` alike), so it's given
//! the earliest start and the latest end of the days worked, as Microsoft 365 gives new Outlook's
//! own: no hour worked falls outside what colleagues see.

use mailcraft_model::pim::work_hours::{WorkPeriod, work_spans};

use super::*;
use crate::session::DayHours;

mod mailbox;

/// The weekdays worked (0 Monday … 6 Sunday), from the one that starts the working week: the
/// first worked after one that isn't (Sunday for Sunday to Thursday), looked for from the week's
/// first day (`first_day`, issue #444), which starts it when all are.
fn week_from(days: u8, first_day: u32) -> Vec<u32> {
    let worked = |w: u32| days & (1 << (w % 7)) != 0;
    let first = first_day % 7;
    let start = (first..first + 7).find(|w| worked(*w) && !worked(w + 6)).unwrap_or(first);
    (start..start + 7).filter(|w| worked(*w)).map(|w| w % 7).collect()
}

/// A change to each day's own hours (`calendar.workDayHours`, which an organisation may lock
/// apart from the work time): what isn't given is kept.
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

impl Session {
    /// The work time, as set: Monday to Friday, 08:00 to 17:00, when none is.
    pub fn work_time(&self) -> WorkPeriod {
        let w = self.prefs.work_time;
        if w.days & 0x7f == 0 || w.end <= w.start { WorkPeriod::default() } else { w }
    }

    /// Whether the days worked have hours of their own (a weekday's: settings edited by hand
    /// may name others, which nothing reads).
    pub fn hours_each_day(&self) -> bool {
        self.prefs.day_hours.keys().any(|d| *d < 7)
    }

    /// The hours worked on weekday `day` (0 Monday … 6 Sunday): its own when the days have
    /// theirs (one that can't be worked: the work time's).
    pub fn day_hours(&self, day: u32) -> (u16, u16) {
        let w = self.work_time();
        let own = u8::try_from(day).ok().and_then(|d| self.prefs.day_hours.get(&d));
        own.filter(|h| h.start < h.end && h.end <= 24 * 60).map_or((w.start, w.end), |h| (h.start, h.end))
    }

    /// The days and hours worked, one period for each set of hours.
    pub fn work_periods(&self) -> Vec<WorkPeriod> {
        let w = self.work_time();
        let mut out: Vec<WorkPeriod> = Vec::new();
        for d in (0..7).filter(|d| w.works_on(*d)) {
            let (start, end) = self.day_hours(d);
            match out.iter_mut().find(|p| p.start == start && p.end == end) {
                Some(p) => p.days |= 1 << d,
                None => out.push(WorkPeriod { days: 1 << d, start, end }),
            }
        }
        out
    }

    /// The work time as a mailbox keeps it, one set of hours for every day worked: the earliest
    /// start to the latest end (the module's comment says why).
    pub fn work_summary(&self) -> WorkPeriod {
        let w = self.work_time();
        let hours = || self.work_periods().into_iter();
        let start = hours().map(|p| p.start).min().unwrap_or(w.start);
        let end = hours().map(|p| p.end).max().unwrap_or(w.end);
        WorkPeriod { start, end, ..w }
    }

    /// The local days the work week shows, in order: the week's worked days, the week starting
    /// on the first of them on or before the day shown; on a day off after it, the next one's
    /// when more of its days are in the calendar's week of that day (issue #444: on a Sunday,
    /// weeks from Sunday, the coming Monday to Friday, not the last).
    pub fn work_week_days(&self) -> Vec<i64> {
        let d = self.cal_day();
        let first_day = self.first_day();
        let week = week_from(self.work_time().days, first_day);
        let (Some(first), Some(last)) = (week.first().copied(), week.last().copied()) else { return Vec::new() };
        let days = |start: i64| -> Vec<i64> { week.iter().map(|w| start + (i64::from(*w) - i64::from(first)).rem_euclid(7)).collect() };
        let mut start = d - (i64::from(weekday_index(d)) - i64::from(first)).rem_euclid(7);
        let end = start + (i64::from(last) - i64::from(first)).rem_euclid(7);
        let calendar_week = mailcraft_model::dates::week_start(d, first_day);
        let in_week = |start: i64| days(start).iter().filter(|x| (calendar_week..calendar_week + 7).contains(*x)).count();
        if d > end && in_week(start + 7) > in_week(start) {
            start += 7;
        }
        days(start)
    }

    /// The local days the day and week views show, in order (the work week's may skip days).
    pub fn cal_day_list(&self) -> Vec<i64> {
        if self.cal_mode == CalMode::WorkWeek {
            return self.work_week_days();
        }
        let (d0, d1) = self.cal_days();
        (d0..d1).collect()
    }

    /// When the user works between `from` and `to` (Unix seconds): their hours in the zone
    /// they're kept in (this computer's, unless a mailbox's was taken with them).
    pub fn work_spans(&self, from: i64, to: i64) -> Vec<(i64, i64)> {
        work_spans(&self.work_periods(), from, to, |t| self.work_offset_at(t))
    }

    /// When a calendar's owner works between `from` and `to`: a colleague's hours when their
    /// server gave them with their free/busy time, else the user's own.
    pub fn calendar_work_spans(&self, account: &str, calendar: &str, from: i64, to: i64) -> Vec<(i64, i64)> {
        match self.calendar_work(account, calendar) {
            Some(hours) => hours.spans(from, to),
            None => self.work_spans(from, to),
        }
    }

    /// The day the calendar's weeks start on (0 Monday … 6 Sunday): the one chosen, else the
    /// system's (the day its region starts weeks on).
    pub fn first_day(&self) -> u32 {
        self.prefs.first_day.filter(|d| *d < 7).map_or(self.system_first_day % 7, u32::from)
    }

    /// Start the calendar's weeks on the weekday `day` (0 Monday … 6 Sunday, issue #444): the
    /// views, the months and "this week" everywhere, the message list's headings among them.
    pub fn set_first_day(&mut self, day: u8) {
        let day = if day < 7 { day } else { 0 };
        self.prefs.first_day = Some(day);
        self.clock = self.clock.weeks_from(u32::from(day));
        self.refresh_list();
    }

    /// Set the work time: the days worked (0 Monday … 6 Sunday), and the hours between (minutes
    /// past midnight), what isn't given kept; with `day`, that day's own hours (the days having
    /// theirs); without, the same each day (refused while each day has its own).
    pub fn set_work_time(&mut self, days: Option<&[u32]>, start: Option<u16>, end: Option<u16>, day: Option<u32>) -> CmdResult {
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
        let was = (self.prefs.work_time, self.prefs.day_hours.clone());
        let (periods, summary) = (self.work_periods(), self.work_summary());
        match day {
            Some(d) => {
                let d = u8::try_from(d).ok().filter(|d| *d < 7).ok_or_else(|| CmdError::Params("`day` is 0 (Monday) to 6 (Sunday)".into()))?;
                if !self.hours_each_day() {
                    return Err(CmdError::Params("the days don't have hours of their own: turn on `eachDay` first".into()));
                }
                let (s0, e0) = self.day_hours(u32::from(d));
                let h = DayHours { start: start.unwrap_or(s0), end: end.unwrap_or(e0) };
                if h.start >= h.end || h.end > 24 * 60 {
                    return Err(CmdError::Params("the work day ends after it starts, by midnight".into()));
                }
                self.prefs.day_hours.insert(d, h);
            }
            None => {
                // While each day has its own, hours for all would change none of them: refused,
                // said, rather than taken and left unused (or written over every day's own).
                if (start.is_some() || end.is_some()) && self.hours_each_day() {
                    return Err(CmdError::Params(
                        "each day has its own hours: `day` with calendar.workTime, or calendar.workDayHours, sets them".into(),
                    ));
                }
                w.start = start.unwrap_or(w.start);
                w.end = end.unwrap_or(w.end);
                if w.start >= w.end || w.end > 24 * 60 {
                    return Err(CmdError::Params("the work day ends after it starts, by midnight".into()));
                }
            }
        }
        self.prefs.work_time = w;
        if (self.prefs.work_time, &self.prefs.day_hours) != (was.0, &was.1) {
            self.prefs.work_time_set = true;
            if self.work_periods() != periods {
                // The servers that keep one, to be written over.
                self.work_time_changed(self.work_summary() != summary);
            }
        }
        Ok(self.work_json())
    }

    /// Give each day hours of its own (each starting with the work time's), or one set of hours
    /// for all again: those most of the days worked had.
    pub fn set_hours_each_day(&mut self, on: bool) -> CmdResult {
        if on == self.hours_each_day() {
            return Ok(self.work_json());
        }
        let (periods, summary) = (self.work_periods(), self.work_summary());
        let w = self.work_time();
        self.prefs.work_time_set = true;
        if on {
            self.prefs.day_hours = (0..7).map(|d| (d, DayHours { start: w.start, end: w.end })).collect();
        } else {
            // The hours most days worked have (on a tie, those of the day nearest Monday).
            let periods = self.work_periods();
            let most = periods.iter().max_by_key(|p| (p.days.count_ones(), std::cmp::Reverse(p.days.trailing_zeros()))).copied();
            if let Some(p) = most {
                self.prefs.work_time = WorkPeriod { start: p.start, end: p.end, ..w };
            }
            self.prefs.day_hours.clear();
        }
        if self.work_periods() != periods {
            self.work_time_changed(self.work_summary() != summary);
        }
        Ok(self.work_json())
    }

    /// Change each day's own hours: whether each day has them, and one day's (minutes past
    /// midnight); what isn't given kept. Nothing changes when any of it is refused.
    pub fn set_work_day_hours(&mut self, c: WorkDayHoursChange) -> CmdResult {
        if let Some(day) = c.day {
            if day > 6 {
                return Err(CmdError::Params(format!("a day is 0 (Monday) to 6 (Sunday), not {day}")));
            }
            let each_day = c.each_day.unwrap_or_else(|| self.hours_each_day());
            if !each_day {
                return Err(CmdError::Params("each day has the same hours: calendar.workTime sets them".into()));
            }
            // As it would be once each day has its own: the work time's, or that day's.
            let (s0, e0) = if self.hours_each_day() { self.day_hours(day) } else { (self.work_time().start, self.work_time().end) };
            let (start, end) = (c.start.unwrap_or(s0), c.end.unwrap_or(e0));
            if start >= end || end > 24 * 60 {
                return Err(CmdError::Params("the work day ends after it starts, by midnight".into()));
            }
        } else if c.start.is_some() || c.end.is_some() {
            return Err(CmdError::Params("`start` and `end` are a day's: give `day` too".into()));
        }
        if let Some(on) = c.each_day {
            self.set_hours_each_day(on)?;
        }
        match c.day {
            Some(day) => self.set_work_time(None, c.start, c.end, Some(day)),
            None => Ok(self.work_json()),
        }
    }

    /// The work time as the command gives it back: the days, the hours, and each day's own.
    pub(crate) fn work_json(&self) -> serde_json::Value {
        let mut v = work_json(self.work_time());
        if self.hours_each_day() {
            let hm = |m: u16| format!("{:02}:{:02}", m / 60, m % 60);
            let days: Vec<serde_json::Value> = (0..7)
                .map(|d| {
                    let (start, end) = self.day_hours(d);
                    serde_json::json!({ "day": d, "start": hm(start), "end": hm(end) })
                })
                .collect();
            v["eachDay"] = serde_json::json!(days);
        }
        v
    }
}

/// A work time as the command gives it back.
fn work_json(w: WorkPeriod) -> serde_json::Value {
    let hm = |m: u16| format!("{:02}:{:02}", m / 60, m % 60);
    let days: Vec<u32> = (0..7).filter(|d| w.works_on(*d)).collect();
    serde_json::json!({ "days": days, "start": hm(w.start), "end": hm(w.end) })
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
        // Weeks from Sunday (issue #444): a week of every day starts on it; one with days off
        // still starts after them.
        assert_eq!(week_from(0b111_1111, 6), [6, 0, 1, 2, 3, 4, 5], "every day: from Sunday");
        assert_eq!(week_from(0b001_1111, 6), [0, 1, 2, 3, 4], "Monday to Friday whatever the first day");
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
