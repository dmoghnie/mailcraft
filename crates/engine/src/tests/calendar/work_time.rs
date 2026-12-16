//! Issue #185: the work time, the days the work week shows and the hours the calendar shades
//! outside of.

use mailcraft_model::dates::day_string;

use super::*;

/// The local day of `2026-10-24`.
fn day(d: &str) -> i64 {
    let n = |a: usize, b: usize| d[a..b].parse::<u32>().unwrap();
    mailcraft_model::dates::days_from_civil(i64::from(n(0, 4)), n(5, 7), n(8, 10))
}

fn listed(s: &Session) -> Vec<String> {
    s.cal_day_list().into_iter().map(day_string).collect()
}

#[test]
fn the_work_week_shows_the_days_worked() {
    let mut s = sample_session("work-time-days");
    // Saturday 2026-10-24.
    s.run("calendar.goto", &json!({"date": "2026-10-24"})).unwrap();
    s.run("calendar.view", &json!({"mode": "workWeek"})).unwrap();
    assert_eq!(listed(&s), ["2026-10-19", "2026-10-20", "2026-10-21", "2026-10-22", "2026-10-23"], "Monday to Friday to start with");

    // Sunday to Thursday: the week from the Sunday before.
    let r = s.run("calendar.workTime", &json!({"days": [6, 0, 1, 2, 3]})).unwrap();
    assert_eq!(r["days"], json!([0, 1, 2, 3, 6]));
    assert_eq!(listed(&s), ["2026-10-18", "2026-10-19", "2026-10-20", "2026-10-21", "2026-10-22"]);
    assert_eq!(s.cal_days(), (day("2026-10-18"), day("2026-10-23")));

    // Days apart: those alone, the range across them.
    s.run("calendar.workTime", &json!({"days": [0, 2, 4]})).unwrap();
    assert_eq!(listed(&s), ["2026-10-19", "2026-10-21", "2026-10-23"]);
    assert_eq!(s.cal_days(), (day("2026-10-19"), day("2026-10-24")));
    // What it shows is those days': not a Tuesday's event.
    let tuesday = s.local_midnight(day("2026-10-20")) + 10 * 3600;
    s.run("event.create", &json!({"summary": "On a Tuesday", "start": tuesday, "end": tuesday + 3600})).unwrap();
    let events = s.run("calendar.events", &json!({})).unwrap();
    assert!(!events.as_array().unwrap().iter().any(|e| e["summary"] == "On a Tuesday"), "{events}");
    let asked = s.run("calendar.events", &json!({"from": "2026-10-20", "to": "2026-10-20"})).unwrap();
    assert!(asked.as_array().unwrap().iter().any(|e| e["summary"] == "On a Tuesday"), "asked for: {asked}");
    s.run("calendar.goto", &json!({"step": 1})).unwrap();
    assert_eq!(listed(&s), ["2026-10-26", "2026-10-28", "2026-10-30"], "a week on");

    // The week view keeps all seven.
    s.run("calendar.view", &json!({"mode": "week"})).unwrap();
    assert_eq!(s.cal_day_list().len(), 7);
}

#[test]
fn the_work_hours_are_checked_and_kept() {
    let mut s = sample_session("work-time-hours");
    let r = s.run("calendar.workTime", &json!({"start": "09:30", "end": "18:00"})).unwrap();
    assert_eq!((r["start"].as_str(), r["end"].as_str()), (Some("09:30"), Some("18:00")));
    for bad in [
        json!({"days": []}),
        json!({"days": [7]}),
        json!({"days": "monday"}),
        json!({"start": "17:00", "end": "08:00"}),
        json!({"start": "25:00"}),
        json!({"end": "nine"}),
        json!({"start": "18:00"}),
    ] {
        assert!(s.run("calendar.workTime", &bad).is_err(), "{bad}");
    }
    let w = s.work_time();
    assert_eq!((w.start, w.end, w.days), (9 * 60 + 30, 18 * 60, mailcraft_model::pim::work_hours::MONDAY_TO_FRIDAY), "unchanged by those refused");
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["workTime"], json!({"days": 31, "start": 570, "end": 1080}));

    // The hours worked on a Monday, and none on the Saturday.
    let monday = s.local_midnight(day("2026-10-19"));
    assert_eq!(s.work_spans(monday, monday + 86_400), [(monday + 570 * 60, monday + 1080 * 60)]);
    let saturday = s.local_midnight(day("2026-10-24"));
    assert!(s.work_spans(saturday, saturday + 86_400).is_empty());
}

