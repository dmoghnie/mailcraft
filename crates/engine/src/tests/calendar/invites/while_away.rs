//! Engine tests: away while automatic replies are sent (gap 30), as Outlook on the web offers
//! it beside them and no server keeps: the calendar blocked over the period, and new invitations
//! to meetings in it declined as they arrive, each only when chosen.

use mailcraft_model::ical::{ShowAs, show_as};
use mailcraft_model::job::Vacation;

use super::*;
use super::{ZOE, deliver, invitation, parts};
use crate::VacationState;
use crate::session::AwayChoice;

/// The sample Inbox's replies from the start of the day after NOW for three whole days.
fn away(enabled: bool) -> Vacation {
    let day = NOW.div_euclid(86_400) + 1;
    let stamp = mailcraft_model::dates::utc_stamp;
    Vacation { enabled, text: "Away".into(), starts: Some(stamp(day * 86_400)), ends: Some(stamp((day + 3) * 86_400)), ..Default::default() }
}

fn answer(s: &Session, uid: &str) -> Vec<String> {
    parts(s, uid).iter().flat_map(|e| e.event.attendees.iter()).filter(|a| a.email == "riley@studio.example").map(|a| a.partstat.clone()).collect()
}

/// Blocking the calendar puts one all-day event shown as away over the period; the period moved,
/// it moves; the replies turned off, it goes. Nothing's made unless it's chosen.
#[test]
fn blocking_the_calendar_puts_an_away_event_over_the_period() {
    let mut s = sample_session("away-block");
    let events = |s: &Session| s.pim.get("sample").map_or(0, |p| p.events.len());
    let before = events(&s);
    s.plan_away("sample", &away(true), AwayChoice::default()).unwrap();
    assert_eq!(events(&s), before, "off unless chosen");
    s.plan_away("sample", &away(true), AwayChoice { block: Some(true), decline: None }).unwrap();
    let uid = s.pim.get("sample").and_then(|p| p.away.as_ref()).and_then(|a| a.event.clone()).expect("made");
    let e = s.find_event(&uid).map(|(_, e)| e.event.clone()).expect("in the calendar");
    let day = NOW.div_euclid(86_400) + 1;
    assert_eq!((e.start, e.end, e.all_day, e.summary.as_str()), (day * 86_400, (day + 3) * 86_400, true, "Away"));
    assert_eq!(show_as(&e), ShowAs::OutOfOffice);
    // A day longer: the same event, moved; the choice kept when not said again.
    let longer = Vacation { ends: Some(mailcraft_model::dates::utc_stamp((day + 4) * 86_400)), ..away(true) };
    s.plan_away("sample", &longer, AwayChoice::default()).unwrap();
    assert_eq!(s.find_event(&uid).map(|(_, e)| e.event.end), Some((day + 4) * 86_400));
    assert_eq!(events(&s), before + 1, "one event");
    // From 14:00: from that moment, not all day.
    let afternoon = Vacation { starts: Some(mailcraft_model::dates::utc_stamp(day * 86_400 + 14 * 3600)), ..longer.clone() };
    s.plan_away("sample", &afternoon, AwayChoice::default()).unwrap();
    let e = s.find_event(&uid).map(|(_, e)| e.event.clone()).unwrap();
    assert_eq!((e.start, e.all_day), (day * 86_400 + 14 * 3600, false));
    s.plan_away("sample", &away(false), AwayChoice::default()).unwrap();
    assert!(s.find_event(&uid).is_none(), "turned off: taken out");
    assert!(s.pim.get("sample").is_some_and(|p| p.away.is_none()));
}

