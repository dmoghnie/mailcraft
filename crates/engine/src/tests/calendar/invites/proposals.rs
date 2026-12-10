//! Engine tests: a new time proposed for a meeting (issue #238, iTIP's COUNTER and
//! DECLINECOUNTER): sent by a guest, taken or turned down by the organizer, refused where the
//! organizer takes none.

use mailcraft_model::ical::{Attendee, CalEvent};

use super::mail_words::sent_text;
use super::*;
use super::{ZOE, deliver, invitation};

const SAM: (&str, &str) = ("Sam Okafor", "sam@studio.example");

#[test]
fn a_guest_proposes_a_new_time() {
    let mut s = sample_session("propose-guest");
    deliver(&mut s, 1, ZOE, "REQUEST", &[invitation("p1", "Grade review", 0)], NOW);
    let later = NOW + 3 * 86_400;
    let r = s.run("invite.propose", &json!({"start": later, "answer": "tentative"})).unwrap();
    assert_eq!(r["proposed"], later);
    // Answered as asked; the meeting itself not moved here.
    let stored = s.find_event("p1").unwrap().1.event.clone();
    assert_eq!(stored.start, NOW + 2 * 86_400, "the organizer moves it, if they take it");
    assert_eq!(stored.attendees.iter().find(|a| a.email == "riley@studio.example").map(|a| a.partstat.as_str()), Some("TENTATIVE"));
    let (method, raw) = sent_calendar(&s, "Sent", "New time proposed: Grade review");
    assert_eq!(method, "COUNTER");
    assert!(raw.contains("COUNTER"));
    let key = s
        .store
        .as_ref()
        .unwrap()
        .load_folder("sample", "Sent")
        .unwrap()
        .messages
        .iter()
        .find(|m| m.subject.starts_with("New time"))
        .map(|m| m.key.clone())
        .unwrap();
    let sent = s.message_calendar(&key).unwrap().events.into_iter().find(|e| e.uid == "p1").expect("the meeting");
    assert_eq!((sent.start, sent.end), (later, later + 3600), "as long as the meeting");
    assert!(sent.attendees.len() == 1 && sent.attendees[0].email == "riley@studio.example", "the user's place only");
    // From the calendar too, with an end of its own.
    s.run("invite.propose", &json!({"uid": "p1", "start": later + 3600, "end": later + 9000})).unwrap();
    // The same time as the meeting's: nothing to propose.
    assert!(s.run("invite.propose", &json!({"uid": "p1", "start": stored.start})).is_err());
    // An organizer who takes no proposals: none sent.
    let closed = CalEvent { extra: vec!["X-MICROSOFT-DISALLOW-COUNTER:TRUE".into()], ..invitation("p2", "Board", 0) };
    assert!(!crate::proposals_allowed(&closed));
    deliver(&mut s, 2, ZOE, "REQUEST", &[closed], NOW);
    assert!(s.run("invite.propose", &json!({"start": later})).is_err());
    // The user's own meeting: not theirs to propose for.
    let own = s.run("event.create", &json!({"summary": "Mine", "start": NOW + 86_400, "attendees": "sam@studio.example"})).unwrap();
    assert!(s.run("invite.propose", &json!({"uid": own["uid"], "start": later})).is_err());
}

