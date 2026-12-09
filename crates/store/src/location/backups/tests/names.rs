//! A dated backup's name: what it's made from, read back, and what isn't one.

use mailcraft_model::dates::Civil;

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
