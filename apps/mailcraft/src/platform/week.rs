//! The day the system starts weeks on, where it keeps one of its own apart from its region: a
//! Mac's System Settings › General › Language & Region › First day of week. Elsewhere the
//! region's first day is taken (`i18n::system_first_day` in the interface).

/// The system's first day of the week (0 Monday … 6 Sunday), when it says.
pub(crate) fn first_weekday() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        // The user's calendar: its first weekday is the one chosen, else its region's.
        let calendar = objc2_foundation::NSCalendar::currentCalendar();
        from_apple(calendar.firstWeekday())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// A weekday as Apple numbers them (1 Sunday … 7 Saturday) as MailCraft does (0 Monday …
/// 6 Sunday); `None` for a number no weekday has.
#[cfg(any(target_os = "macos", test))]
fn from_apple(day: usize) -> Option<u32> {
    let day = u32::try_from(day).ok().filter(|d| (1..=7).contains(d))?;
    Some((day + 5) % 7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apples_weekdays_are_counted_from_monday() {
        assert_eq!(from_apple(1), Some(6), "Sunday");
        assert_eq!(from_apple(2), Some(0), "Monday");
        assert_eq!(from_apple(7), Some(5), "Saturday");
        for junk in [0, 8, usize::MAX] {
            assert_eq!(from_apple(junk), None, "{junk}");
        }
    }

    /// What this computer says, when it's a Mac: a weekday.
    #[test]
    fn the_system_names_a_weekday_if_any() {
        let day = first_weekday();
        assert!(day.is_none_or(|d| d < 7), "{day:?}");
        #[cfg(target_os = "macos")]
        assert!(day.is_some());
    }
}
