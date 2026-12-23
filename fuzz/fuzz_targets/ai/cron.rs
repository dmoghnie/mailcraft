//! A schedule as a person types it, or as an automation keeps it (cron's five fields): whatever
//! it says, it's read without a crash; one that reads is written and read back the same, says
//! itself in words, and its next runs, in a zone whose clocks change, come one after another,
//! each after the moment asked from; one that doesn't read says why, what was found cut short.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_model::dates::DateStyle;
use mailcraft_model::dates::cron::{CRON_MOST, Cron, CronError};
use mailcraft_model::dates::zone::Zone;

/// Zones with each kind of clock change: an hour, half an hour, a day skipped whole, none.
const ZONES: [&str; 5] = ["America/New_York", "Australia/Lord_Howe", "Pacific/Apia", "Asia/Kathmandu", "UTC"];

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    // A moment read from the input too, so runs are looked for from the ends of time.
    let after = data.get(..8).and_then(|b| b.try_into().ok()).map_or(0, i64::from_le_bytes);
    let zone = ZONES.get(data.len() % ZONES.len()).and_then(|name| Zone::named(name)).unwrap_or(Zone::UTC);
    match Cron::parse(&text) {
        Ok(cron) => {
            assert!(text.len() <= CRON_MOST);
            assert_eq!(Cron::parse(&cron.written()), Ok(cron), "written and read back the same");
            for hours12 in [false, true] {
                assert!(!cron.reading(DateStyle { hours12, ..DateStyle::default() }).text().is_empty());
            }
            let runs = cron.next_runs(after, zone, 3);
            assert!(runs.len() <= 3 && runs.first().is_none_or(|first| *first > after));
            assert!(runs.windows(2).all(|pair| pair[0] < pair[1]), "each run after the one before");
            let (count, last) = cron.passed(after, after.saturating_add(86_400), zone, 8);
            assert!(count <= 8 && (count == 0) == last.is_none());
        }
        Err(e) => {
            assert!(!e.said().text().is_empty());
            if let CronError::Field { found, .. } = e {
                assert!(found.chars().count() <= 24);
            }
        }
    }
});