/// Declining new invitations: one arriving for a meeting in the period is declined (its
/// organizer told), as Decline in the calendar does; one outside it, and one waiting before that was
/// chosen, are left to the person. Off unless chosen.
#[test]
fn new_invitations_in_the_period_are_declined_as_they_arrive() {
    let mut s = sample_session("away-decline");
    s.run("options.answeredInvites", &json!({"after": "keep"})).unwrap();
    let in_period = |uid: &str, summary: &str| CalEvent { start: NOW + 2 * 86_400, end: NOW + 2 * 86_400 + 3600, ..invitation(uid, summary, 0) };
    deliver(&mut s, 1, ZOE, "REQUEST", &[in_period("waiting@studio.example", "Waiting")], NOW);
    s.plan_away("sample", &away(true), AwayChoice::default()).unwrap();
    deliver(&mut s, 2, ZOE, "REQUEST", &[in_period("off@studio.example", "Not chosen")], NOW);
    assert_eq!(answer(&s, "off@studio.example"), ["NEEDS-ACTION"], "off unless chosen");
    s.plan_away("sample", &away(true), AwayChoice { block: None, decline: Some(true) }).unwrap();
    // The sample's calendar is a server's: read once since, what it has is known.
    s.decline_while_away("sample", true);
    let sent = |s: &mut Session| {
        let path = s.account("sample").and_then(|a| a.folder(FolderRole::Sent)).map(|f| f.path.clone()).unwrap_or_default();
        s.folder_state("sample", &path).messages.len()
    };
    let before = sent(&mut s);
    deliver(&mut s, 3, ZOE, "REQUEST", &[in_period("new@studio.example", "New in the period")], NOW);
    assert_eq!(answer(&s, "new@studio.example"), ["DECLINED"], "declined as it came");
    assert_eq!(sent(&mut s), before + 1, "the organizer told");
    let later = CalEvent { start: NOW + 10 * 86_400, end: NOW + 10 * 86_400 + 3600, ..invitation("later@studio.example", "After", 0) };
    deliver(&mut s, 4, ZOE, "REQUEST", &[later], NOW);
    assert_eq!(answer(&s, "later@studio.example"), ["NEEDS-ACTION"], "outside the period");
    assert_eq!(answer(&s, "waiting@studio.example"), ["NEEDS-ACTION"], "waiting before: the person's");
    assert_eq!(answer(&s, "off@studio.example"), ["NEEDS-ACTION"], "waiting before declining was chosen");
    assert_eq!(sent(&mut s), before + 1, "nothing more sent");
}