#[test]
fn weeks_and_months_start_on_the_first_day_of_the_week() {
    let mut s = sample_session("work-time-first-day");
    // Wednesday 2026-12-02.
    s.run("calendar.goto", &json!({"date": "2026-12-02"})).unwrap();
    s.run("calendar.view", &json!({"mode": "week"})).unwrap();
    assert_eq!(s.first_day(), 0, "Monday, the system's here");
    assert_eq!(s.cal_days(), (day("2026-11-30"), day("2026-12-07")));

    // The system's region starts its weeks on Sunday: so does the calendar, till one's chosen.
    s.system_first_day = 6;
    assert_eq!(s.cal_days(), (day("2026-11-29"), day("2026-12-06")));
    s.run("calendar.view", &json!({"mode": "month"})).unwrap();
    // December 2026 starts on a Tuesday: its grid from the Sunday before.
    assert_eq!(s.cal_days(), (day("2026-11-29"), day("2026-11-29") + 42));

    // Saturday chosen, kept with the settings.
    let r = s.run("calendar.firstDay", &json!({"day": 5})).unwrap();
    assert_eq!(r["day"], 5);
    assert_eq!(s.cal_days().0, day("2026-11-28"));
    s.run("calendar.view", &json!({"mode": "week"})).unwrap();
    assert_eq!(listed(&s).first().map(String::as_str), Some("2026-11-28"));
    assert_eq!(serde_json::to_value(&s.prefs).unwrap()["firstDay"], 5);
    for bad in [json!({}), json!({"day": 7}), json!({"day": -1}), json!({"day": "sunday"})] {
        assert!(s.run("calendar.firstDay", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.first_day(), 5, "unchanged by those refused");

    // Every day worked: the work week starts on the first day of the week too.
    s.run("calendar.workTime", &json!({"days": [0, 1, 2, 3, 4, 5, 6]})).unwrap();
    s.run("calendar.view", &json!({"mode": "workWeek"})).unwrap();
    assert_eq!(listed(&s).first().map(String::as_str), Some("2026-11-28"));
    // Monday to Friday: from Monday, whatever the first day.
    s.run("calendar.workTime", &json!({"days": [0, 1, 2, 3, 4]})).unwrap();
    assert_eq!(listed(&s).first().map(String::as_str), Some("2026-11-30"));
}

/// A day off that starts the calendar's week shows the work week of that week, the one the
/// Week view shows, not the one before.
#[test]
fn the_work_week_is_in_the_week_the_first_day_starts() {
    let mut s = sample_session("work-time-week-of-first-day");
    s.system_first_day = 6;
    s.run("calendar.view", &json!({"mode": "workWeek"})).unwrap();
    // Sunday 2026-11-29 starts a week; Monday to Friday worked.
    s.run("calendar.goto", &json!({"date": "2026-11-29"})).unwrap();
    assert_eq!(listed(&s), ["2026-11-30", "2026-12-01", "2026-12-02", "2026-12-03", "2026-12-04"]);
    // The Saturday ends the week before: that week's.
    s.run("calendar.goto", &json!({"date": "2026-11-28"})).unwrap();
    assert_eq!(listed(&s), ["2026-11-23", "2026-11-24", "2026-11-25", "2026-11-26", "2026-11-27"]);

    // Weeks from Saturday, Sunday to Thursday worked: the Saturday shows the days after it.
    s.run("calendar.firstDay", &json!({"day": 5})).unwrap();
    s.run("calendar.workTime", &json!({"days": [6, 0, 1, 2, 3]})).unwrap();
    assert_eq!(listed(&s), ["2026-11-29", "2026-11-30", "2026-12-01", "2026-12-02", "2026-12-03"]);
    // The Friday ends the week before: that week's.
    s.run("calendar.goto", &json!({"date": "2026-11-27"})).unwrap();
    assert_eq!(listed(&s), ["2026-11-22", "2026-11-23", "2026-11-24", "2026-11-25", "2026-11-26"]);
}

#[test]
fn each_day_can_have_its_own_hours() {
    let mut s = sample_session("work-time-each-day");
    assert!(s.run("calendar.workDayHours", &json!({"day": 4, "end": "13:00"})).is_err(), "the same hours each day: no day's own");
    let r = s.run("calendar.workDayHours", &json!({"eachDay": true})).unwrap();
    assert_eq!(r["eachDay"], true);
    assert_eq!(r["hours"].as_array().map(Vec::len), Some(5), "{r}");
    // Friday's afternoon off.
    let r = s.run("calendar.workDayHours", &json!({"day": 4, "end": "13:00"})).unwrap();
    assert_eq!(r["hours"][4], json!({"day": 4, "start": "08:00", "end": "13:00"}));
    for bad in [json!({"day": 7, "end": "13:00"}), json!({"day": 4, "start": "14:00"}), json!({"day": "friday", "end": "12:00"})] {
        assert!(s.run("calendar.workDayHours", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.work_hours_on(4), (8 * 60, 13 * 60), "unchanged by those refused");
    let friday = s.local_midnight(day("2026-10-23"));
    assert_eq!(s.work_spans(friday, friday + 86_400), [(friday + 8 * 3600, friday + 13 * 3600)]);
    let thursday = s.local_midnight(day("2026-10-22"));
    assert_eq!(s.work_spans(thursday, thursday + 86_400), [(thursday + 8 * 3600, thursday + 17 * 3600)]);
    // Kept with the settings, and read back.
    let saved = serde_json::to_value(&s.prefs).unwrap();
    let back: crate::Prefs = serde_json::from_value(saved).unwrap();
    assert_eq!(back.work_day_hours.get(&4), Some(&(8 * 60, 13 * 60)));
    // A day's hours kept amiss (a damaged settings file) are the work time's.
    s.prefs.work_day_hours.insert(2, (17 * 60, 9 * 60));
    s.prefs.work_day_hours.insert(9, (60, 120));
    assert_eq!(s.work_hours_on(2), (8 * 60, 17 * 60));
    assert_eq!(s.work_periods().len(), 5);

    // The same hours each day again: every day's are the work time's.
    let r = s.run("calendar.workDayHours", &json!({"eachDay": false})).unwrap();
    assert_eq!(r["eachDay"], false);
    assert!(r.get("hours").is_none());
    assert_eq!(s.work_spans(friday, friday + 86_400), [(friday + 8 * 3600, friday + 17 * 3600)]);
}

/// While each day has its own hours, hours given for every day would change none of them: they
/// are refused, said, rather than taken and left unused.
#[test]
fn every_days_hours_are_refused_while_each_day_has_its_own() {
    let mut s = sample_session("work-time-each-day-start");
    s.run("calendar.workDayHours", &json!({"eachDay": true})).unwrap();
    for bad in [json!({"start": "09:00"}), json!({"end": "16:00"})] {
        let refused = s.run("calendar.workTime", &bad).unwrap_err().to_string();
        assert!(refused.contains("calendar.workDayHours"), "{bad}: {refused}");
    }
    assert!(s.run("calendar.workDayHours", &json!({"start": "09:00"})).is_err(), "a day's: `day` given");
    assert_eq!((s.work_time().start, s.work_hours_on(0)), (8 * 60, (8 * 60, 17 * 60)), "unchanged by those refused");
    // The days worked are still the work time's.
    let r = s.run("calendar.workTime", &json!({"days": [0, 1, 2, 3]})).unwrap();
    assert_eq!(r["days"], json!([0, 1, 2, 3]));
    // The same hours each day again: those are set as before.
    s.run("calendar.workDayHours", &json!({"eachDay": false})).unwrap();
    assert_eq!(s.run("calendar.workTime", &json!({"start": "09:00"})).unwrap()["start"], "09:00");
}

/// The message list's headings by week, search's `this week` and `last week`, and To Do's
/// weeks start on the first day of the week chosen, or the system's, not on Monday.
#[test]
fn the_lists_weeks_start_on_the_first_day_of_the_week() {
    let store = temp("work-time-list-weeks");
    sample::seed_if_empty(&store, NOW).unwrap();
    let mut st = store.load_folder("sample", "Projects").unwrap();
    // NOW is Wednesday 14 October 2026: Tuesday the 13th, Sunday the 11th, Saturday the 10th.
    let at = |d: &str| day(d) * 86_400 + 10 * 3600;
    let m = |uid: u32, subject: &str, date: i64| mailcraft_model::Summary {
        key: mailcraft_model::MessageKey { account: "sample".into(), folder: "Projects".into(), validity: st.validity, uid },
        message_id: format!("m{uid}@studio.example"),
        subject: subject.into(),
        date,
        ..Default::default()
    };
    st.messages =
        vec![m(1, "Tuesday's", at("2026-10-13")).into(), m(2, "Sunday's", at("2026-10-11")).into(), m(3, "Saturday's", at("2026-10-10")).into()];
    store.save_folder("sample", "Projects", &st).unwrap();
    let mut s = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "sample", "folder": "Projects"})).unwrap();
    let headings = |s: &Session| s.rows().iter().filter_map(|r| if let Row::Header(h) = r { Some(h.to_string()) } else { None }).collect::<Vec<_>>();
    let found = |s: &mut Session, q: &str| s.run("search.run", &json!({"query": q, "scope": "current"})).unwrap()["results"].as_u64().unwrap();
    assert_eq!(headings(&s), ["Yesterday", "Last week"], "weeks from Monday");
    assert_eq!((found(&mut s, "received:thisweek"), found(&mut s, "received:lastweek")), (1, 2));
    s.run("search.clear", &json!({})).unwrap();

    // The system's weeks start on Sunday: Sunday is this week.
    s.system_first_day = 6;
    s.open_view(View::Folder { account: "sample".into(), folder: "Projects".into() });
    assert_eq!(headings(&s), ["Yesterday", "Sunday", "Last week"]);
    assert_eq!((found(&mut s, "received:thisweek"), found(&mut s, "received:lastweek")), (2, 1));
    s.run("search.clear", &json!({})).unwrap();

    // Saturday chosen: Saturday is too, at once.
    s.run("calendar.firstDay", &json!({"day": 5})).unwrap();
    s.open_view(View::Folder { account: "sample".into(), folder: "Projects".into() });
    assert_eq!(headings(&s), ["Yesterday", "Sunday", "Saturday"]);
    assert_eq!(found(&mut s, "received:thisweek"), 3);
}
