//! Options' Calendar card (issue #185): the work time, the days worked and the hours between
//! (the same each day or each day's own), which the work week shows and the calendar shades
//! outside of; and the day the calendar's weeks start on.

use mailcraft_engine::model::dates;

use super::*;

/// 1970-01-05, a Monday: the weekdays' names are those of the days from it.
const A_MONDAY: i64 = 4;
/// The latest end of a work day offered.
const LAST_END: u16 = 23 * 60 + 30;
/// The days a week can start on, as Outlook offers them most: Sunday, Monday, Saturday.
const FIRST_DAYS: [u32; 3] = [dates::week::SUNDAY, dates::week::MONDAY, dates::week::SATURDAY];

pub(super) fn calendar(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let w = s.work_time();
    // The weekdays from the first day of the week set, as the calendar's weeks run.
    let first = i64::from(s.first_day());
    let week: Vec<u32> = (0..7).filter_map(|i| u32::try_from((first + i) % 7).ok()).collect();
    card(ui, t, tl!("Calendar"), None, |ui| {
        setting_by(s, "calendar.workTime", ui, t, true, tl!("Work days"), Some(tl!("The work week shows these days")), |ui| {
            // Joined toggles, as the other choices' segments (bare words, lit or not, they were),
            // from the first day of the week as the calendar's weeks are, from where the
            // interface's text starts (the segments go from the right in a right-to-left one
            // themselves; issue #339: they were turned round for the row laid out from its end,
            // and read Sunday to Monday). Each one's whole name on hover and to a screen reader.
            let names: Vec<&str> = week.iter().map(|d| tl!(dates::weekday_short(A_MONDAY + i64::from(*d)))).collect();
            let whole: Vec<&str> = week.iter().map(|d| tl!(dates::weekday_long(A_MONDAY + i64::from(*d)))).collect();
            let on = |i: usize| week.get(i).is_some_and(|d| w.works_on(*d));
            if let Some(d) = widgets::toggle_segments(ui, t, "work-days", &names, &whole, &on).and_then(|i| week.get(i).copied()) {
                let was = w.works_on(d);
                // The last day worked stays: a week has one at least.
                if !(was && w.days.count_ones() == 1) {
                    let days: Vec<u32> = (0..7).filter(|x| if *x == d { !was } else { w.works_on(*x) }).collect();
                    acts.push(Action::Run("calendar.workTime", json!({"days": days})));
                }
            }
        });
        // Each day's own hours (a short Friday), or the same each day: a switch of its own, as
        // the command takes it (`eachDay`, not `on`).
        let by_day = s.work_hours_by_day();
        let each = tl!("Different hours each day");
        setting_by(s, "calendar.workDayHours", ui, t, false, each, Some(tl!("Each work day starts and ends at its own time")), |ui| {
            let mut v = by_day;
            if widgets::switch(ui, t, &mut v, each).changed() {
                acts.push(Action::Run("calendar.workDayHours", json!({"eachDay": v})));
            }
        });
        if by_day {
            for d in week.iter().copied().filter(|d| w.works_on(*d)) {
                let name = tl!(dates::weekday_long(A_MONDAY + i64::from(d)));
                setting_by(s, "calendar.workDayHours", ui, t, false, name, None, |ui| {
                    if let Some((key, m)) = hours_row(s, ui, &format!("work-{d}"), name, s.work_hours_on(d)) {
                        acts.push(Action::Run("calendar.workDayHours", json!({"day": d, key: hhmm(m)})));
                    }
                });
            }
        } else {
            setting_by(s, "calendar.workTime", ui, t, false, tl!("Work hours"), Some(tl!("The calendar shades the hours outside them")), |ui| {
                if let Some((key, m)) = hours_row(s, ui, "work", "", (w.start, w.end)) {
                    acts.push(Action::Run("calendar.workTime", json!({key: hhmm(m)})));
                }
            });
        }
        setting_by(
            s,
            "calendar.firstDay",
            ui,
            t,
            false,
            tl!("First day of week"),
            Some(tl!("The calendar's weeks and months start on this day")),
            |ui| {
                let now = s.first_day();
                let name = |d: u32| tl!(dates::weekday_long(A_MONDAY + i64::from(d)));
                let r = egui::ComboBox::from_id_salt("first-day")
                    .width(160.0)
                    .selected_text(name(now))
                    .show_choices(ui, |ui| {
                        for d in FIRST_DAYS {
                            if ui.selectable_label(d == now, name(d)).clicked() && d != now {
                                acts.push(Action::Run("calendar.firstDay", json!({"day": d})));
                            }
                        }
                    })
                    .response
                    // The setting's name is beside it in the row, which doesn't hand it on.
                    .accessible_name(tl!("First day of week"));
                let mut picked = now;
                crate::drop_down::keys(ui, &r, &mut picked, &FIRST_DAYS);
                if picked != now {
                    acts.push(Action::Run("calendar.firstDay", json!({"day": picked})));
                }
            },
        );
        // Issue #299.
        let w = Switch {
            label: tl!("Reminders over other apps' windows"),
            about: Some(tl!("The Reminders window comes up over the app you're working in, without taking the keyboard from it.")),
            on: s.prefs.reminders_on_top,
            cmd: "view.remindersOnTop",
        };
        switch_row(s, ui, t, false, w, acts);
    });
}

