//! Issue #155: the day view's events side by side where they overlap, each sharing the column
//! only with the events it overlaps (directly or through others). Issue #185: the work week's
//! days and the hours not worked, as Options' work time sets them; the weeks from the first day
//! of the week set, and each day's own hours.

use super::*;

/// Where an event's box is: the room its text is cut to.
fn box_of(drawn: &[Drawn], title: &str) -> egui::Rect {
    let found = drawn.iter().find(|d| d.text.starts_with(&format!("{title}\n")) && d.seen()).map(|d| d.clip);
    found.unwrap_or_else(|| panic!("{title} drawn: {:?}", drawn.iter().map(|d| d.text.as_str()).collect::<Vec<_>>()))
}

#[test]
fn only_events_that_overlap_share_the_column() {
    let (mut a, _) = app("day-lanes");
    let ctx = egui::Context::default();
    // A day with nothing else on it (the sample's meetings repeat).
    a.run("view.calendar", json!({}));
    a.run("calendar.view", json!({"mode": "day"}));
    a.run("calendar.goto", json!({"date": "2027-03-03"}));
    while !a.session.agenda(a.session.local_midnight(a.session.cal_days().0), a.session.local_midnight(a.session.cal_days().1)).is_empty() {
        a.run("calendar.goto", json!({"step": 1}));
    }
    let day = a.session.local_midnight(a.session.cal_days().0);
    let at = |h: i64, m: i64| day + h * 3600 + m * 60;
    for (summary, start, end) in [
        ("Alone in the morning", at(9, 0), at(10, 0)),
        ("First at two", at(14, 0), at(15, 0)),
        ("Long at two", at(14, 0), at(16, 0)),
        ("Half past two", at(14, 30), at(15, 30)),
        ("Alone at five", at(17, 0), at(18, 0)),
    ] {
        a.act(crate::Action::Submit("event.create", json!({"summary": summary, "start": start, "end": end})));
    }
    // A tall window: every hour of the day on screen, nothing scrolled.
    let size = egui::vec2(1200.0, 1600.0);
    for _ in 0..3 {
        drawn_with(&ctx, &mut a, size, vec![]);
    }
    let drawn = drawn_with(&ctx, &mut a, size, vec![]);
    let (morning, five) = (box_of(&drawn, "Alone in the morning"), box_of(&drawn, "Alone at five"));
    let (first, long, half) = (box_of(&drawn, "First at two"), box_of(&drawn, "Long at two"), box_of(&drawn, "Half past two"));
    // Alone: the whole column, as wide as the three overlapping side by side.
    let whole =
        [first, long, half].iter().map(|r| r.max.x).fold(0.0, f32::max) - [first, long, half].iter().map(|r| r.min.x).fold(f32::MAX, f32::min);
    assert!((morning.width() - five.width()).abs() < 1.0 && morning.width() > whole - 8.0, "{morning:?} {five:?} {first:?} {half:?}");
    // The three: a third each, side by side.
    for r in [first, long, half] {
        assert!((r.width() * 3.0 - morning.width()).abs() < 12.0, "{r:?} a third of {morning:?}");
    }
    let mut three = [first, long, half];
    three.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    assert!(three[0].max.x <= three[1].min.x + 1.0 && three[1].max.x <= three[2].min.x + 1.0, "side by side: {three:?}");
}

