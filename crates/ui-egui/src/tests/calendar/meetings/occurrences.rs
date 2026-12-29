//! UI tests: a new time proposed from a meeting as it's read, and for one occurrence of a series
//! (gap 13): Change response has Propose new time (issue #519), whose proposal names the
//! occurrence opened on its own, or the one a series was opened at; the organizer reads which
//! occurrence a guest's proposal is for, and Accept proposal moves that one alone.

use super::*;

/// The sample's invitation, accepted: its uid and start. The calendar is shown then, so that no
/// invitation is read behind the meeting's window (its card has a Propose new time of its own).
fn accepted_meeting(a: &mut MailApp) -> (String, i64) {
    let k = a.session.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    a.run("invite.respond", json!({"answer": "accepted"}));
    a.session.prefs.animations = false;
    a.run("view.module", json!({"name": "calendar"}));
    a.session
        .pim
        .get("sample")
        .and_then(|p| {
            p.events
                .iter()
                .find(|e| e.event.summary == "Sound mix playback" && e.event.recurrence_id.is_none())
                .map(|e| (e.event.uid.clone(), e.event.start))
        })
        .expect("in the calendar")
}

/// The sample's invitation, accepted, made a daily series: its uid and first start.
fn daily_meeting(a: &mut MailApp) -> (String, i64) {
    let (uid, start) = accepted_meeting(a);
    for e in a.session.pim.get_mut("sample").unwrap().events.iter_mut().filter(|e| e.event.uid == uid) {
        e.event.rrule = Some("FREQ=DAILY;COUNT=5".into());
    }
    (uid, start)
}

/// Propose new time, where a meeting read has it: under Change response (issue #519).
fn propose_from_the_answer(ctx: &egui::Context, a: &mut MailApp) {
    click_named(ctx, a, "Change response");
    for _ in 0..2 {
        frame(ctx, a, vec![]);
    }
    click_named(ctx, a, "Propose new time");
}

#[test]
fn a_new_time_is_proposed_for_one_occurrence_from_its_form() {
    let (mut a, _) = app("propose-occurrence-form");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (uid, start) = daily_meeting(&mut a);
    let at = start + 2 * 86_400;
    let f = crate::pim_dialogs::EventForm::open_occurrence(&a.session, None, &uid, at).expect("the occurrence's form");
    a.ui.dialog = Some(Dialog::Event(Box::new(f)));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    propose_from_the_answer(&ctx, &mut a);
    let Some(Dialog::Propose(f)) = a.ui.dialog.as_mut() else { panic!("the form: {:?}", a.ui.dialog) };
    assert_eq!(f.occurrence, Some(at), "for that occurrence");
    let day = crate::pim_dialogs::pattern_day(&f.date).unwrap();
    f.date = mailcraft_engine::model::dates::day_string(day + 1);
    f.end_date = f.date.clone();
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Send proposal");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "sent: {:?}", a.ui.dialog);
    let sent = a.session.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    let m = sent.messages.iter().find(|m| m.subject.starts_with("New time proposed: ")).expect("proposed");
    let cal = a.session.message_calendar(&m.key).expect("a meeting");
    assert_eq!(cal.method.as_deref(), Some("COUNTER"));
    assert_eq!(cal.events.iter().map(|e| (e.recurrence_id, e.start)).collect::<Vec<_>>(), [(Some(at), at + 86_400)]);
    // The series opened as a whole proposes for the occurrence it was opened at, that one alone
    // (issue #519): a series' own time is the organizer's.
    a.ui.dialog = Dialog::open_event(&a.session, &uid, start);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    propose_from_the_answer(&ctx, &mut a);
    let Some(Dialog::Propose(f)) = a.ui.dialog.as_ref() else { panic!("the form: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_str(), f.occurrence), (uid.as_str(), Some(start)), "for the occurrence it was opened at");
}

/// Someone else's meeting that doesn't repeat, opened in the calendar, offers Propose new time
/// too: its proposal is for the whole meeting.
#[test]
fn a_new_time_is_proposed_from_a_single_meetings_form() {
    let (mut a, _) = app("propose-single-form");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (uid, start) = accepted_meeting(&mut a);
    a.ui.dialog = Dialog::open_event(&a.session, &uid, start);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    propose_from_the_answer(&ctx, &mut a);
    let Some(Dialog::Propose(f)) = a.ui.dialog.as_ref() else { panic!("the form: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_str(), f.occurrence), (uid.as_str(), None), "for the whole meeting");
}

#[test]
fn a_proposal_for_one_occurrence_says_which_and_is_taken_for_it() {
    let (mut a, _) = app("propose-occurrence-card");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let p = json!({"summary": "Mix", "start": NOW + 86_400, "end": NOW + 90_000, "repeat": "weekly", "attendees": "Zoe Park <zoe@studio.example>"});
    let uid = a.session.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let series = a.session.find_event(&uid).unwrap().1.event.clone();
    let at = series.start + 7 * 86_400;
    let mut proposal = series.clone();
    proposal.recurrence_id = Some(at);
    proposal.rrule = None;
    proposal.start = at + 86_400;
    proposal.end = at + 86_400 + 3600;
    proposal.attendees.retain(|x| x.email == "zoe@studio.example");
    let ics = mailcraft_engine::model::ical::write(&[proposal.clone()], Some("COUNTER"), NOW);
    let raw = format!(
        "From: Zoe Park <zoe@studio.example>\r\nTo: riley@studio.example\r\nSubject: New time proposed: Mix\r\nMessage-ID: <counter-occ@x>\r\n\
         Date: Mon, 16 Nov 2026 09:00:00 +0000\r\nMIME-Version: 1.0\r\nContent-Type: text/calendar; method=COUNTER; charset=utf-8\r\n\r\n{ics}"
    );
    let key = arrive(&mut a, 9239, raw.as_bytes());
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("list.open", json!({"key": key.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(texts.iter().any(|t| t.starts_with("Zoe Park proposes a new time for the occurrence on ")), "{texts:?}");
    click_named(&ctx, &mut a, "Accept proposal");
    frame(&ctx, &mut a, vec![]);
    let own = a.session.occurrence_event(&uid, at).expect("the occurrence");
    assert_eq!(own.start, proposal.start, "that occurrence moved");
    let master = a.session.find_event(&uid).unwrap().1.event.clone();
    assert_eq!((master.start, master.rrule), (series.start, series.rrule), "the series as it was");
}