/// A day's hours, a start and an end picked by the half hour (`id` tells the rows apart, `day`
/// names each to a screen reader, before its own name, where there's one a row): which of them
/// changed (`start` or `end`) and to what.
fn hours_row(s: &Session, ui: &mut Ui, id: &str, day: &str, (start, end): (u16, u16)) -> Option<(&'static str, u16)> {
    let named = |what: &str| if day.is_empty() { what.to_string() } else { format!("{day}, {what}") };
    let (start_name, end_name) = (named(tl!("Start time")), named(tl!("End time")));
    ui.horizontal(|ui| {
        let start_id = format!("{id}-start");
        let end_id = format!("{id}-end");
        let pick_start = |ui: &mut Ui| time_choice(s, ui, &start_id, &start_name, start, 0..=end.saturating_sub(30));
        // The last end in the list is 23:30, so midnight isn't read as the day's start.
        let pick_end = |ui: &mut Ui| time_choice(s, ui, &end_id, &end_name, end, (start + 30)..=LAST_END.max(end));
        let (a, b) = if from_end(ui) {
            let e = pick_end(ui);
            ui.label("–");
            (pick_start(ui), e)
        } else {
            let a = pick_start(ui);
            ui.label("–");
            (a, pick_end(ui))
        };
        a.map(|m| ("start", m)).or_else(|| b.map(|m| ("end", m)))
    })
    .inner
}

/// Whether a row is laid out from its end: its parts go in the other way round, to read in
/// order.
fn from_end(ui: &Ui) -> bool {
    ui.layout().prefer_right_to_left() != crate::i18n::current().rtl()
}

/// `08:30`, as the command takes a time.
fn hhmm(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// A time of day picked by the half hour within `range` (minutes past midnight): the one
/// picked, when it's another.
fn time_choice(s: &Session, ui: &mut Ui, id: &str, name: &str, now: u16, range: std::ops::RangeInclusive<u16>) -> Option<u16> {
    let shown = |m: u16| crate::i18n::time_box(u32::from(m / 60 % 24), u32::from(m % 60), s.clock.style);
    let mut picked = None;
    let r = egui::ComboBox::from_id_salt(id).selected_text(shown(now)).width(96.0).show_choices(ui, |ui| {
        for m in range.step_by(30) {
            if ui.selectable_label(m == now, shown(m)).clicked() && m != now {
                picked = Some(m);
            }
        }
    });
    widgets::named(ui, &r.response, name, true, None);
    picked
}
