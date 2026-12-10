use proptest::prelude::*;

use super::*;

/// Gap 29: a draft's copy keeps its follow-up in its own field, read back as it was written; a
/// message built to be sent never carries it, nor does a draft with none.
#[test]
fn a_drafts_follow_up_is_in_its_copy_alone() {
    let from = EmailAddress::new("Riley", "riley@studio.example");
    let f = FollowUpField { due: Some(20_436), reminder: Some(1_765_702_800) };
    let draft = Draft { subject: "Budget".into(), body: "x".into(), keep_bcc: true, follow_up: Some(f), ..Default::default() };
    let raw = build(&draft, &from, 1_700_000_000, "m@x").unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("\r\nX-MailCraft-Follow-Up: flag; due=2025-12-14; reminder=1765702800\r\n"));
    assert_eq!(draft_follow_up(&raw), Some(f));
    let sent = build(&Draft { keep_bcc: false, ..draft.clone() }, &from, 1_700_000_000, "m@x").unwrap();
    assert!(!String::from_utf8_lossy(&sent).contains("Follow-Up"), "never in what's sent");
    assert_eq!(draft_follow_up(&sent), None);
    let none = build(&Draft { follow_up: None, ..draft }, &from, 1_700_000_000, "m@x").unwrap();
    assert_eq!(draft_follow_up(&none), None);
    let bare = FollowUpField::default();
    assert_eq!(follow_up_field(bare), "flag");
    assert_eq!(read_follow_up("flag"), Some(bare), "a flag with no day");
}

/// A field from anywhere: only `flag`, then a real day within the follow-ups' days and a
/// reminder on one, each once, is read; other pieces are left aside.
#[test]
fn a_follow_up_field_says_only_what_it_can() {
    let day = mailcraft_model::dates::days_from_civil(2026, 2, 28);
    assert_eq!(read_follow_up(" FLAG ;due=2026-02-28; colour=red"), Some(FollowUpField { due: Some(day), reminder: None }));
    for bad in [
        "",
        "due=2026-02-28",
        "flagged; due=2026-02-28",
        "flag; due=2026-02-29",
        "flag; due=2026-13-01",
        "flag; due=26-02-28",
        "flag; due=+026-02-28",
        "flag; due=9999-01-01",
        "flag; due=2026-02-28; due=2026-03-01",
        "flag; reminder=soon",
        "flag; reminder=-9223372036854775808",
        "flag; reminder",
    ] {
        assert_eq!(read_follow_up(bad), None, "{bad}");
    }
    assert_eq!(read_follow_up(&format!("flag; {}", " ".repeat(300))), None, "too long");
}

proptest! {
    /// Any follow-up a draft can have reads back as it was written.
    #[test]
    fn a_follow_up_field_round_trips(
        due in proptest::option::of(mailcraft_model::organize::FOLLOW_UP_DAYS),
        reminder in proptest::option::of(mailcraft_model::organize::FOLLOW_UP_DAYS.start() * 86_400..=mailcraft_model::organize::FOLLOW_UP_DAYS.end() * 86_400),
    ) {
        let f = FollowUpField { due, reminder };
        prop_assert_eq!(read_follow_up(&follow_up_field(f)), Some(f));
    }

    /// Any text: reading it never panics.
    #[test]
    fn any_follow_up_field(v in "\\PC{0,80}") {
        let _ = read_follow_up(&v);
    }
}