/// The user's meeting a day out with Zoe and Sam invited.
fn meeting(s: &mut Session) -> CalEvent {
    let p = json!({"summary": "Mix", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": "Zoe Park <zoe@studio.example>, sam@studio.example"});
    let r = s.run("event.create", &p).unwrap();
    s.find_event(r["uid"].as_str().unwrap()).unwrap().1.event.clone()
}

/// `from`'s proposal of `start`..`end` for `own`.
fn counter(own: &CalEvent, from: (&str, &str), start: i64, end: i64) -> CalEvent {
    CalEvent {
        start,
        end,
        organizer: Some(Attendee { email: "riley@studio.example".into(), ..Default::default() }),
        attendees: vec![Attendee { email: from.1.into(), name: from.0.into(), partstat: "TENTATIVE".into(), rsvp: false, ..Default::default() }],
        ..own.clone()
    }
}

#[test]
fn the_organizer_takes_or_turns_down_a_proposal() {
    let mut s = sample_session("propose-organizer");
    let own = meeting(&mut s);
    let (start, end) = (NOW + 2 * 86_400, NOW + 2 * 86_400 + 3600);
    deliver(&mut s, 1, ZOE, "COUNTER", &[counter(&own, ZOE, start, end)], NOW);
    let inv = s.invite().expect("the proposal");
    assert_eq!((inv.method.as_str(), inv.problem, inv.replier.map(|r| r.email)), ("COUNTER", None, Some(ZOE.1.to_string())));
    assert_eq!(inv.event.start, start, "the time proposed");
    s.run("invite.acceptProposal", &json!({})).unwrap();
    let moved = s.find_event(&own.uid).unwrap().1.event.clone();
    assert_eq!((moved.start, moved.end), (start, end));
    assert!(moved.sequence > own.sequence, "a new version for the guests");
    let (method, raw) = sent_calendar(&s, "Sent", "Invitation: Mix");
    assert_eq!(method, "REQUEST");
    assert!(raw.contains("zoe@studio.example") && raw.contains("sam@studio.example"), "every guest told");

    // Sam proposes too, for the version before: out of date, nothing to take.
    deliver(&mut s, 2, SAM, "COUNTER", &[counter(&own, SAM, start + 3600, end + 3600)], NOW);
    assert_eq!(s.invite().unwrap().problem, Some(InviteProblem::OutOfDate));
    assert!(s.run("invite.acceptProposal", &json!({})).is_err());
    // For the meeting as it is: turned down, Sam told, the meeting as it was.
    deliver(&mut s, 3, SAM, "COUNTER", &[counter(&moved, SAM, start + 3600, end + 3600)], NOW);
    s.run("invite.declineProposal", &json!({})).unwrap();
    assert_eq!(s.find_event(&own.uid).unwrap().1.event.start, start);
    let (method, raw) = sent_calendar(&s, "Sent", "New time declined: Mix");
    assert_eq!(method, "DECLINECOUNTER");
    assert!(raw.contains(SAM.1));

    // Someone not on the list, or proposing for a guest they aren't: not taken.
    let bo = ("Bo", "bo@elsewhere.example");
    deliver(&mut s, 4, bo, "COUNTER", &[counter(&moved, bo, start + 7200, end + 7200)], NOW);
    assert_eq!(s.invite().unwrap().problem, Some(InviteProblem::NotFromGuest));
    deliver(&mut s, 5, ("Mallory", "mallory@evil.example"), "COUNTER", &[counter(&moved, ZOE, start + 7200, end + 7200)], NOW);
    assert_eq!(s.invite().unwrap().problem, Some(InviteProblem::NotFromGuest));
    assert!(s.run("invite.acceptProposal", &json!({})).is_err());
    assert_eq!(s.find_event(&own.uid).unwrap().1.event.start, start, "unmoved");
}

/// The organizer's no to the user's proposal: said, from them only.
#[test]
fn a_declined_proposal_is_said() {
    let mut s = sample_session("propose-declined");
    deliver(&mut s, 1, ZOE, "REQUEST", &[invitation("p3", "Grade review", 0)], NOW);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let mut no = invitation("p3", "Grade review", 0);
    no.attendees = vec![super::me("ACCEPTED")];
    deliver(&mut s, 2, ZOE, "DECLINECOUNTER", std::slice::from_ref(&no), NOW);
    let inv = s.invite().unwrap();
    assert_eq!((inv.method.as_str(), inv.problem), ("DECLINECOUNTER", None));
    deliver(&mut s, 3, ("Mallory", "mallory@evil.example"), "DECLINECOUNTER", &[no], NOW);
    assert_eq!(s.invite().unwrap().problem, Some(InviteProblem::NotFromOrganizer));
}

/// Found with GreenMail and Radicale: a proposal made from an update not answered yet is for that
/// version, not the calendar's older one (which the organizer took for out of date).
#[test]
fn a_proposal_is_for_the_newest_version() {
    let mut s = sample_session("propose-newest");
    deliver(&mut s, 1, ZOE, "REQUEST", &[invitation("p4", "Grade review", 0)], NOW);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let moved = CalEvent { start: NOW + 3 * 86_400, end: NOW + 3 * 86_400 + 3600, ..invitation("p4", "Grade review", 1) };
    deliver(&mut s, 2, ZOE, "REQUEST", &[moved], NOW + 60);
    s.run("invite.propose", &json!({"start": NOW + 4 * 86_400})).unwrap();
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    let key = st.messages.iter().find(|m| m.subject.starts_with("New time proposed")).map(|m| m.key.clone()).unwrap();
    let sent = s.message_calendar(&key).unwrap().events.into_iter().next().unwrap();
    assert_eq!((sent.sequence, sent.end - sent.start), (1, 3600), "the update's version, its length");
}

/// Issue #238: the proposal just accepted read "This invitation is out of date" (the calendar's
/// meeting a new version for having taken it). It's said to be taken, nothing to do; and, as an
/// answered invitation's (#31), its mail goes where File › Options sends those.
#[test]
fn an_accepted_proposal_is_said_to_be_taken_and_tidied() {
    let mut s = sample_session("propose-taken");
    let own = meeting(&mut s);
    s.prefs.answered_invites = crate::AnsweredInvites::Keep;
    let (start, end) = (NOW + 2 * 86_400, NOW + 2 * 86_400 + 3600);
    deliver(&mut s, 1, ZOE, "COUNTER", &[counter(&own, ZOE, start, end)], NOW);
    let key = s.reading.as_ref().map(|r| r.key.clone()).unwrap();
    assert!(!s.invite().unwrap().recorded, "not taken yet");
    let r = s.run("invite.acceptProposal", &json!({})).unwrap();
    assert_eq!(r["moved"], 0, "kept where it is: answered invitations are left by these settings");
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let inv = s.invite().unwrap();
    assert_eq!((inv.problem, inv.recorded), (None, true), "taken, not out of date");
    assert!(s.run("invite.acceptProposal", &json!({})).is_ok(), "taking it again changes nothing");
    assert_eq!(s.find_event(&own.uid).unwrap().1.event.start, start);

    // Answered invitations to Deleted Items: the proposal goes there once taken, or turned down.
    s.prefs.answered_invites = crate::AnsweredInvites::Delete;
    let moved = s.find_event(&own.uid).unwrap().1.event.clone();
    deliver(&mut s, 2, SAM, "COUNTER", &[counter(&moved, SAM, start + 3600, end + 3600)], NOW);
    let sam = s.reading.as_ref().map(|r| r.key.clone()).unwrap();
    assert_eq!(s.run("invite.declineProposal", &json!({})).unwrap()["moved"], 1);
    assert!(s.summary(&sam).is_none(), "out of the Inbox");
    deliver(&mut s, 3, ZOE, "COUNTER", &[counter(&moved, ZOE, start + 7200, end + 7200)], NOW);
    assert_eq!(s.run("invite.acceptProposal", &json!({})).unwrap()["moved"], 1);
}

/// The calendars of the messages in Sent whose subject is `subject`, oldest first.
fn sent_calendars(s: &Session, subject: &str) -> Vec<mailcraft_model::ical::ICalendar> {
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    st.messages.iter().filter(|m| m.subject == subject).filter_map(|m| s.message_calendar(&m.key)).collect()
}

/// A weekly meeting Zoe organizes, Riley invited and accepted: its first occurrence.
fn zoes_weekly(s: &mut Session, uid: &str) -> CalEvent {
    let series = CalEvent { rrule: Some("FREQ=WEEKLY;COUNT=6".into()), ..invitation(uid, "Crit", 0) };
    deliver(s, 1, ZOE, "REQUEST", std::slice::from_ref(&series), NOW);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    series
}

/// Gap 13: a guest proposes a new time for one occurrence of a series (RFC 5546 §3.2.7): the
/// COUNTER names that occurrence (`RECURRENCE-ID`), at its own length, and the answer sent with it
/// is that occurrence's alone. From an invitation that updates one occurrence, the proposal is
/// for that one.
#[test]
fn a_guest_proposes_a_new_time_for_one_occurrence() {
    let mut s = sample_session("propose-occurrence");
    let series = zoes_weekly(&mut s, "w1");
    let week2 = series.start + WEEK;
    let later = week2 + 86_400;
    let r = s.run("invite.propose", &json!({"uid": "w1", "occurrence": week2, "start": later, "answer": "tentative"})).unwrap();
    assert_eq!(r["occurrence"], week2);
    let sent = sent_calendars(&s, "New time proposed: Crit");
    let [cal] = sent.as_slice() else { panic!("one proposal: {sent:?}") };
    assert_eq!(cal.method.as_deref(), Some("COUNTER"));
    assert_eq!(cal.events.len(), 1);
    let c = &cal.events[0];
    assert_eq!((c.recurrence_id, c.start, c.end), (Some(week2), later, later + 3600), "that occurrence, as long as it");
    assert!(c.rrule.is_none(), "not the series");
    assert_eq!(c.attendees.iter().map(|a| (a.email.as_str(), a.partstat.as_str())).collect::<Vec<_>>(), [("riley@studio.example", "TENTATIVE")]);
    // Answered for that occurrence alone; the series keeps the user's answer and its time.
    let mine = |e: &CalEvent| e.attendees.iter().find(|a| a.email == "riley@studio.example").map(|a| a.partstat.clone());
    let own = parts(&s, "w1").into_iter().find(|e| e.event.recurrence_id == Some(week2)).map(|e| e.event.clone()).expect("that occurrence's answer");
    assert_eq!((mine(&own).as_deref(), own.start), (Some("TENTATIVE"), week2), "not moved: the organizer moves it, if they take it");
    let master = s.find_event("w1").unwrap().1.event.clone();
    assert_eq!((mine(&master).as_deref(), master.start), (Some("ACCEPTED"), series.start));
    // No occurrence then, or its own time again: nothing to propose.
    assert!(s.run("invite.propose", &json!({"uid": "w1", "occurrence": week2 + 3600, "start": later})).is_err());
    assert!(s.run("invite.propose", &json!({"uid": "w1", "occurrence": week2, "start": week2})).is_err());

    // Zoe moves the fourth week an hour on (an update naming it alone); proposed from that
    // invitation, the proposal is for it, at the version it is now.
    let week4 = series.start + 3 * WEEK;
    let update = CalEvent { recurrence_id: Some(week4), start: week4 + 3600, end: week4 + 7200, rrule: None, ..invitation("w1", "Crit", 1) };
    deliver(&mut s, 2, ZOE, "REQUEST", &[update], NOW + 60);
    s.run("invite.propose", &json!({"start": week4 + 86_400})).unwrap();
    let sent = sent_calendars(&s, "New time proposed: Crit");
    let c = sent.iter().flat_map(|c| &c.events).find(|e| e.recurrence_id == Some(week4)).expect("for the fourth week");
    assert_eq!((c.sequence, c.start, c.end), (1, week4 + 86_400, week4 + 86_400 + 3600));
}

/// The user's weekly meeting with Zoe and Sam: the series as stored.
fn my_weekly(s: &mut Session) -> CalEvent {
    let p = json!({"summary": "Mix", "start": NOW + 86_400, "end": NOW + 90_000, "repeat": "weekly", "attendees": "Zoe Park <zoe@studio.example>, sam@studio.example"});
    let r = s.run("event.create", &p).unwrap();
    s.find_event(r["uid"].as_str().unwrap()).unwrap().1.event.clone()
}

/// `from`'s proposal of `start`..`end` for the occurrence `at` of `series`.
fn occurrence_counter(series: &CalEvent, at: i64, from: (&str, &str), start: i64, end: i64) -> CalEvent {
    CalEvent { recurrence_id: Some(at), rrule: None, ..counter(series, from, start, end) }
}

/// Gap 13: the organizer takes a guest's proposal for one occurrence: that occurrence alone moves
/// (a changed occurrence of the series), the guests are sent it alone (a REQUEST naming it), and
/// the series' others stay. A proposal for an occurrence the series no longer has, or for one
/// changed since, is out of date and never taken for the series; one turned down is answered
/// naming its occurrence.
#[test]
fn the_organizer_takes_a_proposal_for_one_occurrence() {
    let mut s = sample_session("propose-occurrence-organizer");
    s.prefs.answered_invites = crate::AnsweredInvites::Keep;
    let series = my_weekly(&mut s);
    let uid = series.uid.clone();
    let week2 = series.start + WEEK;
    let (start, end) = (week2 + 86_400, week2 + 86_400 + 3600);
    deliver(&mut s, 1, ZOE, "COUNTER", &[occurrence_counter(&series, week2, ZOE, start, end)], NOW);
    let inv = s.invite().expect("the proposal");
    assert_eq!((inv.problem, inv.event.recurrence_id), (None, Some(week2)));
    s.run("invite.acceptProposal", &json!({})).unwrap();
    // The series as it was; that week alone at the time proposed.
    let master = s.find_event(&uid).unwrap().1.event.clone();
    assert_eq!((master.start, master.end, master.sequence, master.rrule.clone()), (series.start, series.end, series.sequence, series.rrule.clone()));
    let own = parts(&s, &uid).into_iter().find(|e| e.event.recurrence_id == Some(week2)).map(|e| e.event.clone()).expect("a changed occurrence");
    assert_eq!((own.start, own.end), (start, end));
    assert!(own.sequence > series.sequence, "a new version of that occurrence");
    let weeks: Vec<i64> = s.agenda(series.start, series.start + 3 * WEEK).into_iter().filter(|a| a.uid == uid).map(|a| a.start).collect();
    assert_eq!(weeks, [series.start, start, series.start + 2 * WEEK]);
    // Every guest is sent that occurrence alone.
    let (method, raw) = sent_calendar(&s, "Sent", "Updated: Mix");
    assert_eq!(method, "REQUEST");
    assert!(raw.contains("zoe@studio.example") && raw.contains("sam@studio.example"), "every guest told");
    let cal = mailcraft_model::ical::parse(&raw[raw.find("BEGIN:VCALENDAR").unwrap()..], 0);
    assert_eq!(cal.events.len(), 1, "{raw}");
    assert_eq!((cal.events[0].recurrence_id, cal.events[0].start), (Some(week2), start));
    // Opened again: taken, not out of date; taken again, nothing changes.
    let key = s.reading.as_ref().map(|r| r.key.clone()).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    let inv = s.invite().unwrap();
    assert_eq!((inv.problem, inv.recorded), (None, true));
    assert!(s.run("invite.acceptProposal", &json!({})).is_ok());
    assert_eq!(parts(&s, &uid).len(), 2);

    // Sam proposes for that week as it was before: out of date, nothing taken.
    deliver(&mut s, 2, SAM, "COUNTER", &[occurrence_counter(&series, week2, SAM, start + 3600, end + 3600)], NOW);
    assert_eq!(s.invite().unwrap().problem, Some(InviteProblem::OutOfDate));
    assert!(s.run("invite.acceptProposal", &json!({})).is_err());
    // For a week taken out of the series, and for a time the series has no occurrence at: out
    // of date, and the series not moved for it.
    let week3 = series.start + 2 * WEEK;
    s.run("event.delete", &json!({"uid": uid, "occurrence": week3, "notify": false})).unwrap();
    for (n, at) in [(3, week3), (4, series.start + 3 * WEEK + 3600)] {
        deliver(&mut s, n, SAM, "COUNTER", &[occurrence_counter(&series, at, SAM, at + 86_400, at + 90_000)], NOW);
        assert_eq!(s.invite().unwrap().problem, Some(InviteProblem::OutOfDate), "{at}");
        assert!(s.run("invite.acceptProposal", &json!({})).is_err());
    }
    let master = s.find_event(&uid).unwrap().1.event.clone();
    assert_eq!((master.start, master.end), (series.start, series.end), "the series unmoved");
    assert!(!parts(&s, &uid).iter().any(|e| e.event.recurrence_id == Some(week3)));

    // The fifth week, of the series as it is now (a week taken out is a new version of it),
    // turned down: Sam told, naming it; the week as it was.
    let week5 = series.start + 4 * WEEK;
    deliver(&mut s, 5, SAM, "COUNTER", &[occurrence_counter(&master, week5, SAM, week5 + 3600, week5 + 7200)], NOW);
    assert_eq!(s.invite().unwrap().problem, None);
    s.run("invite.declineProposal", &json!({})).unwrap();
    let (method, raw) = sent_calendar(&s, "Sent", "New time declined: Mix");
    assert_eq!(method, "DECLINECOUNTER");
    let cal = mailcraft_model::ical::parse(&raw[raw.find("BEGIN:VCALENDAR").unwrap()..], 0);
    assert_eq!((cal.events.len(), cal.events[0].recurrence_id, cal.events[0].start), (1, Some(week5), week5));
    assert!(!parts(&s, &uid).iter().any(|e| e.event.recurrence_id == Some(week5)), "nothing kept for it");
}

/// An all-day meeting's proposal names its days, not a moment: its start is a midnight in no
/// zone (`VALUE=DATE`), so read as a moment in New York the occurrence of Mon 30 Nov was
/// "Sun 2026-11-29 19:00", and the day proposed a day early too.
#[test]
fn an_all_day_proposal_names_its_days() {
    let mut s = sample_session("propose-all-day");
    s.clock = s.clock.in_zone(mailcraft_model::zone::Zone::named("America/New_York"));
    let monday = mailcraft_model::dates::days_from_civil(2026, 11, 23) * 86_400;
    let all_day = |uid: &str, summary: &str| CalEvent { all_day: true, start: monday, end: monday + 86_400, ..invitation(uid, summary, 0) };
    let series = CalEvent { rrule: Some("FREQ=WEEKLY;COUNT=6".into()), ..all_day("d1", "Crit") };
    deliver(&mut s, 1, ZOE, "REQUEST", std::slice::from_ref(&series), NOW);
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    s.run("invite.propose", &json!({"uid": "d1", "occurrence": monday + WEEK, "start": "2026-12-01"})).unwrap();
    let (_, text) = sent_text(&s, "New time proposed: Crit");
    assert!(text.contains("proposes a new time for Crit on Mon 2026-11-30: Tue 2026-12-01."), "{text}");
    // The whole meeting, one that doesn't repeat: the day proposed.
    deliver(&mut s, 2, ZOE, "REQUEST", &[all_day("d2", "Offsite")], NOW);
    s.run("invite.propose", &json!({"start": "2026-11-24"})).unwrap();
    let (_, text) = sent_text(&s, "New time proposed: Offsite");
    assert!(text.contains("proposes a new time for Offsite: Tue 2026-11-24."), "{text}");
}
