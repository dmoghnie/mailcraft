//! Where a week starts (Outlook's First day of week): the day the calendar's weeks and months
//! begin on, and the one a region's people expect. Week numbers aren't counted from it: those
//! MailCraft would show are ISO 8601's, which start on Monday whatever is set.

use super::weekday_index;

/// Weekdays as the calendar counts them (0 Monday … 6 Sunday).
pub const MONDAY: u32 = 0;
pub const SATURDAY: u32 = 5;
pub const SUNDAY: u32 = 6;

/// The regions (ISO 3166 codes) whose weeks start on Sunday, as the Unicode CLDR's week data
/// lists them; the rest start on Monday but those in [`SATURDAY_REGIONS`].
const SUNDAY_REGIONS: &[&str] = &[
    "AG", "AS", "BD", "BR", "BS", "BT", "BW", "BZ", "CA", "CO", "DM", "DO", "ET", "GT", "GU", "HK", "HN", "ID", "IL", "IN", "JM", "JP", "KE", "KH",
    "KR", "LA", "MH", "MM", "MO", "MT", "MX", "MZ", "NI", "NP", "PA", "PE", "PH", "PK", "PR", "PT", "PY", "SA", "SG", "SV", "TH", "TT", "TW", "UM",
    "US", "VE", "VI", "WS", "YE", "ZA", "ZW",
];

/// The regions whose weeks start on Saturday, as the CLDR's week data lists them.
const SATURDAY_REGIONS: &[&str] = &["AE", "AF", "BH", "DJ", "DZ", "EG", "IQ", "IR", "JO", "KW", "LY", "OM", "QA", "SD", "SY"];

/// The first day of the week holding `day` (days since 1970-01-01), weeks starting on `first`
/// (0 Monday … 6 Sunday; another number: Monday).
pub fn week_start(day: i64, first: u32) -> i64 {
    let first = if first < 7 { first } else { MONDAY };
    let back = (i64::from(weekday_index(day)) - i64::from(first)).rem_euclid(7);
    day.saturating_sub(back)
}

/// The weekday a region's weeks start on (`US`: Sunday), Monday for one not known.
pub fn first_weekday_of_region(region: &str) -> u32 {
    let r = region.trim().to_ascii_uppercase();
    if SUNDAY_REGIONS.contains(&r.as_str()) {
        SUNDAY
    } else if SATURDAY_REGIONS.contains(&r.as_str()) {
        SATURDAY
    } else {
        MONDAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::days_from_civil;

    #[test]
    fn a_week_starts_on_the_day_set() {
        // Wednesday 2 December 2026.
        let wednesday = days_from_civil(2026, 12, 2);
        assert_eq!(week_start(wednesday, MONDAY), days_from_civil(2026, 11, 30));
        assert_eq!(week_start(wednesday, SUNDAY), days_from_civil(2026, 11, 29));
        assert_eq!(week_start(wednesday, SATURDAY), days_from_civil(2026, 11, 28));
        // The first day itself starts its week.
        let sunday = days_from_civil(2026, 11, 29);
        assert_eq!(week_start(sunday, SUNDAY), sunday);
        assert_eq!(week_start(sunday, MONDAY), days_from_civil(2026, 11, 23));
        // Any day, however far off, and any number, has one: a weekday no week has is Monday.
        assert_eq!(week_start(wednesday, 13), week_start(wednesday, MONDAY));
        assert!(week_start(i64::MIN, SUNDAY) <= i64::MIN + 6);
        assert!(week_start(i64::MAX, SUNDAY) >= i64::MAX - 6);
    }

    #[test]
    fn a_region_says_where_its_weeks_start() {
        assert_eq!(first_weekday_of_region("US"), SUNDAY);
        assert_eq!(first_weekday_of_region(" br "), SUNDAY);
        assert_eq!(first_weekday_of_region("DE"), MONDAY);
        assert_eq!(first_weekday_of_region("GB"), MONDAY);
        assert_eq!(first_weekday_of_region("EG"), SATURDAY);
        assert_eq!(first_weekday_of_region(""), MONDAY);
        assert_eq!(first_weekday_of_region("not a region"), MONDAY);
    }
}