/// Issue #185: the work week shows the days worked (Sunday to Thursday here), each shading the
/// hours outside the work hours (09:30 to 18:00).
#[test]
fn the_work_week_shows_the_days_worked_and_shades_the_hours_off() {
    let (mut a, _) = app("work-week-days");
    let ctx = egui::Context::default();
    a.run("view.calendar", json!({}));
    a.run("calendar.view", json!({"mode": "workWeek"}));
    a.run("calendar.workTime", json!({"days": [6, 0, 1, 2, 3], "start": "09:30", "end": "18:00"}));
    let size = egui::vec2(1200.0, 1600.0);
    drawn_with(&ctx, &mut a, size, vec![]);
    let out = sized_frame(&ctx, &mut a, size, vec![]);
    let strings: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
    for day in ["Sun", "Mon", "Thu"] {
        assert!(strings.iter().any(|s| s == day), "{day}: {strings:?}");
    }
    for day in ["Fri", "Sat"] {
        assert!(!strings.iter().any(|s| s == day), "{day} isn't worked: {strings:?}");
    }
    // Each day's column: 9½ hours shaded before, 6 after.
    let shade = if a.ui.tokens.dark { egui::Color32::from_black_alpha(70) } else { egui::Color32::from_black_alpha(13) };
    let mut columns: std::collections::BTreeMap<i64, Vec<f32>> = std::collections::BTreeMap::new();
    for s in &out.shapes {
        if let egui::Shape::Rect(r) = &s.shape
            && r.fill == shade
        {
            columns.entry(r.rect.min.x.round() as i64).or_default().push(r.rect.height());
        }
    }
    let days: Vec<&Vec<f32>> = columns.values().filter(|h| h.len() == 2 && (h[0] / h[1] - 9.5 / 6.0).abs() < 0.01).collect();
    assert_eq!(days.len(), 5, "{columns:?}");
}

/// Issue #185: File › Options › Calendar sets the work time: a day clicked is worked, or not.
#[test]
fn options_sets_the_work_days() {
    let (mut a, _) = app("work-time-options");
    let ctx = egui::Context::default();
    a.act(crate::Action::Backstage(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Calendar);
    let tall = egui::vec2(1280.0, 3000.0);
    drawn_text(&ctx, &mut a, tall);
    let drawn = drawn_text(&ctx, &mut a, tall);
    for what in ["Work days", "Work hours", "08:00", "17:00"] {
        assert!(drawn.iter().any(|d| d.text == what), "{what}: {:?}", drawn.iter().map(|d| d.text.as_str()).collect::<Vec<_>>());
    }
    // Saturday, once the page has settled.
    for _ in 0..3 {
        drawn_text(&ctx, &mut a, tall);
    }
    ctx.enable_accesskit();
    let all = named(&ctx, &mut a, tall);
    let sat = all.iter().filter(|n| n.label.as_deref() == Some("Saturday")).find_map(Named::centre).unwrap();
    let press = |pressed| Event::PointerButton { pos: sat, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(sat)], vec![press(true)], vec![press(false)], vec![]] {
        sized_frame(&ctx, &mut a, tall, events);
    }
    assert!(a.session.work_time().works_on(5), "Saturday worked: {:?}", a.session.work_time());
    assert!(a.session.work_time().works_on(0), "Monday still");
}

/// Half an hour in the day view: its title and its time on one line ("Team stand-up 09:30 –
/// 10:00"); the time was a second line that didn't fit, and the title ended in "…".
#[test]
fn a_short_event_shows_its_time_beside_its_title() {
    let (mut a, _) = app("short-event-time");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "day"}));
    let day = mailcraft_engine::model::dates::day_string(a.session.cal_days().0);
    a.session.run("event.create", &json!({"summary": "Quick sync", "start": format!("{day}T10:00"), "end": format!("{day}T10:30")})).unwrap();
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..3 {
        let _ = drawn_text(&ctx, &mut a, size);
    }
    // What's drawn: the letters laid out, not the text given (its cut part isn't drawn).
    let out = sized_frame(&ctx, &mut a, size, vec![]);
    let shown: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text.starts_with("Quick sync") => {
                Some(t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| g.chr)).collect())
            }
            _ => None,
        })
        .collect();
    let chip = shown.first().expect("the event");
    assert!(chip.starts_with("Quick sync") && chip.contains("10:00") && !chip.contains('…'), "{chip:?}");
}

/// The weekdays' headings drawn in a row (`Sun`, `Mon` … or their letters), left to right: those
/// on the line of the first of them found.
fn heading_row(drawn: &[Drawn], names: &[&str]) -> Vec<String> {
    let mut found: Vec<&Drawn> = drawn.iter().filter(|d| names.contains(&d.text.as_str()) && d.seen()).collect();
    found.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
    let Some(y) = found.first().map(|d| d.rect.center().y) else { return Vec::new() };
    found.into_iter().filter(|d| (d.rect.center().y - y).abs() < 2.0).map(|d| d.text.clone()).collect()
}

