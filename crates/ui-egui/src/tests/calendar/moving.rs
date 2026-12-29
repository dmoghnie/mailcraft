//! Issue #192: an event dragged in the week, its all-day strip and the month moves, all of it,
//! where it was let go; Esc while dragging leaves it; one that repeats isn't dragged.

use serde_json::Value;

use super::*;

fn texts(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<Drawn> {
    drawn_with(ctx, a, windows::layout::SIZE.with(std::cell::Cell::get), events)
}

fn at(drawn: &[Drawn], what: &str) -> egui::Rect {
    drawn.iter().find(|d| d.text.starts_with(what) && d.seen()).map(|d| d.rect).unwrap_or_else(|| {
        panic!("{what} drawn: {:?}", drawn.iter().map(|d| d.text.as_str()).collect::<Vec<_>>());
    })
}

/// A drag with the primary button from `from` to `to`, a frame at each step; `esc`: Esc pressed
/// on the way.
fn drag(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, to: egui::Pos2, esc: bool) {
    drag_with(ctx, a, from, to, esc, Modifiers::NONE);
}

/// The same with `modifiers` held.
fn drag_with(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, to: egui::Pos2, esc: bool, modifiers: Modifiers) {
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
    texts(ctx, a, vec![Event::PointerMoved(from)]);
    texts(ctx, a, vec![press(from, true)]);
    for k in 1..=4 {
        let p = from + (to - from) * (k as f32 / 4.0);
        let mut events = vec![Event::PointerMoved(p)];
        if esc && k == 2 {
            events.push(Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        }
        texts(ctx, a, events);
    }
    texts(ctx, a, vec![press(to, false)]);
    texts(ctx, a, vec![]);
}

/// The calendar in `mode`, with events made on the second day shown: `made` gives each's
/// parameters but the day. Their uids, and what's drawn.
fn calendar_with(name: &str, mode: &str, made: &[Value]) -> (MailApp, egui::Context, Vec<String>, i64) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    a.run("view.calendar", json!({}));
    a.run("calendar.view", json!({"mode": mode}));
    let day = a.session.cal_days().0 + if mode == "month" { 9 } else { 1 };
    let date = mailcraft_engine::model::dates::day_string(day);
    let mut uids = Vec::new();
    for p in made {
        let mut p = p.clone();
        for key in ["start", "end"] {
            if let Some(t) = p.get(key).and_then(Value::as_str).map(|t| format!("{date}{t}")) {
                p[key] = json!(t);
            }
        }
        let r = a.session.run("event.create", &p).unwrap();
        uids.push(r["uid"].as_str().unwrap().to_string());
    }
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    (a, ctx, uids, day)
}

/// How far apart the days' columns are: from one day's number in the headings (above `above`,
/// right of the hours' "All day", not the side pane's month) to the next.
fn column_step(drawn: &[Drawn], above: f32) -> f32 {
    let left = at(drawn, "All day").max.x;
    let mut xs: Vec<f32> = drawn
        .iter()
        .filter(|d| d.seen() && d.rect.max.y < above && d.rect.min.x > left && d.text.parse::<u32>().is_ok())
        .map(|d| d.rect.center().x)
        .collect();
    xs.sort_by(f32::total_cmp);
    xs.windows(2).map(|w| w[1] - w[0]).find(|d| *d > 20.0).expect("the days' columns")
}

fn when(a: &MailApp, uid: &str) -> (i64, i64) {
    let e = &a.session.find_event(uid).unwrap().1.event;
    (e.start, e.end)
}

#[test]
fn an_event_dragged_in_the_week_moves_to_that_day_and_time() {
    let (mut a, ctx, uids, _) = calendar_with("move-week", "week", &[json!({"summary": "Colour grade", "start": "T10:00", "end": "T11:00"})]);
    let (start, end) = when(&a, &uids[0]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let r = at(&drawn, "Colour grade");
    // An hour and a quarter down (46 points an hour): 11:15.
    let next_day = a.session.local_midnight(a.session.cal_days().0 + 2) - a.session.local_midnight(a.session.cal_days().0 + 1);
    let from = r.center();
    drag(&ctx, &mut a, from, from + egui::vec2(0.0, 46.0 * 1.25), false);
    assert_eq!(when(&a, &uids[0]), (start + 4500, end + 4500), "an hour and a quarter later");
    assert!(a.ui.dialog.is_none(), "dragged, not opened");
    // To the next day: as far across as a day's column is (from one day's number to the next).
    let drawn = texts(&ctx, &mut a, vec![]);
    let r = at(&drawn, "Colour grade");
    let step = column_step(&drawn, r.min.y);
    drag(&ctx, &mut a, r.center(), r.center() + egui::vec2(step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start + 4500 + next_day, end + 4500 + next_day), "a day later");

    // Esc on the way: where it was.
    let drawn = texts(&ctx, &mut a, vec![]);
    let r = at(&drawn, "Colour grade");
    drag(&ctx, &mut a, r.center(), r.center() + egui::vec2(0.0, 92.0), true);
    assert_eq!(when(&a, &uids[0]), (start + 4500 + next_day, end + 4500 + next_day), "called off");
    // A click still opens it.
    let drawn = texts(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, at(&drawn, "Colour grade").center());
    assert!(matches!(a.ui.dialog, Some(Dialog::Event(_))), "opened");
}

#[test]
fn an_all_day_event_and_one_in_the_month_move_by_days() {
    let (mut a, ctx, uids, _) = calendar_with(
        "move-month",
        "month",
        &[json!({"summary": "Festival", "start": "", "allDay": true}), json!({"summary": "Lunch", "start": "T12:00", "end": "T13:00"})],
    );
    let festival = when(&a, &uids[0]);
    let lunch = when(&a, &uids[1]);
    let drawn = texts(&ctx, &mut a, vec![]);
    // A week down in the month: the same weekday a week on.
    let f = at(&drawn, "Festival");
    let rows: Vec<f32> = {
        // The month's own day numbers (not the side pane's small month, left of its headings).
        let side = at(&drawn, "Mon").min.x - 40.0;
        let mut ys: Vec<f32> =
            drawn.iter().filter(|d| d.seen() && d.rect.min.x > side && d.text.parse::<u32>().is_ok()).map(|d| d.rect.center().y).collect();
        ys.sort_by(f32::total_cmp);
        ys.dedup_by(|x, y| (*x - *y).abs() < 4.0);
        ys
    };
    let week = rows.windows(2).map(|w| w[1] - w[0]).find(|d| *d > 30.0).expect("the month's rows");
    drag(&ctx, &mut a, f.center(), f.center() + egui::vec2(0.0, week), false);
    assert_eq!(when(&a, &uids[0]), (festival.0 + 7 * 86_400, festival.1 + 7 * 86_400), "a week on, all day");
    assert!(a.session.find_event(&uids[0]).unwrap().1.event.all_day);
    // Festival gone from the day, Lunch is where it was.
    let drawn = texts(&ctx, &mut a, vec![]);
    let l = at(&drawn, "12:00 Lunch");
    drag(&ctx, &mut a, l.center(), l.center() + egui::vec2(0.0, week), false);
    let back = a.session.local_midnight(a.session.clock.local(lunch.0).div_euclid(86_400) + 7)
        - a.session.local_midnight(a.session.clock.local(lunch.0).div_euclid(86_400));
    assert_eq!(when(&a, &uids[1]), (lunch.0 + back, lunch.1 + back), "a week on, at noon");

    // In the week, the all-day strip: a day earlier.
    a.run("calendar.goto", json!({"date": mailcraft_engine::model::dates::day_string(a.session.clock.utc(when(&a, &uids[0]).0).div_euclid(86_400))}));
    a.run("calendar.view", json!({"mode": "week"}));
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let f = at(&drawn, "Festival");
    let step = column_step(&drawn, f.min.y);
    let before = when(&a, &uids[0]);
    drag(&ctx, &mut a, f.center(), f.center() - egui::vec2(step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (before.0 - 86_400, before.1 - 86_400), "a day earlier");
}

#[test]
fn a_repeating_event_isnt_dragged() {
    let (mut a, ctx, uids, _) =
        calendar_with("move-repeating", "week", &[json!({"summary": "Stand-up", "start": "T09:00", "end": "T09:30", "repeat": "daily"})]);
    let before = when(&a, &uids[0]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let r = at(&drawn, "Stand-up");
    drag(&ctx, &mut a, r.center(), r.center() + egui::vec2(0.0, 92.0), false);
    assert_eq!(when(&a, &uids[0]), before, "it stays");
}

/// With calendars side by side, an event dropped on a day in another calendar's pane goes to
/// that day, still in its own calendar (it went to its own pane's last day).
#[test]
fn an_event_dropped_in_another_calendars_pane_goes_to_that_day() {
    let (mut a, ctx, uids, day) = calendar_with("move-side", "week", &[json!({"summary": "Colour grade", "start": "T10:00", "end": "T11:00"})]);
    a.run("calendar.sideBySide", json!({"on": true}));
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let r = at(&drawn, "Colour grade");
    let calendar = a.session.find_event(&uids[0]).unwrap().1.calendar.clone();
    // Two days on, in the pane farthest from its own.
    let (_, _, dd) = mailcraft_engine::model::dates::civil_from_days(day + 2);
    let left = at(&drawn, "All day").max.x;
    let target = drawn
        .iter()
        .filter(|d| d.seen() && d.text == dd.to_string() && d.rect.max.y < r.min.y && d.rect.min.x > left)
        .max_by(|x, y| (x.rect.center().x - r.center().x).abs().total_cmp(&(y.rect.center().x - r.center().x).abs()))
        .map(|d| d.rect.center().x)
        .expect("the day in the other pane");
    assert!((target - r.center().x).abs() > 100.0, "in another pane");
    let (start, end) = when(&a, &uids[0]);
    let two = a.session.local_midnight(day + 2) - a.session.local_midnight(day);
    drag(&ctx, &mut a, r.center(), egui::pos2(target, r.center().y), false);
    assert_eq!(when(&a, &uids[0]), (start + two, end + two), "two days on");
    assert_eq!(a.session.find_event(&uids[0]).unwrap().1.calendar, calendar, "in its own calendar");
}

/// Issue #212: dragged over the hours of a day, the half hours from where it was pressed to where
/// it was let go make a new event that long (a click made half an hour's); upward too.
#[test]
fn hours_dragged_over_make_an_event_that_long() {
    let (mut a, ctx, _, _) = calendar_with("drag-new", "day", &[]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let (three, four) = (at(&drawn, "15:00"), at(&drawn, "16:00"));
    let hour = four.center().y - three.center().y;
    assert!(hour > 20.0, "{hour}");
    let x = three.max.x + 120.0;
    let form = |a: &MailApp| match &a.ui.dialog {
        Some(crate::Dialog::Event(f)) => Some((f.start.clone(), f.end.clone())),
        _ => None,
    };
    drag(&ctx, &mut a, egui::pos2(x, three.center().y + hour * 0.25), egui::pos2(x, four.center().y + hour * 0.75), false);
    assert_eq!(form(&a), Some(("15:00".into(), "17:00".into())), "from 15:00 to the end of the half hour let go in");
    a.ui.dialog = None;
    drag(&ctx, &mut a, egui::pos2(x, four.center().y + hour * 0.25), egui::pos2(x, three.center().y + hour * 0.75), false);
    assert_eq!(form(&a), Some(("15:30".into(), "16:30".into())), "dragged upward");
}

/// Issue #381: a click on a half hour makes an event of that half hour, the one lit up, as a drag
/// over it alone does (it made one an hour long, the form's own length).
#[test]
fn a_click_on_a_half_hour_makes_a_half_hour_event() {
    let (mut a, ctx, _, _) = calendar_with("click-new", "day", &[]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let (three, four) = (at(&drawn, "15:00"), at(&drawn, "16:00"));
    let hour = four.center().y - three.center().y;
    let x = three.max.x + 120.0;
    let form = |a: &MailApp| match &a.ui.dialog {
        Some(crate::Dialog::Event(f)) => Some((f.start.clone(), f.end.clone())),
        _ => None,
    };
    click(&ctx, &mut a, egui::pos2(x, three.center().y + hour * 0.75));
    assert_eq!(form(&a), Some(("15:30".into(), "16:00".into())), "the half hour clicked");
    a.ui.dialog = None;
    click(&ctx, &mut a, egui::pos2(x, three.center().y + hour * 0.25));
    assert_eq!(form(&a), Some(("15:00".into(), "15:30".into())), "the first half");
}

/// Issue #318: an event's top edge dragged changes when it starts, its bottom edge when it ends,
/// in quarter hours, the other kept; a quarter of an hour long at least; Esc on the way leaves it;
/// a click on an edge opens it, as on the rest of its box.
#[test]
fn an_events_edges_dragged_change_its_start_or_end() {
    let (mut a, ctx, uids, _) = calendar_with("edges-week", "week", &[json!({"summary": "Colour grade", "start": "T10:00", "end": "T11:00"})]);
    let (start, end) = when(&a, &uids[0]);
    let drawn = texts(&ctx, &mut a, vec![]);
    // The hours' lines, from their names in the gutter; the event's column from its title.
    let (ten, eleven) = (at(&drawn, "10:00").center().y, at(&drawn, "11:00").center().y);
    let hour = eleven - ten;
    let x = at(&drawn, "Colour grade").center().x;
    // Its top an hour up: it starts at 09:00, ending as it did.
    drag(&ctx, &mut a, egui::pos2(x, ten + 3.0), egui::pos2(x, ten + 3.0 - hour), false);
    assert_eq!(when(&a, &uids[0]), (start - 3600, end), "starts an hour sooner");
    assert!(a.ui.dialog.is_none(), "dragged, not opened");
    // Its bottom half an hour down: it ends at 11:30.
    drag(&ctx, &mut a, egui::pos2(x, eleven - 3.0), egui::pos2(x, eleven - 3.0 + hour / 2.0), false);
    assert_eq!(when(&a, &uids[0]), (start - 3600, end + 1800), "ends half an hour later");
    // Esc on the way: as it was.
    let bottom = eleven - 3.0 + hour / 2.0;
    drag(&ctx, &mut a, egui::pos2(x, bottom), egui::pos2(x, bottom + hour), true);
    assert_eq!(when(&a, &uids[0]), (start - 3600, end + 1800), "called off");
    // Its bottom far above its top: a quarter of an hour long.
    drag(&ctx, &mut a, egui::pos2(x, bottom), egui::pos2(x, bottom - 4.0 * hour), false);
    assert_eq!(when(&a, &uids[0]), (start - 3600, start - 3600 + 900), "a quarter of an hour at least");
    // A click on its top edge opens it.
    texts(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, egui::pos2(x, ten - hour + 3.0));
    assert!(matches!(a.ui.dialog, Some(Dialog::Event(_))), "opened");
}

/// Issue #318: an event in a calendar that can't be changed has no edges to drag: no outline
/// with new times while one is dragged, and its times as they were.
#[test]
fn an_event_that_cant_be_changed_keeps_its_times() {
    let (mut a, ctx, uids, _) = calendar_with("edges-read-only", "week", &[json!({"summary": "Colour grade", "start": "T10:00", "end": "T11:00"})]);
    let before = when(&a, &uids[0]);
    let (account, calendar) = a.session.find_event(&uids[0]).map(|(a, e)| (a.to_string(), e.calendar.clone())).unwrap();
    let mut marked = 0;
    for c in a.session.pim_mut(&account).calendars.iter_mut().filter(|c| c.id == calendar) {
        c.read_only = true;
        marked += 1;
    }
    assert_eq!(marked, 1, "its calendar");
    let drawn = texts(&ctx, &mut a, vec![]);
    let (ten, eleven) = (at(&drawn, "10:00").center().y, at(&drawn, "11:00").center().y);
    let x = at(&drawn, "Colour grade").center().x;
    // Its bottom edge held and pulled down an hour: no outline saying 10:00 – 12:00.
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let (from, to) = (egui::pos2(x, eleven - 3.0), egui::pos2(x, eleven - 3.0 + (eleven - ten)));
    texts(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    texts(&ctx, &mut a, vec![press(from, true)]);
    texts(&ctx, &mut a, vec![Event::PointerMoved(from.lerp(to, 0.5))]);
    let held = texts(&ctx, &mut a, vec![Event::PointerMoved(to)]);
    texts(&ctx, &mut a, vec![press(to, false)]);
    assert!(!held.iter().any(|d| d.text.ends_with("10:00 – 12:00")), "{:?}", held.iter().map(|d| &d.text).collect::<Vec<_>>());
    assert_eq!(when(&a, &uids[0]), before, "as it was");
}

/// In Hebrew the calendar runs from the right, as such calendars do: Today at the
/// right of its bar; in the week, the hours at the right and Monday beside them, the days running
/// leftward to Sunday; the month's and the small month's weeks the same. An event dragged a day's
/// column leftward goes a day later, in the week (all day too) and in the month (they stayed
/// Monday at the left).
#[test]
fn the_calendar_runs_from_the_right_in_hebrew() {
    let (mut a, ctx, uids, day) = calendar_with(
        "rtl-week",
        "week",
        &[json!({"summary": "Colour grade", "start": "T10:00", "end": "T11:00"}), json!({"summary": "Festival", "start": "", "allDay": true})],
    );
    a.ui.language = "he".into();
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    // What's drawn with these words alone.
    let exact =
        |drawn: &[Drawn], text: &str| drawn.iter().find(|d| d.text == text && d.seen()).map(|d| d.rect).unwrap_or_else(|| panic!("{text} drawn"));
    let drawn = texts(&ctx, &mut a, vec![]);
    let event = at(&drawn, "Colour grade");
    let hours = exact(&drawn, "10:00");
    assert!(hours.min.x > event.max.x, "the hours right of the days: {hours:?} {event:?}");
    // The week's days by their numbers over the hours, between the window's edge and the hours.
    let first = a.session.cal_days().0;
    let xs: Vec<f32> = (0..7)
        .map(|i| {
            let (_, _, dd) = mailcraft_engine::model::dates::civil_from_days(first + i);
            let found = drawn.iter().filter(|d| d.seen() && d.text == dd.to_string() && d.rect.max.y < event.min.y && d.rect.max.x < hours.min.x);
            found.map(|d| d.rect.center().x).fold(f32::NAN, f32::max)
        })
        .collect();
    assert!(xs.windows(2).all(|w| w[0] > w[1] + 20.0), "Monday at the right, Sunday at the left: {xs:?}");
    let (today, week) = (exact(&drawn, tl!("Today")), exact(&drawn, tl!("Week")));
    assert!(today.min.x > week.max.x, "Today at the bar's right: {today:?} {week:?}");
    // A day's column to the left: a day later.
    let step = xs[0] - xs[1];
    let (start, end) = when(&a, &uids[0]);
    let next_day = a.session.local_midnight(day + 1) - a.session.local_midnight(day);
    drag(&ctx, &mut a, event.center(), event.center() - egui::vec2(step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start + next_day, end + next_day), "a day later");
    // All day too, from the all-day strip.
    let festival = at(&texts(&ctx, &mut a, vec![]), "Festival");
    let before = when(&a, &uids[1]);
    drag(&ctx, &mut a, festival.center(), festival.center() - egui::vec2(step, 0.0), false);
    assert_eq!(when(&a, &uids[1]), (before.0 + 86_400, before.1 + 86_400), "all day, a day later");

    // The month: Monday's heading right of Tuesday's, in the month and the small months.
    a.run("calendar.view", json!({"mode": "month"}));
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let (mon, tue) = (exact(&drawn, tl!("Mon")), exact(&drawn, tl!("Tue")));
    assert!(mon.min.x > tue.max.x, "the month's Monday right of Tuesday: {mon:?} {tue:?}");
    let letter = |d: &str| tl!(d).chars().next().map(String::from).unwrap_or_default();
    let (small_mon, small_tue) = (exact(&drawn, &letter("Mon")), exact(&drawn, &letter("Tue")));
    assert!(small_mon.min.x > small_tue.max.x, "the small month's too: {small_mon:?} {small_tue:?}");
    // An event a cell to the left: a day later (the one the day has room for; the sample's
    // stand-up is there too).
    let (i, chip) = ["Colour grade", "Festival"]
        .iter()
        .enumerate()
        .find_map(|(i, title)| drawn.iter().find(|d| d.seen() && d.text.contains(title)).map(|d| (i, d.rect)))
        .expect("an event in the month");
    let moved = when(&a, &uids[i]);
    drag(&ctx, &mut a, chip.center(), chip.center() - egui::vec2(mon.center().x - tue.center().x, 0.0), false);
    let later = if i == 1 { 86_400 } else { a.session.local_midnight(day + 2) - a.session.local_midnight(day + 1) };
    assert_eq!(when(&a, &uids[i]), (moved.0 + later, moved.1 + later), "a day later in the month");
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// Where the chip of an all-day event on `day` is in the week's all-day row (`at` gives its
/// title's place): across its column, from that day's number over it; and a column's width.
fn all_day_chip(drawn: &[Drawn], day: i64, title: egui::Rect) -> (egui::Rect, f32) {
    let step = column_step(drawn, title.min.y);
    let left = at(drawn, "All day").max.x;
    let (_, _, dd) = mailcraft_engine::model::dates::civil_from_days(day);
    let x = drawn
        .iter()
        .find(|d| d.seen() && d.text == dd.to_string() && d.rect.max.y < title.min.y && d.rect.min.x > left)
        .map(|d| d.rect.center().x)
        .expect("its day's number");
    (egui::Rect::from_x_y_ranges(x - step / 2.0 + 2.0..=x + step / 2.0 - 2.0, title.y_range()), step)
}

/// An all-day event's ends dragged along the week's all-day row change its first or last day
/// alone, a day long at least; Esc on the way leaves it; Undo puts it back; a click on an end
/// opens it.
#[test]
fn an_all_day_events_ends_are_dragged_along_the_all_day_row() {
    let (mut a, ctx, uids, day) = calendar_with("all-day-ends", "week", &[json!({"summary": "Festival", "start": "", "allDay": true})]);
    let (start, end) = when(&a, &uids[0]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let (chip, step) = all_day_chip(&drawn, day, at(&drawn, "Festival"));
    // Its right end two days on: three days long.
    let right = egui::pos2(chip.max.x - 2.0, chip.center().y);
    drag(&ctx, &mut a, right, right + egui::vec2(2.0 * step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start, end + 2 * 86_400), "two days longer");
    assert!(a.ui.dialog.is_none(), "dragged, not opened");
    // Its left end a day sooner.
    let left = egui::pos2(chip.min.x + 2.0, chip.center().y);
    drag(&ctx, &mut a, left, left - egui::vec2(step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start - 86_400, end + 2 * 86_400), "starts a day sooner");
    // Its right end past its left: a day long, on its first day.
    let right = right + egui::vec2(2.0 * step, 0.0);
    drag(&ctx, &mut a, right, right - egui::vec2(5.0 * step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start - 86_400, start), "a day at least");
    // Esc on the way: as it was.
    let right = egui::pos2(chip.min.x - step + (chip.width() - 2.0), chip.center().y);
    drag(&ctx, &mut a, right, right + egui::vec2(3.0 * step, 0.0), true);
    assert_eq!(when(&a, &uids[0]), (start - 86_400, start), "called off");
    a.run("edit.undo", json!({}));
    assert_eq!(when(&a, &uids[0]), (start - 86_400, end + 2 * 86_400), "Undo: its last day back");
    assert!(a.session.find_event(&uids[0]).unwrap().1.event.all_day, "still all day");
    // A click on its left end opens it.
    texts(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, egui::pos2(chip.min.x - step + 2.0, chip.center().y));
    assert!(matches!(a.ui.dialog, Some(Dialog::Event(_))), "opened");
}

/// In the month, an all-day event's first day's chip drags its start, its last day's its end, to
/// the day the pointer is let go on.
#[test]
fn an_all_day_events_ends_are_dragged_in_the_month() {
    let (mut a, ctx, uids, _) = calendar_with("all-day-ends-month", "month", &[json!({"summary": "Festival", "start": "", "allDay": true})]);
    let (start, end) = when(&a, &uids[0]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let f = at(&drawn, "Festival");
    let heading = |d: &str| drawn.iter().find(|x| x.text == d && x.seen()).map(|x| x.rect).unwrap_or_else(|| panic!("{d} drawn"));
    let (mon, tue) = (heading("Mon"), heading("Tue"));
    let cw = tue.center().x - mon.center().x;
    // Its cell: the column its title is in.
    let col = ((f.center().x - (mon.center().x - cw / 2.0)) / cw).floor();
    let cell_left = mon.center().x - cw / 2.0 + cw * col;
    let (left, right) = (egui::pos2(cell_left + 5.0, f.center().y), egui::pos2(cell_left + cw - 5.0, f.center().y));
    // The second week's third day (`calendar_with`): days before and after it in its row.
    assert!(col > 0.0 && col < 6.0, "{col}");
    // Its end a day on, then put back by Undo.
    drag(&ctx, &mut a, right, right + egui::vec2(cw, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start, end + 86_400), "a day longer");
    assert!(a.ui.dialog.is_none(), "dragged, not opened");
    a.run("edit.undo", json!({}));
    assert_eq!(when(&a, &uids[0]), (start, end), "Undo");
    // Its start a day sooner.
    drag(&ctx, &mut a, left, left - egui::vec2(cw, 0.0), false);
    assert_eq!(when(&a, &uids[0]), (start - 86_400, end), "a day sooner");
}

/// A meeting someone else organized keeps its days: its ends, dragged, change nothing.
#[test]
fn someone_elses_all_day_meeting_keeps_its_days() {
    let (mut a, ctx, uids, day) = calendar_with("all-day-ends-theirs", "week", &[json!({"summary": "Festival", "start": "", "allDay": true})]);
    let account = a.session.find_event(&uids[0]).unwrap().0.to_string();
    for e in a.session.pim_mut(&account).events.iter_mut().filter(|e| e.event.uid == uids[0]) {
        e.event.organizer = Some(mailcraft_engine::model::ical::Attendee { email: "ana@soundlab.example".into(), ..Default::default() });
        e.event.attendees = vec![mailcraft_engine::model::ical::Attendee { email: "riley@studio.example".into(), ..Default::default() }];
    }
    let before = when(&a, &uids[0]);
    let drawn = texts(&ctx, &mut a, vec![]);
    let (chip, step) = all_day_chip(&drawn, day, at(&drawn, "Festival"));
    let right = egui::pos2(chip.max.x - 2.0, chip.center().y);
    drag(&ctx, &mut a, right, right + egui::vec2(2.0 * step, 0.0), false);
    let left = egui::pos2(chip.min.x + 2.0, chip.center().y);
    drag(&ctx, &mut a, left, left - egui::vec2(step, 0.0), false);
    assert_eq!(when(&a, &uids[0]), before, "as it was");
}

/// The edges dragged of an all-day event and a timed one are the pointer's alone, as a timed
/// event's are in `access::calendar::nothing_among_the_days_is_nameless` (which has no all-day
/// event): nothing of them is told to a screen reader, so nothing nameless is, and Tab stops on
/// none. The event's box is what's read and tabbed to, its times to change in its window.
#[test]
fn an_events_edges_are_the_pointers_alone() {
    let made = [json!({"summary": "Festival", "start": "", "allDay": true}), json!({"summary": "Colour grade", "start": "T10:00", "end": "T11:00"})];
    let (mut a, ctx, _, _) = calendar_with("edges-quiet", "week", &made);
    ctx.enable_accesskit();
    for _ in 0..2 {
        texts(&ctx, &mut a, vec![]);
    }
    let out = sized_frame(&ctx, &mut a, windows::layout::SIZE.with(std::cell::Cell::get), vec![]);
    let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
    use egui::accesskit::{Action, Node, Role};
    let place = |n: &Node| n.bounds().map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)));
    // An edge: a control a few points across.
    let thin = |r: egui::Rect| r.width() <= 5.5 || r.height() <= 5.5;
    let acts = |n: &Node| n.supports_action(Action::Click) || n.supports_action(Action::Focus);
    let nameless: Vec<String> = nodes
        .iter()
        .filter(|(_, n)| n.supports_action(Action::Click) && place(n).is_some_and(thin))
        .filter(|(_, n)| n.role() == Role::Unknown || n.label().is_none_or(|l| l.trim().is_empty()))
        .map(|(_, n)| format!("{:?} at {:?}", n.role(), n.bounds()))
        .collect();
    assert!(nameless.is_empty(), "nameless edges: {nameless:?}");
    for title in ["Festival", "Colour grade"] {
        // The event's own box is read, and Tab stops on it.
        let named = |n: &Node| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with(&format!("{title}, ")));
        let boxed = nodes.iter().find(|(_, n)| named(n)).map(|(_, n)| n).unwrap_or_else(|| panic!("{title}'s box"));
        assert!(boxed.supports_action(Action::Focus), "{title} is tabbed to");
        let at = place(boxed).unwrap_or_else(|| panic!("{title}'s place"));
        // Nothing else in it is pressed or tabbed to: no control along one of its sides.
        let edges: Vec<String> = nodes
            .iter()
            .filter(|(_, n)| acts(n) && !named(n))
            .filter(|(_, n)| place(n).is_some_and(|r| thin(r) && at.expand(1.0).contains_rect(r)))
            .map(|(_, n)| format!("{:?} {:?} at {:?}", n.role(), n.label(), n.bounds()))
            .collect();
        assert!(edges.is_empty(), "{title}: its edges are told of: {edges:?}");
    }
}

/// Gap 23: an event moved to another calendar of its account only from its form. Dragged onto
/// one in the side pane, it goes there at the time it had (not to a day under the pointer), and
/// Undo moves it back; its right-click menu has Move to calendar with the calendars it can go
/// to. Let go on one it can't go to (a calendar subscribed to, only read), it stays.
#[test]
fn an_event_dragged_onto_a_calendar_or_moved_from_its_menu_goes_there() {
    const WORK: &str = "https://dav.example/cal/work/";
    const ERRANDS: &str = "https://dav.example/cal/errands/";
    let (mut a, _) = app("move-to-calendar");
    let ctx = egui::Context::default();
    let cal = |id: &str, name: &str| mailcraft_engine::model::pim::CalendarInfo { id: id.into(), name: name.into(), ..Default::default() };
    {
        let p = a.session.pim.get_mut("sample").unwrap();
        p.caldav_home = Some("https://dav.example/cal/".into());
        p.calendars.extend([cal(WORK, "Studio work"), cal(ERRANDS, "Errands")]);
    }
    a.run("view.calendar", json!({}));
    a.run("calendar.view", json!({"mode": "week"}));
    a.run("calendar.subscribe", json!({"url": "https://calendar.example/holidays.ics", "name": "Holidays"}));
    let date = mailcraft_engine::model::dates::day_string(a.session.cal_days().0 + 1);
    let r = a.session.run("event.create", &json!({"summary": "Gym", "start": format!("{date}T10:00"), "calendar": WORK})).unwrap();
    let uid = r["uid"].as_str().unwrap().to_string();
    let calendar = |a: &MailApp| a.session.find_event(&uid).unwrap().1.calendar.clone();
    let before = when(&a, &uid);
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }

    let drawn = texts(&ctx, &mut a, vec![]);
    drag(&ctx, &mut a, at(&drawn, "Gym").center(), at(&drawn, "Errands").center(), false);
    assert_eq!((calendar(&a), when(&a, &uid)), (ERRANDS.to_string(), before), "in that calendar, at its time");
    assert!(a.ui.dialog.is_none(), "dragged, not opened");
    a.run("edit.undo", json!({}));
    assert_eq!(calendar(&a), WORK, "Undo");

    // Onto one it can't go to: nothing.
    let drawn = texts(&ctx, &mut a, vec![]);
    drag(&ctx, &mut a, at(&drawn, "Gym").center(), at(&drawn, "Holidays").center(), false);
    assert_eq!((calendar(&a), when(&a, &uid)), (WORK.to_string(), before), "stayed");

    // From its menu: the calendars it can go to, not its own nor one only read.
    let drawn = texts(&ctx, &mut a, vec![]);
    click_at(&ctx, &mut a, at(&drawn, "Gym").center(), egui::PointerButton::Secondary, Modifiers::NONE);
    let menu = texts(&ctx, &mut a, vec![]);
    at(&menu, "Open");
    click(&ctx, &mut a, at(&menu, "Move to calendar").center());
    let offered = texts(&ctx, &mut a, vec![]);
    let choices = |name: &str| offered.iter().filter(|d| d.text == name && d.seen()).count();
    assert_eq!((choices("Errands"), choices("Studio work"), choices("Holidays")), (2, 1, 1), "Errands in the menu and the pane");
    let item = offered.iter().filter(|d| d.text == "Errands" && d.seen()).max_by(|x, y| x.rect.min.x.total_cmp(&y.rect.min.x)).unwrap().rect;
    click(&ctx, &mut a, item.center());
    assert_eq!(calendar(&a), ERRANDS, "moved from the menu");
}

/// Gap 23: a meeting invited at two of the person's addresses is in both accounts under one uid.
/// The menu of one account's copy offered the calendars of whichever account held the uid first,
/// and moved that one's copy; it offers its own account's, and moves its own copy.
#[test]
fn an_events_menu_moves_the_copy_of_its_own_account() {
    use mailcraft_engine::model::pim::{CalendarInfo, Pim, StoredEvent};
    const WORK: &str = "https://dav.example/cal/work/";
    const ERRANDS: &str = "https://dav.example/cal/errands/";
    const ELSEWHERE: &str = "https://dav.example.net/home/";
    let (mut a, _) = app("move-to-calendar-two-accounts");
    let ctx = egui::Context::default();
    let cal = |id: &str, name: &str| CalendarInfo { id: id.into(), name: name.into(), ..Default::default() };
    {
        let p = a.session.pim.get_mut("sample").unwrap();
        p.caldav_home = Some("https://dav.example/cal/".into());
        p.calendars.extend([cal(WORK, "Studio work"), cal(ERRANDS, "Errands")]);
    }
    a.run("view.calendar", json!({}));
    a.run("calendar.view", json!({"mode": "week"}));
    let date = mailcraft_engine::model::dates::day_string(a.session.cal_days().0 + 1);
    let r = a.session.run("event.create", &json!({"summary": "Gym", "start": format!("{date}T10:00"), "calendar": WORK})).unwrap();
    let uid = r["uid"].as_str().unwrap().to_string();
    // The same uid in another account's calendars on its own server, many of them, so that a
    // lookup by the uid alone finds that copy about as often as the sample's.
    let copy = a.session.find_event(&uid).unwrap().1.clone();
    for n in 0..16 {
        let mut p = Pim { caldav_home: Some(ELSEWHERE.into()), ..Default::default() };
        p.calendars = vec![cal(&format!("{ELSEWHERE}main/"), "Main"), cal(&format!("{ELSEWHERE}far/"), "Far away")];
        p.events.push(StoredEvent { calendar: format!("{ELSEWHERE}main/"), href: String::new(), etag: String::new(), dirty: false, ..copy.clone() });
        a.session.pim.insert(format!("elsewhere-{n}"), p);
    }
    let calendar = |a: &MailApp, account: &str| a.session.pim[account].events.iter().find(|e| e.event.uid == uid).unwrap().calendar.clone();
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    click_at(&ctx, &mut a, at(&drawn, "Gym").center(), egui::PointerButton::Secondary, Modifiers::NONE);
    let menu = texts(&ctx, &mut a, vec![]);
    click(&ctx, &mut a, at(&menu, "Move to calendar").center());
    let offered = texts(&ctx, &mut a, vec![]);
    assert!(!offered.iter().any(|d| d.text == "Far away"), "another account's calendar isn't offered");
    let item = offered.iter().filter(|d| d.text == "Errands" && d.seen()).max_by(|x, y| x.rect.min.x.total_cmp(&y.rect.min.x)).unwrap().rect;
    click(&ctx, &mut a, item.center());
    assert_eq!(calendar(&a, "sample"), ERRANDS, "its own copy moved");
    assert!((0..16).all(|n| calendar(&a, &format!("elsewhere-{n}")).ends_with("/main/")), "the others stay");
}

/// The new event's form open, as what Save would send.
fn new_form(a: &MailApp) -> (Value, String) {
    let Some(Dialog::Event(f)) = &a.ui.dialog else { panic!("a form open") };
    assert!(f.uid.is_none() && !f.reading, "a new event's");
    (f.params(), f.guests.clone())
}

/// Issue #539: dragged with Ctrl held, an event stays, and a copy of it opens where it was let go,
/// with nothing stored or sent: the user's own meeting's guests asked anew.
#[test]
fn a_ctrl_drag_opens_a_copy_there() {
    let guests = "Zoe Park <zoe@studio.example>, sam@studio.example";
    let made = json!({"summary": "Colour grade", "location": "Suite 2", "description": "Bring the reels", "start": "T10:00", "end": "T11:00",
        "reminders": [30], "categories": ["Client"], "showAs": "tentative", "attendees": guests});
    let (mut a, ctx, uids, day) = calendar_with("copy-week", "week", &[made]);
    a.session.take_jobs();
    for e in a.session.pim.values_mut().flat_map(|p| &mut p.events).filter(|e| e.event.uid == uids[0]) {
        e.event.attendees[1].optional = true;
    }
    let count = |a: &MailApp| a.session.pim.values().map(|p| p.events.len()).sum::<usize>();
    let (was, events) = (when(&a, &uids[0]), count(&a));
    let drawn = texts(&ctx, &mut a, vec![]);
    let from = at(&drawn, "Colour grade").center();
    drag_with(&ctx, &mut a, from, from + egui::vec2(0.0, 46.0 * 2.0), false, Modifiers::COMMAND);
    assert_eq!((when(&a, &uids[0]), count(&a)), (was, events), "it stays, and nothing is stored");
    let (p, typed) = new_form(&a);
    let date = mailcraft_engine::model::dates::day_string(day);
    assert_eq!((&p["start"], &p["end"]), (&json!(format!("{date}T12:00")), &json!(format!("{date}T13:00"))));
    for (key, value) in [
        ("summary", json!("Colour grade")),
        ("location", json!("Suite 2")),
        ("description", json!("Bring the reels")),
        ("reminders", json!([30])),
        ("categories", json!(["Client"])),
        ("showAs", json!("tentative")),
    ] {
        assert_eq!(p[key], value, "{key}");
    }
    assert!(typed.contains("Zoe Park <zoe@studio.example>") && typed.contains("sam@studio.example"), "{typed}");
    assert!(p.get("uid").is_none());
    // Saved: an event of its own, its guests not yet answered.
    let uid = a.session.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    assert_ne!(uid, uids[0]);
    let e = &a.session.find_event(&uid).unwrap().1.event;
    assert_eq!(e.attendees.iter().filter(|g| g.partstat == "NEEDS-ACTION").count(), 2, "{:?}", e.attendees);
    let optional: Vec<&str> = e.attendees.iter().filter(|g| g.optional).map(|g| g.email.as_str()).collect();
    assert_eq!(optional, ["sam@studio.example"], "as they were invited");
}

/// One occurrence dragged is copied alone; an all-day event's days move with it.
#[test]
fn a_copy_is_of_the_occurrence_dragged_or_of_all_its_days() {
    let made = [
        json!({"summary": "Standup", "start": "T09:00", "end": "T09:15", "repeat": "daily"}),
        json!({"summary": "Festival", "start": "", "allDay": true}),
    ];
    let (a, _, uids, day) = calendar_with("copy-occurrence", "week", &made);
    let items = a.session.agenda(a.session.local_midnight(day), a.session.local_midnight(day + 3));
    let of = |uid: &str| items.iter().filter(|i| i.uid == uid).collect::<Vec<_>>();
    let date = |d: i64| mailcraft_engine::model::dates::day_string(d);
    let second = of(&uids[0])[1];
    let f = crate::pim_dialogs::copy_dragged(&a.session, second, 3600).unwrap();
    let p = f.params();
    assert_eq!((&p["start"], &p["end"]), (&json!(format!("{}T10:00", date(day + 1))), &json!(format!("{}T10:15", date(day + 1)))));
    assert!(f.pattern.is_none() && p.get("occurrence").is_none(), "once: {p}");
    let p = crate::pim_dialogs::copy_dragged(&a.session, of(&uids[1])[0], -2 * 86_400).unwrap().params();
    assert_eq!((&p["start"], &p["end"], &p["allDay"]), (&json!(date(day - 2)), &json!(date(day - 2)), &json!(true)));
}

/// Someone else's meeting copied is an appointment of the user's own: no one invited.
#[test]
fn a_copy_of_someone_elses_meeting_invites_no_one() {
    let (mut a, _) = app("copy-guest");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let review = "review@sample.mailcraft";
    let start = a.session.find_event(review).unwrap().1.event.start;
    a.ui.dialog = Dialog::open_event(&a.session, review, start);
    let Some(Dialog::Event(f)) = &a.ui.dialog else { panic!("open") };
    assert!(f.guest && f.reading);
    let title = f.summary.clone();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "More actions");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Copy to new event");
    let (p, guests) = new_form(&a);
    assert_eq!((p["summary"].as_str(), guests.as_str()), (Some(title.as_str()), ""));
    assert!(a.session.find_event(review).is_some());
}

/// Someone else's meeting can't be moved, but dragged with Ctrl it's copied, as Outlook's is: the
/// press went by it to the hours behind, and an empty new event opened.
#[test]
fn a_ctrl_drag_copies_someone_elses_meeting() {
    let review = "review@sample.mailcraft";
    for (mode, step) in [("week", egui::vec2(0.0, -46.0)), ("schedule", egui::vec2(-60.0, 0.0)), ("month", egui::vec2(0.0, 110.0))] {
        let (mut a, _) = app(&format!("copy-guest-{mode}"));
        let ctx = egui::Context::default();
        a.run("view.calendar", json!({}));
        a.run("calendar.view", json!({"mode": mode}));
        let start = a.session.find_event(review).unwrap().1.event.start;
        let day = a.session.clock.local_day(start);
        a.run("calendar.goto", json!({"date": mailcraft_engine::model::dates::day_string(day)}));
        for _ in 0..4 {
            texts(&ctx, &mut a, vec![]);
        }
        let drawn = texts(&ctx, &mut a, vec![]);
        let from = at(&drawn, if mode == "month" { "14:00 Storyboard" } else { "Storyboard" }).center();
        // Without Ctrl nothing happens.
        drag(&ctx, &mut a, from, from + step, false);
        assert!(a.ui.dialog.is_none(), "{mode}: neither moved nor a new event behind it");
        assert_eq!(a.session.find_event(review).unwrap().1.event.start, start);
        drag_with(&ctx, &mut a, from, from + step, false, Modifiers::COMMAND);
        let (p, guests) = new_form(&a);
        assert_eq!((&p["summary"], guests.as_str()), (&json!("Storyboard review"), ""), "{mode}");
        assert_eq!(a.session.find_event(review).unwrap().1.event.start, start, "{mode}: it stays");
    }
}
