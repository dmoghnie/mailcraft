//! Schedules read, said and run: every field's shapes and what's refused, the next runs in a
//! time zone across both changes of the clocks, and the words a schedule is said in.

use super::*;
use crate::dates::zone::Zone;
use crate::dates::{DateStyle, civil_from_days, days_from_civil, weekday_index};
use crate::phrase::{Part, Phrase};

/// A wall-clock time as seconds, as if UTC.
fn at(y: i64, m: u32, d: u32, h: i64, mi: i64) -> i64 {
    days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60
}

fn cron(text: &str) -> Cron {
    Cron::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn new_york() -> Zone {
    Zone::named("America/New_York").unwrap()
}

/// What `text` reads as, in English, on a 24-hour clock.
fn reads(text: &str) -> String {
    cron(text).reading(DateStyle::default()).text()
}

#[test]
fn ranges_steps_lists_and_names_are_read() {
    let minutes = |text: &str| bits(cron(text).minutes, 0, 59).collect::<Vec<_>>();
    assert_eq!(minutes("5 * * * *"), [5]);
    assert_eq!(minutes("10-13 * * * *"), [10, 11, 12, 13]);
    assert_eq!(minutes("*/15 * * * *"), [0, 15, 30, 45]);
    assert_eq!(minutes("10-30/10 * * * *"), [10, 20, 30]);
    assert_eq!(minutes("5/20 * * * *"), [5, 25, 45], "one value with steps runs to the field's end");
    assert_eq!(minutes("0,30,45-46 * * * *"), [0, 30, 45, 46]);
    assert_eq!(minutes("59,0,59 * * * *"), [0, 59], "said twice, kept once");
    let all = cron("* * * * *");
    assert!(all.any_day() && all.any_weekday());
    assert_eq!(cron("0-59 0-23 1-31 1-12 0-6"), all, "a field naming every value is *");
    // Months and days of the week by name, in either case; Sunday as 0, 7 or its name.
    assert_eq!(cron("0 9 * JAN-MAR MON-FRI"), cron("0 9 * 1-3 1-5"));
    assert_eq!(cron("0 9 * dec sun"), cron("0 9 * 12 0"));
    assert_eq!(cron("0 9 * * 7"), cron("0 9 * * 0"));
    assert_eq!(cron("0 9 * * 5-7").weekdays, 0b111_0000, "Friday to Sunday, Monday the lowest bit");
    assert_eq!(cron("0 9 * * 1").weekdays, 1, "Monday");
    // Spaces and tabs around and between the fields.
    assert_eq!(cron("  0\t9  *   * 1-5 "), cron("0 9 * * 1-5"));
    assert_eq!(cron("0 9 15W * *").near, 15);
    assert_eq!(cron("0 9 1w * *").near, 1);
}

#[test]
fn what_isnt_a_schedule_is_refused_and_says_which_field() {
    for text in ["", "   ", "* * * *", "* * * * * *", "0 9 * * 1-5 2026"] {
        assert_eq!(Cron::parse(text), Err(CronError::Parts), "{text:?}");
    }
    let field_of = |text: &str| match Cron::parse(text) {
        Err(CronError::Field { field, found }) => Some((field, found)),
        _ => None,
    };
    for (text, field, found) in [
        ("60 * * * *", Field::Minute, "60"),
        ("-1 * * * *", Field::Minute, "-1"),
        ("*/0 * * * *", Field::Minute, "*/0"),
        ("*/ * * * *", Field::Minute, "*/"),
        ("*/60 * * * *", Field::Minute, "*/60"),
        ("5-1 * * * *", Field::Minute, "5-1"),
        ("1- * * * *", Field::Minute, "1-"),
        ("1,,2 * * * *", Field::Minute, "1,,2"),
        ("1, * * * *", Field::Minute, "1,"),
        ("a * * * *", Field::Minute, "a"),
        ("1.5 * * * *", Field::Minute, "1.5"),
        ("٣ * * * *", Field::Minute, "٣"),
        ("0 24 * * *", Field::Hour, "24"),
        ("0 9-25 * * *", Field::Hour, "9-25"),
        ("0 0 0 * *", Field::Day, "0"),
        ("0 0 32 * *", Field::Day, "32"),
        ("0 0 W * *", Field::Day, "W"),
        ("0 0 0W * *", Field::Day, "0W"),
        ("0 0 1W,15 * *", Field::Day, "1W,15"),
        ("0 0 1-5W * *", Field::Day, "1-5W"),
        ("0 0 * 0 *", Field::Month, "0"),
        ("0 0 * 13 *", Field::Month, "13"),
        ("0 0 * FOO *", Field::Month, "FOO"),
        ("0 0 * MON *", Field::Month, "MON"),
        ("0 0 * * 8", Field::Weekday, "8"),
        ("0 0 * * JAN", Field::Weekday, "JAN"),
        ("0 0 * * MONDAY", Field::Weekday, "MONDAY"),
    ] {
        assert_eq!(field_of(text), Some((field, found.to_string())), "{text:?}");
    }
    // What was found is said back cut short.
    let long = format!("{} * * * *", "9".repeat(60));
    assert_eq!(field_of(&long).map(|(_, found)| found.chars().count()), Some(24));
    assert_eq!(Cron::parse(&format!("0 9 * * {}", "1,".repeat(80))), Err(CronError::TooLong));
    // Every field reads, but the date never comes.
    for text in ["0 0 31 2 *", "0 0 30 2 *", "0 0 31 4,6,9,11 *", "0 0 30W 2 *", "0 0 31W FEB *"] {
        assert_eq!(Cron::parse(text), Err(CronError::Never), "{text:?}");
    }
    // A leap day comes, and a day of the week named beside the date runs instead of it.
    assert!(Cron::parse("0 0 29 2 *").is_ok() && Cron::parse("0 0 31 2 1").is_ok() && Cron::parse("0 0 31 * *").is_ok());
    let said = Cron::parse("0 24 * * *").map_err(|e| e.to_string());
    assert_eq!(said, Err("The hour is from 0 to 23, as one number, a range (1-5), steps (*/2) or a list (1,15): 24 isn't".to_string()));
}

#[test]
fn a_schedule_is_said_in_plain_words() {
    for (text, said) in [
        ("* * * * *", "Every minute"),
        ("*/15 * * * *", "Every 15 minutes"),
        ("0,15,30,45 * * * *", "Every 15 minutes"),
        ("0 * * * *", "Every hour"),
        ("0 */2 * * *", "Every 2 hours"),
        ("0 */2 * * 1-5", "Every 2 hours on weekdays"),
        ("0 9,17 * * 1-5", "At 09:00, 17:00 on weekdays"),
        ("0 9 1W * *", "At 09:00 on the weekday nearest day 1 of the month"),
        ("30 8 * * 1,3,5", "At 08:30 on Mon, Wed, Fri"),
        ("0 8 * * 0", "At 08:00 on Sun"),
        ("*/15 9-17 * * *", "Every 15 minutes from 09:00 to 17:45"),
        ("0 9-17 * * 1-5", "Every hour from 09:00 to 17:00 on weekdays"),
        ("30 * * * *", "At minute 30 of every hour"),
        ("*/7 9-17 * * *", "At minute 0, 7, 14, 21, 28, 35, 42, 49, 56 of hour 9–17"),
        ("* 9-17 * * *", "At minute 0–59 of hour 9–17"),
        ("0 9 1,15 * *", "At 09:00 on day 1, 15 of the month"),
        ("0 9 1-7 * *", "At 09:00 on day 1–7 of the month"),
        ("0 9 13 * 5", "At 09:00 on day 13 of the month and every Fri"),
        ("0 0 1 1,7 *", "At 00:00 on day 1 of the month in Jan, Jul"),
        ("0 12 * 6-8 *", "At 12:00 in Jun, Jul, Aug"),
    ] {
        assert_eq!(reads(text), said, "{text}");
    }
    let twelve = DateStyle { hours12: true, ..DateStyle::default() };
    assert_eq!(cron("0 9,17 * * *").reading(twelve).text(), "At 9:00 AM, 5:00 PM");
    assert_eq!(Cron::daily(8 * 60, 0b001_1111), Some(cron("0 8 * * 1-5")), "a daily schedule is one of these");
    assert_eq!(Cron::daily(17 * 60 + 30, 0b111_1111), Some(cron("30 17 * * *")));
    assert_eq!((Cron::daily(24 * 60, 1), Cron::daily(0, 0), Cron::daily(u16::MAX, 0xff)), (None, None, None));
}

/// The templates a phrase says with words of its own, itself and the phrases inside it.
fn templates(p: &Phrase, out: &mut Vec<String>) {
    // A list's commas aren't words: it's said as it is in every language.
    if Phrase::is_worded(&p.template) && !p.template.starts_with("{a0}") {
        out.push(p.template.clone());
    }
    for (_, part) in &p.args {
        if let Part::Phrase(inner) = part {
            templates(inner, out);
        }
    }
}

/// The window translates a schedule by its templates, which its tests read from [`TEMPLATES`]:
/// every one a schedule or a refusal is said with is there, and every one there is said.
#[test]
fn every_template_said_is_listed_for_the_catalogs() {
    let mut used = Vec::new();
    for text in [
        "* * * * *",
        "*/15 * * * *",
        "0 * * * *",
        "0 */2 * * 1-5",
        "0 9,17 * * 1,3",
        "*/15 9-17 * * *",
        "0 9-17 * * *",
        "30 * * * *",
        "*/7 9-17 * * *",
        "0 9 13 * 5",
        "0 9 1W 1,7 *",
        "",
        "0 0 31 2 *",
        "60 * * * *",
        "0 24 * * *",
        "0 0 0 * *",
        "0 0 * 13 *",
        "0 0 * * 8",
        &"1,".repeat(80),
    ] {
        match Cron::parse(text) {
            Ok(c) => templates(&c.reading(DateStyle::default()), &mut used),
            Err(e) => templates(&e.said(), &mut used),
        }
    }
    for template in &used {
        assert!(TEMPLATES.contains(&template.as_str()), "not listed: {template}");
    }
    for template in TEMPLATES {
        assert!(used.iter().any(|u| u == template), "never said: {template}");
    }
}

#[test]
fn the_next_three_runs_are_in_the_persons_time_zone() {
    let ny = new_york();
    // Monday 21 December 2026, 08:10 in New York (winter: five hours behind UTC).
    let now = at(2026, 12, 21, 13, 10);
    assert_eq!(
        cron("0 */2 * * 1-5").next_runs(now, ny, 3),
        [at(2026, 12, 21, 15, 0), at(2026, 12, 21, 17, 0), at(2026, 12, 21, 19, 0)],
        "10:00, 12:00 and 14:00 there"
    );
    // Friday evening: the next is Monday's first.
    let friday = at(2026, 12, 26, 4, 30);
    assert_eq!(cron("0 9,17 * * 1-5").next_runs(friday, ny, 2), [at(2026, 12, 28, 14, 0), at(2026, 12, 28, 22, 0)]);
    // A run on the minute asked from isn't its own next.
    assert_eq!(cron("0 9 * * *").next_after(at(2026, 12, 21, 14, 0), ny), Some(at(2026, 12, 22, 14, 0)));
    assert_eq!(cron("0 9 * * *").next_after(at(2026, 12, 21, 14, 0) - 1, ny), Some(at(2026, 12, 21, 14, 0)));
    // The first weekday of the month: Saturday 1 August 2026 is Monday the 3rd, Sunday
    // 1 November Monday the 2nd; the weekday nearest the 15th of August, a Saturday, the 14th.
    let utc = Zone::UTC;
    assert_eq!(cron("0 9 1W * *").next_after(at(2026, 7, 15, 0, 0), utc), Some(at(2026, 8, 3, 9, 0)));
    assert_eq!(cron("0 9 1W * *").next_after(at(2026, 10, 15, 0, 0), utc), Some(at(2026, 11, 2, 9, 0)));
    assert_eq!(cron("0 9 15W * *").next_after(at(2026, 8, 1, 0, 0), utc), Some(at(2026, 8, 14, 9, 0)));
    // The 31st of May 2026 is a Sunday: the Friday before, never June's first.
    assert_eq!(cron("0 9 31W * *").next_runs(at(2026, 5, 1, 0, 0), utc, 2), [at(2026, 5, 29, 9, 0), at(2026, 7, 31, 9, 0)]);
    // A date or a day of the week, whichever comes: Friday the 6th, then Friday the 13th.
    assert_eq!(cron("0 9 13 * 5").next_runs(at(2026, 11, 5, 0, 0), utc, 3), [at(2026, 11, 6, 9, 0), at(2026, 11, 13, 9, 0), at(2026, 11, 20, 9, 0)]);
    // A leap day is years off, and eight across a century that has none.
    assert_eq!(cron("0 0 29 2 *").next_after(at(2026, 1, 1, 0, 0), utc), Some(at(2028, 2, 29, 0, 0)));
    assert_eq!(cron("0 0 29 2 *").next_after(at(2096, 3, 1, 0, 0), utc), Some(at(2104, 2, 29, 0, 0)));
    // How many came in a while, counted no further than asked.
    let hourly = cron("0 * * * *");
    assert_eq!(hourly.passed(at(2026, 12, 21, 0, 0), at(2026, 12, 21, 3, 30), utc, 100), (3, Some(at(2026, 12, 21, 3, 0))));
    assert_eq!(hourly.passed(at(2026, 12, 21, 0, 0), at(2026, 12, 21, 0, 59), utc, 100), (0, None));
    assert_eq!(hourly.passed(at(2026, 12, 21, 0, 0), at(2026, 12, 23, 0, 0), utc, 5), (5, Some(at(2026, 12, 21, 5, 0))));
    // A moment no calendar has asks for nothing, and never panics.
    for far in [i64::MIN, i64::MAX, -FAR_OFF, FAR_OFF] {
        assert_eq!(hourly.next_after(far, ny), None);
        assert!(hourly.next_runs(far, ny, 3).is_empty());
    }
}

/// The year 10000 and past it.
const FAR_OFF: i64 = 253_402_300_800;

/// The clocks go forward: on 8 March 2026 New York has no 02:00 to 02:59. A time in there runs
/// at 03:00, the next minute there is, and once, however many of its times were skipped.
#[test]
fn a_time_the_clocks_skip_runs_at_the_next_minute_once() {
    let ny = new_york();
    // Noon the day before (winter time), then 03:00 summer time (07:00 UTC), then 02:30 as usual.
    let before = at(2026, 3, 7, 17, 0);
    assert_eq!(cron("30 2 * * *").next_runs(before, ny, 3), [at(2026, 3, 8, 7, 0), at(2026, 3, 9, 6, 30), at(2026, 3, 10, 6, 30)]);
    // Four times skipped: one run, at 03:00, then the next day's four.
    let midnight = at(2026, 3, 8, 5, 0);
    assert_eq!(cron("*/15 2 * * *").next_runs(midnight, ny, 3), [at(2026, 3, 8, 7, 0), at(2026, 3, 9, 6, 0), at(2026, 3, 9, 6, 15)]);
    // 03:00 is one of its own times too: still once, then 03:30.
    assert_eq!(cron("0,30 2-3 * * *").next_runs(midnight, ny, 2), [at(2026, 3, 8, 7, 0), at(2026, 3, 8, 7, 30)]);
    // A time that's there that day is where it always is.
    assert_eq!(cron("30 1 * * *").next_after(midnight, ny), Some(at(2026, 3, 8, 6, 30)));
    assert_eq!(cron("30 3 * * *").next_after(midnight, ny), Some(at(2026, 3, 8, 7, 30)));
}

/// The clocks go back: on 1 November 2026 New York has 01:00 to 01:59 twice. A time in there
/// runs the first time only.
#[test]
fn a_time_that_happens_twice_runs_the_first_time_only() {
    let ny = new_york();
    // Midnight (summer time): 01:30 summer time (05:30 UTC), then the next day's (06:30 UTC).
    let midnight = at(2026, 11, 1, 4, 0);
    assert_eq!(cron("30 1 * * *").next_runs(midnight, ny, 2), [at(2026, 11, 1, 5, 30), at(2026, 11, 2, 6, 30)]);
    // Asked from inside the second 01:00 to 01:59: not again today.
    let second_pass = at(2026, 11, 1, 6, 10);
    assert_eq!(cron("30 1 * * *").next_after(second_pass, ny), Some(at(2026, 11, 2, 6, 30)));
    // Every quarter of that hour: four runs, not eight, then 02:00 winter time (07:00 UTC).
    assert_eq!(
        cron("*/15 1-2 * * *").next_runs(midnight, ny, 5),
        [at(2026, 11, 1, 5, 0), at(2026, 11, 1, 5, 15), at(2026, 11, 1, 5, 30), at(2026, 11, 1, 5, 45), at(2026, 11, 1, 7, 0)]
    );
    // A zone with no summer time has neither case.
    let fixed = Zone::Fixed(-5 * 3600);
    assert_eq!(cron("30 1 * * *").next_runs(midnight, fixed, 2), [at(2026, 11, 1, 6, 30), at(2026, 11, 2, 6, 30)]);
}

/// A field as it may be written: every value, one, a range, or steps over either.
fn field_text(least: u32, most: u32) -> impl proptest::strategy::Strategy<Value = String> {
    use proptest::prelude::*;
    let one = (least..=most).prop_map(|n| n.to_string());
    let range = (least..=most, least..=most).prop_map(|(a, b)| format!("{}-{}", a.min(b), a.max(b)));
    let steps = (1..=most.max(1)).prop_map(|n| format!("*/{n}"));
    let item = prop_oneof![Just("*".to_string()), one, range, steps];
    proptest::collection::vec(item, 1..4).prop_map(|items| items.join(","))
}

proptest::proptest! {
    /// A schedule written back as five fields reads as itself.
    #[test]
    fn written_and_read_back_is_the_same_schedule(
        minute in field_text(0, 59), hour in field_text(0, 23), day in field_text(1, 31), month in field_text(1, 12), weekday in field_text(0, 7),
    ) {
        let text = format!("{minute} {hour} {day} {month} {weekday}");
        if let Ok(read) = Cron::parse(&text) {
            let written = read.written();
            proptest::prop_assert_eq!(Cron::parse(&written), Ok(read), "{} written {}", text, written);
        }
    }

    /// Its next run comes after the moment asked from, at a minute, an hour, a month and a day
    /// it names.
    #[test]
    fn the_next_run_is_one_of_its_times(
        minute in field_text(0, 59), hour in field_text(0, 23), day in field_text(1, 31), month in field_text(1, 12), weekday in field_text(0, 7),
        after in 0i64..4_000_000_000,
    ) {
        let text = format!("{minute} {hour} {day} {month} {weekday}");
        if let Ok(read) = Cron::parse(&text)
            && let Some(next) = read.next_after(after, Zone::UTC)
        {
            proptest::prop_assert!(next > after, "{}", text);
            let (days, seconds) = (next.div_euclid(86_400), next.rem_euclid(86_400));
            let (_, m, d) = civil_from_days(days);
            let has = |mask: u64, n: i64| mask & (1u64 << n) != 0;
            proptest::prop_assert!(seconds % 60 == 0 && has(read.minutes, seconds % 3600 / 60) && has(u64::from(read.hours), seconds / 3600), "{}", text);
            let (on_date, on_weekday) = (has(u64::from(read.days), i64::from(d)), has(u64::from(read.weekdays), i64::from(weekday_index(days))));
            let on_day = match (read.any_day(), read.any_weekday()) {
                (true, true) => true,
                (true, false) => on_weekday,
                (false, true) => on_date,
                (false, false) => on_date || on_weekday,
            };
            proptest::prop_assert!(has(u64::from(read.months), i64::from(m)) && on_day, "{}", text);
            // And no time of it lies between: the minute before the one found isn't after `after`
            // and one of its own.
            proptest::prop_assert_eq!(read.next_after(next - 1, Zone::UTC), Some(next), "{}", text);
        }
    }

    /// Whatever is typed, reading it never panics; what reads says itself and has a next run or
    /// none, in a zone whose clocks change too.
    #[test]
    fn whatever_is_typed_never_panics(text in "\\PC{0,40}", after: i64) {
        if let Ok(read) = Cron::parse(&text) {
            let _ = (read.reading(DateStyle::default()).text(), read.written(), read.next_after(after, new_york()));
        } else if let Err(e) = Cron::parse(&text) {
            let _ = e.to_string();
        }
    }
}