/// Gap 9: weeks start on the first day of the week set (Sunday here), in the week view, the month
/// view and the side pane's month.
#[test]
fn the_calendar_draws_weeks_from_sunday() {
    let (mut a, _) = app("first-day-sunday");
    let ctx = egui::Context::default();
    a.run("view.calendar", json!({}));
    a.run("calendar.goto", json!({"date": "2026-12-02"}));
    a.run("calendar.view", json!({"mode": "week"}));
    let size = egui::vec2(1400.0, 900.0);
    let short = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    drawn_text(&ctx, &mut a, size);
    assert_eq!(heading_row(&drawn_text(&ctx, &mut a, size), &short), short, "Monday first, the system's here");

    a.run("calendar.firstDay", json!({"day": 6}));
    let sunday_first = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    drawn_text(&ctx, &mut a, size);
    let drawn = drawn_text(&ctx, &mut a, size);
    assert_eq!(heading_row(&drawn, &short), sunday_first, "the week view");
    // The week from Sunday 29 November: its days' numbers under the headings.
    let numbers: Vec<String> = (29..=30).map(|d| d.to_string()).chain((1..=5).map(|d| d.to_string())).collect();
    let numbers: Vec<&str> = numbers.iter().map(String::as_str).collect();
    let heads_y = drawn.iter().find(|d| d.text == "Sun" && d.seen()).map(|d| d.rect.max.y).unwrap_or_default();
    let under: Vec<&Drawn> = drawn.iter().filter(|d| d.rect.min.y > heads_y && d.rect.min.y < heads_y + 40.0).collect();
    assert_eq!(heading_row(&under.into_iter().cloned().collect::<Vec<_>>(), &numbers), numbers, "29 November to 5 December");
    // The side pane's month, by the weekdays' letters.
    assert_eq!(heading_row(&drawn, &["S", "M", "T", "W", "F"]), ["S", "M", "T", "W", "T", "F", "S"], "the small month");

    a.run("calendar.view", json!({"mode": "month"}));
    drawn_text(&ctx, &mut a, size);
    assert_eq!(heading_row(&drawn_text(&ctx, &mut a, size), &short), sunday_first, "the month view");
    assert_eq!(a.session.cal_days().0, mailcraft_engine::model::dates::days_from_civil(2026, 11, 29));
}

/// Gap 9: File › Options › Calendar sets the first day of the week, and each day's own hours.
#[test]
fn options_sets_the_first_day_and_each_days_hours() {
    let (mut a, _) = app("first-day-options");
    let ctx = egui::Context::default();
    a.act(crate::Action::Backstage(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Calendar);
    let tall = egui::vec2(1280.0, 3000.0);
    drawn_text(&ctx, &mut a, tall);
    let strings = drawn_strings(&ctx, &mut a, tall);
    for what in ["First day of week", "Monday", "Different hours each day", "Work hours"] {
        assert!(has(&strings, what), "{what}: {strings:?}");
    }
    // Sunday first: the work days' toggles from it too.
    a.run("calendar.firstDay", json!({"day": 6}));
    drawn_text(&ctx, &mut a, tall);
    let drawn = drawn_text(&ctx, &mut a, tall);
    assert!(drawn.iter().any(|d| d.text == "Sunday"), "chosen");
    assert_eq!(heading_row(&drawn, &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]), ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]);

    // Each day its own hours: a row a day worked, in the week's order, Friday's short.
    a.run("calendar.workDayHours", json!({"eachDay": true}));
    a.run("calendar.workDayHours", json!({"day": 4, "end": "13:00"}));
    drawn_text(&ctx, &mut a, tall);
    let drawn = drawn_text(&ctx, &mut a, tall);
    let strings: Vec<&str> = drawn.iter().map(|d| d.text.as_str()).collect();
    assert!(!strings.contains(&"Work hours"), "the same hours' row gone: {strings:?}");
    let y = |what: &str| drawn.iter().find(|d| d.text == what).map(|d| d.rect.center().y);
    let (monday, friday) = (y("Monday").unwrap(), y("Friday").unwrap());
    assert!(monday < friday, "Monday's row over Friday's");
    assert!(y("Saturday").is_none(), "no row for Saturday, not worked");
    let thirteen = y("13:00").unwrap();
    assert!((thirteen - friday).abs() < 16.0, "13:00 on Friday's row: {thirteen} {friday}");
}
