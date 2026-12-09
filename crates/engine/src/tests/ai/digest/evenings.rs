//! Mornings and evenings: on a work day the evening's digest comes at the end of the work hours
//! (17:00 at first), goes over the work day's hours, and is made once; the next morning's, at
//! their start, goes over the hours since.

use super::*;

/// A message about `subject` arriving in the sample Inbox at `at`, as uid `uid`.
fn arrives_at(s: &mut Session, uid: u32, subject: &str, at: i64) {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    m.key.uid = uid;
    m.subject = subject.into();
    m.message_id = format!("<digest-{uid}@x.example>");
    (m.flags.seen, m.bulk, m.date, m.received) = (false, false, at, at);
    file_in(s, m, None);
}

/// The digest made by itself, if one was asked for at the last tick: the question put to the
/// model, answered at once.
fn made(s: &mut Session) -> Option<String> {
    s.tick();
    let (id, _, _, chat) = asked(s).pop()?;
    answer(s, id, "Done.");
    Some(chat.turns[0].text.clone())
}

#[test]
fn an_evening_digest_goes_over_the_work_day_and_the_morning_after_over_the_night() {
    let mut s = ready("ai-digest-evenings");
    s.run("ai.digestWhen", &json!({"when": "morningsAndEvenings"})).unwrap();
    let today = s.clock.local_day(s.clock.now);
    let monday = today + i64::from((7 - mailcraft_model::dates::weekday_index(today)) % 7);
    let (mon, tue) = (s.clock.midnight(monday), s.clock.midnight(monday + 1));
    const H: i64 = 3600;
    arrives_at(&mut s, 830, "Before work", mon + 7 * H);
    arrives_at(&mut s, 831, "Over lunch", mon + 12 * H);
    s.take_jobs();

    // Monday morning at 08:30: the 15 hours since the evening before.
    s.clock.now = mon + 8 * H + 30 * 60;
    let morning = made(&mut s).expect("the morning's");
    assert!(morning.contains("over the last 15 hours") && morning.contains("Subject: Before work"), "{morning}");

    // Not before the work hours end.
    s.clock.now = mon + 17 * H - 60;
    assert_eq!(made(&mut s), None, "not before 17:00");
    // At their end: over the 9 hours of the work day, so the mail from before it is left out.
    s.clock.now = mon + 17 * H + 60;
    let evening = made(&mut s).expect("the evening's");
    assert!(evening.contains("over the last 9 hours"), "{evening}");
    assert!(evening.contains("Subject: Over lunch") && !evening.contains("Before work"), "{evening}");
    assert!(s.take_digest_ready(), "announced");
    assert!(s.digest().is_some_and(|d| d.scheduled && d.hours == 9), "{:?}", s.digest());
    // Once.
    s.clock.now += 30 * 60;
    assert_eq!(made(&mut s), None, "made once");

    // The night's mail, then Tuesday at 08:05: the 15 hours left, which the evening's didn't go
    // over, and not the work day's.
    arrives_at(&mut s, 832, "Late at night", mon + 22 * H);
    s.take_jobs();
    s.clock.now = tue + 8 * H + 5 * 60;
    let next = made(&mut s).expect("the next morning's");
    assert!(next.contains("over the last 15 hours"), "{next}");
    assert!(next.contains("Subject: Late at night") && !next.contains("Over lunch"), "{next}");
    assert_eq!(made(&mut s), None, "once");
}