/// Through the command: chosen on an account with a server, with the replies' days; asked for
/// without a period, refused.
#[test]
fn the_command_blocks_the_calendar_over_the_replies_days() {
    let mut s = Session::open(Some(temp("away-command")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let undated = json!({"account": id, "text": "Away", "blockCalendar": true});
    assert!(s.run("account.setVacation", &undated).is_err(), "no period, nothing to block");
    let day = mailcraft_model::dates::day_string(NOW.div_euclid(86_400) + 1);
    s.run(
        "account.setVacation",
        &json!({"account": id, "text": "Away", "subject": "Out of office", "from": day, "until": day, "blockCalendar": true}),
    )
    .unwrap();
    assert!(s.pim.get(&id).is_none_or(|p| p.away.is_none()), "nothing until the server has the replies");
    server_has_them(&mut s, &id);
    let uid = s.pim.get(&id).and_then(|p| p.away.as_ref()).and_then(|a| a.event.clone()).expect("made");
    let e = s.find_event(&uid).map(|(_, e)| e.event.clone()).unwrap();
    assert_eq!((e.summary.as_str(), e.all_day, e.end - e.start), ("Out of office", true, 86_400));
}

/// The server's answer to the change just asked: the replies as they were sent.
fn server_has_them(s: &mut Session, id: &str) {
    let asked = s.take_jobs().into_iter().find_map(|j| match j {
        Job::SetVacation { vacation, .. } => Some(vacation),
        _ => None,
    });
    let vacation = asked.expect("the change asked of the server");
    s.apply(Event::Vacation { account: id.to_string(), vacation: Some(vacation), error: None });
}

/// The calendar's choices follow what the server has: a change the server refuses blocks and
/// declines nothing; nor one that couldn't be asked (offline); and replies found turned off
/// (elsewhere, on a phone) take the away event out and stop declining.
#[test]
fn the_choices_follow_the_servers_replies() {
    let mut s = Session::open(Some(temp("away-follows")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let day = mailcraft_model::dates::day_string(NOW.div_euclid(86_400) + 1);
    let set = json!({"account": id, "text": "Away", "from": day, "until": day, "blockCalendar": true, "declineMeetings": true});
    let away_plan = |s: &Session| s.pim.get(&id).and_then(|p| p.away.clone());
    // Refused: the server still has its replies off.
    s.run("account.setVacation", &set).unwrap();
    s.take_jobs();
    s.apply(Event::Vacation { account: id.clone(), vacation: Some(Vacation::default()), error: Some("not allowed".into()) });
    assert_eq!(away_plan(&s), None, "refused: nothing blocked or declined");
    // Not asked at all (offline).
    s.run("account.setVacation", &set).unwrap();
    s.take_jobs();
    s.apply(Event::Vacation { account: id.clone(), vacation: None, error: Some("offline".into()) });
    assert_eq!(away_plan(&s), None, "offline: nothing blocked or declined");
    // Set: the plan made.
    s.run("account.setVacation", &set).unwrap();
    server_has_them(&mut s, &id);
    let plan = away_plan(&s).expect("set: planned");
    assert!(plan.block && plan.decline);
    let uid = plan.event.clone().expect("the away event");
    // Read again, as set: nothing changes.
    let on = match &s.account(&id).map(|a| a.vacation.clone()) {
        Some(VacationState::Loaded(v)) => (**v).clone(),
        other => panic!("{other:?}"),
    };
    s.apply(Event::Vacation { account: id.clone(), vacation: Some(on.clone()), error: None });
    assert_eq!(away_plan(&s), Some(plan));
    // Turned off elsewhere: read so, the plan goes with its event.
    s.apply(Event::Vacation { account: id.clone(), vacation: Some(Vacation { enabled: false, ..on }), error: None });
    assert_eq!(away_plan(&s), None, "off on the server: nothing more declined");
    assert!(s.find_event(&uid).is_none(), "the away event taken out");
}

/// On Exchange the server puts an invitation in the calendar itself: one read from it in the
/// period is declined on the server's copy (Exchange answers the organizer), not mailed beside it.
#[test]
fn an_invitation_exchange_put_in_the_calendar_is_declined_there() {
    use mailcraft_model::pim::EWS_CALENDAR;
    let mut s = Session::open(Some(temp("away-exchange")), mailcraft_model::dates::Clock::new(NOW, 0));
    let add = json!({"email": "riley@studio.example", "password": "pw", "ews": "https://mail.studio.example/EWS/Exchange.asmx"});
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    let read = |events: Vec<CalEvent>| DavSync {
        calendars: Some(vec![CalendarInfo { id: EWS_CALENDAR.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![EWS_CALENDAR.into()],
        events: events
            .into_iter()
            .enumerate()
            .map(|(n, e)| StoredEvent { calendar: EWS_CALENDAR.into(), href: format!("E{n}"), etag: "ck".into(), event: e, dirty: false })
            .collect(),
        checked: NOW,
        ..Default::default()
    };
    s.apply_dav(&id, &read(Vec::new()));
    s.plan_away(&id, &away(true), AwayChoice { block: None, decline: Some(true) }).unwrap();
    // The calendar read once since, to know what was waiting before.
    s.apply_dav(&id, &read(Vec::new()));
    s.take_jobs();
    let meeting = CalEvent { start: NOW + 2 * 86_400, end: NOW + 2 * 86_400 + 3600, ..invitation("crit@studio.example", "Crit", 0) };
    s.apply_dav(&id, &read(vec![meeting]));
    let e = s.pim[&id].events.iter().find(|e| e.event.uid == "crit@studio.example").expect("kept for the server to decline");
    let mine: Vec<&str> = e.event.attendees.iter().filter(|a| a.email == "riley@studio.example").map(|a| a.partstat.as_str()).collect();
    assert_eq!((mine.as_slice(), e.dirty), (&["DECLINED"][..], true));
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::SyncDav { .. })) && !jobs.iter().any(|j| matches!(j, Job::Send { .. })), "{jobs:?}");
}

/// A meeting invited at two of the person's addresses has one uid in both accounts: only the
/// away account's copy is declined, never another account's (which wasn't set to decline). The
/// accounts' order is the map's own, so a few sessions of several accounts each are tried.
#[test]
fn only_the_away_accounts_copy_is_declined() {
    use mailcraft_model::pim::LOCAL;
    for round in 0..4 {
        let mut s = Session::open(Some(temp(&format!("away-two-{round}"))), mailcraft_model::dates::Clock::new(NOW, 0));
        let add = |s: &mut Session, email: &str| {
            s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string()
        };
        let work = add(&mut s, "riley@studio.example");
        let others: Vec<String> = (0..3).map(|n| add(&mut s, &format!("riley{n}@home.example"))).collect();
        s.plan_away(&work, &away(true), AwayChoice { block: None, decline: Some(true) }).unwrap();
        s.decline_while_away(&work, true);
        for id in std::iter::once(&work).chain(&others) {
            let event = invitation("both@studio.example", "Both", 0);
            s.pim_mut(id).events.push(StoredEvent { calendar: LOCAL.into(), href: String::new(), etag: String::new(), event, dirty: false });
        }
        s.decline_while_away(&work, false);
        let answer_in = |s: &Session, id: &str| -> Vec<String> {
            s.pim[id].events.iter().flat_map(|e| e.event.attendees.iter()).map(|a| a.partstat.clone()).collect()
        };
        assert_eq!(answer_in(&s, &work), ["DECLINED"], "round {round}: the away account's copy");
        for id in &others {
            assert_eq!(answer_in(&s, id), ["NEEDS-ACTION"], "round {round}: {id} wasn't set to decline");
        }
    }
}

/// What the server's calendar has, not read here yet as declining is chosen, was waiting before:
/// an invitation it had then, and one held for the account's calendars to be found, are left to
/// the person at the first read after; only one that comes later is declined. MailCraft reads the
/// calendar at once to know.
#[test]
fn invitations_the_server_had_before_are_left_to_the_person() {
    use mailcraft_model::pim::HeldInvite;
    let cal = "https://dav.studio.example/cal/riley/";
    let mut s = Session::open(Some(temp("away-settling")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let read = |events: Vec<CalEvent>| DavSync {
        calendars: Some(vec![CalendarInfo { id: cal.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![cal.into()],
        events: events
            .into_iter()
            .map(|e| StoredEvent { calendar: cal.into(), href: format!("{cal}{}.ics", e.uid), etag: "1".into(), event: e, dirty: false })
            .collect(),
        checked: NOW,
        ..Default::default()
    };
    // Held while the account's calendars are being found.
    let held = invitation("held@studio.example", "Held", 0);
    let ics = mailcraft_model::ical::write(std::slice::from_ref(&held), Some("REQUEST"), NOW);
    let key = mailcraft_model::MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 1, uid: 7 };
    s.pim_mut(&id).held.push(HeldInvite { key, since: NOW, ics, from: ZOE.1.into() });
    s.plan_away(&id, &away(true), AwayChoice { block: None, decline: Some(true) }).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "the calendar read at once");
    let mine = |s: &Session, uid: &str| -> Vec<String> {
        s.pim[&id].events.iter().filter(|e| e.event.uid == uid).flat_map(|e| e.event.attendees.iter()).map(|a| a.partstat.clone()).collect()
    };
    let before = invitation("before@studio.example", "On the server before", 0);
    s.apply_dav(&id, &read(vec![before.clone()]));
    assert_eq!(mine(&s, "before@studio.example"), ["NEEDS-ACTION"], "the server had it before");
    assert_eq!(mine(&s, "held@studio.example"), ["NEEDS-ACTION"], "held before");
    let new = invitation("new@studio.example", "New", 0);
    s.apply_dav(&id, &read(vec![before, new]));
    assert_eq!(mine(&s, "new@studio.example"), ["DECLINED"], "came after: declined");
    assert_eq!(mine(&s, "before@studio.example"), ["NEEDS-ACTION"]);
}

/// A calendar that can't be read (the server down): a while after declining was chosen, what
/// this computer has stands for what was waiting, and later invitations are declined.
#[test]
fn an_unread_calendar_settles_after_a_while() {
    use mailcraft_model::pim::LOCAL;
    let mut s = Session::open(Some(temp("away-unread")), mailcraft_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "riley@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.plan_away(&id, &away(true), AwayChoice { block: None, decline: Some(true) }).unwrap();
    let put = |s: &mut Session, uid: &str| {
        let event = invitation(uid, "Meeting", 0);
        s.pim_mut(&id).events.push(StoredEvent { calendar: LOCAL.into(), href: String::new(), etag: String::new(), event, dirty: false });
    };
    let mine = |s: &Session, uid: &str| -> Vec<String> {
        s.pim[&id].events.iter().filter(|e| e.event.uid == uid).flat_map(|e| e.event.attendees.iter()).map(|a| a.partstat.clone()).collect()
    };
    put(&mut s, "early@studio.example");
    s.decline_while_away(&id, false);
    assert_eq!(mine(&s, "early@studio.example"), ["NEEDS-ACTION"], "not settled yet: nothing declined");
    s.clock.now += 20 * 60;
    s.decline_while_away(&id, false);
    put(&mut s, "late@studio.example");
    s.decline_while_away(&id, false);
    assert_eq!(mine(&s, "early@studio.example"), ["NEEDS-ACTION"], "settled as waiting");
    assert_eq!(mine(&s, "late@studio.example"), ["DECLINED"]);
}

/// With invitations not put in the calendar (File › Options › Calendar), one to a meeting in the
/// period is declined from its message all the same, its organizer told; one outside it isn't.
#[test]
fn invitations_are_declined_while_they_are_not_put_in_the_calendar() {
    let mut s = sample_session("away-not-tentative");
    s.run("calendar.tentativeInvites", &json!({"on": false})).unwrap();
    s.run("calendar.recordAnswers", &json!({"on": false})).unwrap();
    s.run("options.answeredInvites", &json!({"after": "keep"})).unwrap();
    s.plan_away("sample", &away(true), AwayChoice { block: None, decline: Some(true) }).unwrap();
    s.decline_while_away("sample", true);
    let sent = |s: &mut Session| {
        let path = s.account("sample").and_then(|a| a.folder(FolderRole::Sent)).map(|f| f.path.clone()).unwrap_or_default();
        s.folder_state("sample", &path).messages.len()
    };
    let before = sent(&mut s);
    let in_period = CalEvent { start: NOW + 2 * 86_400, end: NOW + 2 * 86_400 + 3600, ..invitation("new@studio.example", "New", 0) };
    deliver(&mut s, 1, ZOE, "REQUEST", &[in_period], NOW);
    assert_eq!(sent(&mut s), before + 1, "the organizer told");
    let declined = s.pim.get("sample").and_then(|p| p.away.as_ref()).map(|a| a.declined.clone()).unwrap_or_default();
    assert_eq!(declined, ["new@studio.example"]);
    assert!(parts(&s, "new@studio.example").is_empty(), "not put in the calendar");
    let later = CalEvent { start: NOW + 10 * 86_400, end: NOW + 10 * 86_400 + 3600, ..invitation("later@studio.example", "After", 0) };
    deliver(&mut s, 2, ZOE, "REQUEST", &[later], NOW);
    assert_eq!(sent(&mut s), before + 1, "outside the period: nothing sent");
}
