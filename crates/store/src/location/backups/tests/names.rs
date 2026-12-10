//! A dated backup's name: what it's made from, read back, and what isn't one.

use mailcraft_model::dates::Civil;
use proptest::strategy::Strategy as _;

use super::*;

fn at(year: i64, month: u32, day: u32, hour: u32, minute: u32) -> Civil {
    Civil { year, month, day, hour, minute, weekday: 0 }
}

#[test]
fn a_backups_name_is_its_local_time_to_the_minute_and_reads_back() {
    let name = backup_name(&at(2026, 12, 9, 3, 0));
    assert_eq!(name, "MailCraft backup 2026-12-09 0300");
    let read = BackupName::parse(&name).unwrap();
    assert_eq!((read.year, read.month, read.day, read.hour, read.minute, read.number), (2026, 12, 9, 3, 0, None));
    let second = BackupName { number: Some(2), ..read };
    assert_eq!(second.to_string(), "MailCraft backup 2026-12-09 0300 (2)");
    assert_eq!(BackupName::parse(&second.to_string()), Some(second));
    assert_eq!(backup_name(&at(12_345, 1, 1, 0, 0)), "MailCraft backup 9999-01-01 0000");
}

#[test]
fn what_isnt_exactly_a_backups_name_isnt_one() {
    for name in [
        "MailCraft backup 2026-12-09",
        "MailCraft backup 2026-12-09 03:00",
        "MailCraft backup 2026-13-09 0300",
        "MailCraft backup 2026-02-30 0300",
        "MailCraft backup 2026-12-09 2400",
        "MailCraft backup 2026-12-09 0360",
        "MailCraft backup 2026-12-09 0300 (1)",
        "MailCraft backup 2026-12-09 0300 (02)",
        "MailCraft backup 2026-12-09 0300 (1000)",
        "MailCraft backup 2026-12-09 0300 (2) ",
        "MailCraft backup 2026-12-09 0300 copy",
        "MailCraft backup +026-12-09 0300",
        "mailcraft backup 2026-12-09 0300",
        "MailCraft backup 2026-12-09 ٠٣٠٠",
        "",
    ] {
        assert_eq!(BackupName::parse(name), None, "{name}");
    }
}

/// A real local day and time to the minute (years 0 to 9999), and perhaps a number.
fn any_name() -> impl proptest::strategy::Strategy<Value = BackupName> {
    use proptest::prelude::*;
    (0u32..=9999, 1u32..=12, 0u32..24, 0u32..60, proptest::option::of(2u32..=999), any::<u32>()).prop_map(
        |(year, month, hour, minute, number, day)| {
            let days = u32::try_from(mailcraft_model::dates::month_len(i64::from(year), month)).unwrap();
            BackupName { year, month, day: day % days + 1, hour, minute, number }
        },
    )
}

proptest::proptest! {
    /// Every name is ASCII with no `:` (which Windows forbids), starts as every dated backup's
    /// does, and reads back as itself; one made from a local time is that time's.
    #[test]
    fn every_backups_name_is_plain_and_reads_back(name in any_name()) {
        let text = name.to_string();
        proptest::prop_assert!(text.is_ascii() && !text.contains(':') && text.starts_with("MailCraft backup "), "{text}");
        proptest::prop_assert_eq!(BackupName::parse(&text), Some(name));
        let civil = at(i64::from(name.year), name.month, name.day, name.hour, name.minute);
        proptest::prop_assert_eq!(backup_name(&civil), BackupName { number: None, ..name }.to_string());
    }

    /// Names without a number sort as the times they were made at, so the newest is last.
    #[test]
    fn backups_names_sort_by_when_they_were_made(a in any_name(), b in any_name()) {
        let (a, b) = (BackupName { number: None, ..a }, BackupName { number: None, ..b });
        let when = |n: &BackupName| (n.year, n.month, n.day, n.hour, n.minute);
        proptest::prop_assert_eq!(a.to_string().cmp(&b.to_string()), when(&a).cmp(&when(&b)));
    }

    /// What's read as a name, from text close to one or any text at all, is exactly the name
    /// written for it: two folders are never taken for the same backup.
    #[test]
    fn whatever_is_read_as_a_name_is_written_the_same(
        text in proptest::prop_oneof![
            (any_name(), "( \\([0-9]{0,4}\\)| ?[0-9() ]{0,6})").prop_map(|(name, tail)| format!("{}{tail}", BackupName { number: None, ..name })),
            "MailCraft backup [0-9+-]{4}-[0-9]{1,3}-[0-9]{1,3} [0-9]{3,5}( \\([0-9]{1,4}\\))?",
            proptest::prelude::any::<String>(),
        ]
    ) {
        if let Some(name) = BackupName::parse(&text) {
            proptest::prop_assert_eq!(name.to_string(), text);
        }
    }
}
