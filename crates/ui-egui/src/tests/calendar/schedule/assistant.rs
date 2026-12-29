//! A meeting's form: its Scheduling Assistant (issue #277), its guests' row and its rooms (issue
//! #293).

use super::*;

/// Frames at the window's own size after the form was drawn bigger (`drawn_strings`): centred
/// again, it has stopped moving before a click is aimed at it. With the craft-fonts fallbacks
/// built in, as CI builds, it moves for a frame longer than without.
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// Issue #277: a meeting's form shows its guests' times while it's written, as Outlook's
/// Scheduling Assistant: asked for as they're named, how many are free at its time, Next free
/// time moving it to when all are free (its length kept), and everyone's rows over its day.
#[test]
fn a_meetings_form_has_a_scheduling_assistant() {
    let (mut a, _) = app("assistant");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for p in a.session.pim.values_mut() {
        p.events.clear();
    }
    // The next Monday, 10:00 to 11:00.
    let today = a.session.clock.local_day(NOW);
    let monday = today + 7 - i64::from(mailcraft_engine::model::dates::weekday_index(today));
    let midnight = a.session.clock.midnight(monday);
    let at = |h: i64| midnight + h * 3600;
    let (ten, eleven) = (at(10), at(11));
    let mut d = Dialog::new_event(&a.session, Some(ten));
    if let Dialog::Event(f) = &mut d {
        f.summary = "Planning".into();
        f.guests = format!("Ana Lima <{ANA}>");
    }
    a.ui.dialog = Some(d);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.guest_times("sample", ANA), mailcraft_engine::GuestTimes::Asking, "asked for as named");
    let busy = vec![Busy { start: ten, end: eleven, show_as: ShowAs::Busy, ..Default::default() }];
    let answers = vec![FreeBusyAnswer { email: ANA.into(), busy, ..Default::default() }];
    a.session.apply(NetEvent::FreeBusy { account: "sample".into(), from: at(-24 * 7), to: at(24 * 14), answers });
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
    assert!(texts.iter().any(|t| t == "1 of 2 free"), "{texts:?}");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Next free time");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::Event(f)) = a.ui.dialog.as_ref() else { panic!("the form stays") };
    let clock = a.session.clock;
    let moment =
        |date: &str, time: &str| mailcraft_engine::parse_local(&format!("{date}T{}", crate::pim_dialogs::time_param(time)), &clock).map(|(t, _)| t);
    assert_eq!((moment(&f.date, &f.start), moment(&f.end_date, &f.end)), (Some(eleven), Some(at(12))), "after Ana's hour, an hour long");
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
    assert!(texts.iter().any(|t| t == "2 of 2 free"), "{texts:?}");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Scheduling Assistant");
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
    for want in ["All together", "You", "Ana Lima", "Hide Scheduling Assistant"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    // The user's own address among the guests (issue #523): they have their row, "You", and no
    // other, whose times no server is asked for.
    if let Some(Dialog::Event(f)) = a.ui.dialog.as_mut() {
        f.guests = format!("Ana Lima <{ANA}>, Riley <riley@studio.example>");
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
    assert!(texts.iter().any(|t| t == "2 of 2 free") && !texts.iter().any(|t| t.contains("Asking their server")), "{texts:?}");
    // Open, it finds the next time too: all free now, so the half hour after.
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Next free time");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::Event(f)) = a.ui.dialog.as_ref() else { panic!("the form stays") };
    assert_eq!(moment(&f.date, &f.start), Some(eleven + 1800));
}

/// In Hebrew a meeting's Scheduling Assistant runs from the right, as the Schedule view does: its
/// names at the right, the hours going leftward from them, and a click moves the meeting to the
/// time drawn there (it ran from the left, as in English).
#[test]
fn the_scheduling_assistant_runs_from_the_right_in_hebrew() {
    let (mut a, _) = app("assistant-rtl");
    a.ui.language = "he".into();
    a.session.prefs.animations = false;
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1000.0)));
    let ctx = egui::Context::default();
    for p in a.session.pim.values_mut() {
        p.events.clear();
    }
    let today = a.session.clock.local_day(NOW);
    let monday = today + 7 - i64::from(mailcraft_engine::model::dates::weekday_index(today));
    let midnight = a.session.clock.midnight(monday);
    let at = |h: i64| midnight + h * 3600;
    let mut d = Dialog::new_event(&a.session, Some(at(10)));
    if let Dialog::Event(f) = &mut d {
        f.summary = "Planning".into();
        f.guests = format!("Ana Lima <{ANA}>");
        f.assist = true;
    }
    a.ui.dialog = Some(d);
    for _ in 0..4 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    // Where the letters are (a right-to-left galley's rect starts at its right).
    let together = drawn.iter().rev().find(|d| d.text == tl!("All together") && d.clip.intersects(d.ink)).map(|d| d.ink).expect("all together");
    // The hours' names over the rows (the form's own times are elsewhere).
    let hour = |h: &str| {
        let over =
            |d: &&Drawn| d.text == h && d.clip.intersects(d.ink) && d.ink.center().y < together.min.y && d.ink.center().y > together.min.y - 30.0;
        drawn.iter().find(over).map(|d| d.ink).unwrap_or_else(|| panic!("{h} over the rows"))
    };
    let (ten, eleven) = (hour("10:00"), hour("11:00"));
    assert!(together.min.x > ten.max.x, "the names right of the hours: {together:?} {ten:?}");
    assert!(eleven.max.x < ten.min.x, "11:00 left of 10:00: {eleven:?} {ten:?}");
    // The hours' lines, just right of their names; a click three quarters into 13:00's hour.
    let line = |h: &str| hour(h).max.x + 3.0;
    let width = line("10:00") - line("11:00");
    click(&ctx, &mut a, egui::pos2(line("13:00") - width * 0.75, together.center().y));
    texts(&ctx, &mut a, vec![]);
    let Some(Dialog::Event(f)) = a.ui.dialog.as_ref() else { panic!("the form stays") };
    let clock = a.session.clock;
    let moment = mailcraft_engine::parse_local(&format!("{}T{}", f.date, crate::pim_dialogs::time_param(&f.start)), &clock).map(|(t, _)| t);
    assert_eq!(moment, Some(at(13) + 1800), "moved to the half hour clicked");
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 800.0)));
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// Where an event form's title box, its Rooms… and Invite… buttons (those it has) and the button
/// at its last row's end (Cancel on Windows, Save elsewhere) end: (name, right edge), the title
/// box's first.
fn form_ends(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, f32)> {
    let all = named(ctx, a, egui::vec2(1280.0, 1000.0));
    let title = all
        .iter()
        .filter(|n| n.role == egui::accesskit::Role::TextInput && n.label.is_none())
        .filter_map(|n| n.rect)
        .filter(|r| r.width() > 400.0)
        .min_by(|x, y| x.top().total_cmp(&y.top()))
        .expect("the title box");
    let mut ends = vec![("title".to_string(), title.right())];
    for w in ["Rooms…", "Invite…", if crate::dialogs::MAIN_FIRST { "Cancel" } else { "Save" }] {
        if let Some(r) = all.iter().find(|n| n.label.as_deref() == Some(w)).and_then(|n| n.rect) {
            ends.push((w.to_string(), r.right()));
        }
    }
    ends
}

/// The Invite row ends where the form does: Invite… was laid out for less room than the button
/// takes (its words and 10 points a side, where a dialog's buttons have 12), so it ran 4 points
/// past the form's edge, and everything under it with it (the notes, Save and Cancel); with
/// Rooms… over it, 8. In Hebrew too, from the other side. The row's last button is the system's:
/// Cancel on Windows, Save on a Mac and Linux.
#[test]
fn the_invite_row_ends_where_the_form_does() {
    let (mut a, _) = app("invite-edge");
    a.session.prefs.animations = false;
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1000.0)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    for lang in ["en", "he"] {
        a.ui.language = lang.into();
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap_or(crate::i18n::Lang::EN));
        let mut d = Dialog::new_event(&a.session, None);
        if let Dialog::Event(f) = &mut d {
            f.summary = "Planning".into();
            f.guests = format!("Ana Lima <{ANA}>");
        }
        a.ui.dialog = Some(d);
        settle(&ctx, &mut a);
        let all = named(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
        let title = all
            .iter()
            .filter(|n| n.role == egui::accesskit::Role::TextInput && n.label.is_none())
            .filter_map(|n| n.rect)
            .filter(|r| r.width() > 400.0)
            .min_by(|x, y| x.top().total_cmp(&y.top()))
            .expect("the title box");
        let book = all.iter().find(|n| n.label.as_deref() == Some(tl!("Invite…"))).and_then(|n| n.rect).expect("Invite…");
        let end = if crate::dialogs::MAIN_FIRST { tl!("Cancel") } else { tl!("Save") };
        let last = all.iter().find(|n| n.label.as_deref() == Some(end)).and_then(|n| n.rect).expect("the row's last button");
        // From the right in English, from the left in Hebrew: the button at the row's end.
        let (book_end, last_end, title_end) =
            if lang == "he" { (book.left(), last.left(), title.left()) } else { (book.right(), last.right(), title.right()) };
        assert!((book_end - title_end).abs() <= 0.5, "{lang}: Invite… {book:?}, the title box {title:?}");
        assert!((last_end - title_end).abs() <= 0.5, "{lang}: {end} {last:?}, the title box {title:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 800.0)));
}

/// Issue #293: Rooms… beside a meeting's place lists the rooms and equipment the account's server
/// has, as Outlook's: a room picked is a guest, and its name the place; equipment is a guest
/// alone. In the Scheduling Assistant their rows have a place's pin before their names, and the
/// meeting saved invites them as a room and as equipment. An account whose server lists none
/// has no button.
#[test]
fn a_room_is_picked_from_those_the_server_lists() {
    let (mut a, _) = app("rooms");
    a.session.prefs.animations = false;
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1000.0)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let today = a.session.clock.local_day(NOW);
    let monday = today + 7 - i64::from(mailcraft_engine::model::dates::weekday_index(today));
    let ten = a.session.clock.midnight(monday) + 10 * 3600;
    let open = |a: &mut MailApp| {
        let mut d = Dialog::new_event(&a.session, Some(ten));
        if let Dialog::Event(f) = &mut d {
            f.summary = "Planning".into();
            f.guests = format!("Ana Lima <{ANA}>");
        }
        a.ui.dialog = Some(d);
    };
    open(&mut a);
    let shown = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
    assert!(!shown.iter().any(|t| t == "Rooms…"), "a server that lists none: {shown:?}");
    a.session.pim_mut("sample").auto_schedule = true;
    a.session.pim_mut("sample").caldav_home = Some("https://dav.contoso.example/calendars/riley/".into());
    open(&mut a);
    settle(&ctx, &mut a);
    // Rooms… at its row's end, over Invite…, both where the form's title box ends.
    let ends = form_ends(&ctx, &mut a);
    assert!(ends.iter().all(|(_, x)| (x - ends[0].1).abs() <= 0.5), "{ends:?}");
    click_named(&ctx, &mut a, "Rooms…");
    frame(&ctx, &mut a, vec![]);
    let shown = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1000.0));
    assert!(shown.iter().any(|t| t == "Finding rooms…"), "{shown:?}");
    assert!(a.session.directory.rooms.get("sample").is_some_and(|k| k.at.is_none()), "asked for");
    let room = |email: &str, name: &str, cutype: &str| mailcraft_engine::model::pim::rooms::Room {
        email: email.into(),
        name: name.into(),
        cutype: cutype.into(),
    };
    let rooms = vec![room("harbour@contoso.example", "Harbour room", "ROOM"), room("projector@contoso.example", "Projector", "RESOURCE")];
    a.session.apply(NetEvent::Rooms { account: "sample".into(), rooms, error: None });
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Harbour room");
    frame(&ctx, &mut a, vec![]);
    let form = |a: &MailApp| match a.ui.dialog.as_ref() {
        Some(Dialog::Event(f)) => (f.guests.clone(), f.location.clone()),
        _ => panic!("the form stays"),
    };
    let (guests, place) = form(&a);
    let invited = |g: &str| mailcraft_engine::model::addr::parse_list(g).unwrap().into_iter().map(|x| x.email).collect::<Vec<_>>();
    assert_eq!((invited(&guests), place.as_str()), (vec![ANA.to_string(), "harbour@contoso.example".to_string()], "Harbour room"), "{guests}");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Rooms…");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Projector (equipment)");
    frame(&ctx, &mut a, vec![]);
    let (guests, place) = form(&a);
    assert!(guests.contains("Projector <projector@contoso.example>"), "{guests}");
    assert_eq!(place, "Harbour room", "equipment isn't a place");

    // The Scheduling Assistant: the room's name a pin's width further in than a person's.
    if let Some(Dialog::Event(f)) = a.ui.dialog.as_mut() {
        f.assist = true;
    }
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let name = |w: &str| drawn.iter().rev().find(|d| d.text == w && d.seen()).map(|d| d.rect).unwrap_or_else(|| panic!("{w}'s row"));
    let (person, harbour) = (name("Ana Lima"), name("Harbour room"));
    assert!(harbour.min.x - person.min.x > 15.0, "the pin before the room: {person:?} {harbour:?}");

    // Saved: a room and equipment, the server to answer for them.
    let Some(Dialog::Event(f)) = a.ui.dialog.as_ref() else { panic!("the form stays") };
    let made = a.session.run("event.create", &f.params()).unwrap();
    let uid = made["uid"].as_str().unwrap();
    let kinds: Vec<(String, String)> =
        a.session.find_event(uid).unwrap().1.event.attendees.iter().map(|x| (x.email.clone(), x.cutype.clone())).collect();
    assert_eq!(
        kinds,
        [
            (ANA.to_string(), String::new()),
            ("harbour@contoso.example".to_string(), "ROOM".to_string()),
            ("projector@contoso.example".to_string(), "RESOURCE".to_string())
        ]
    );
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 800.0)));
}

/// A meeting's form at 10:00 to 11:00 next Monday, Ana its guest, its Scheduling Assistant open,
/// drawn at 1280 by 1000: the app, its context, and that day's midnight.
fn assistant_open(name: &str) -> (MailApp, egui::Context, i64) {
    let (mut a, _) = app(name);
    a.session.prefs.animations = false;
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1000.0)));
    let ctx = egui::Context::default();
    for p in a.session.pim.values_mut() {
        p.events.clear();
    }
    let today = a.session.clock.local_day(NOW);
    let monday = today + 7 - i64::from(mailcraft_engine::model::dates::weekday_index(today));
    let midnight = a.session.clock.midnight(monday);
    let mut d = Dialog::new_event(&a.session, Some(midnight + 10 * 3600));
    if let Dialog::Event(f) = &mut d {
        f.summary = "Planning".into();
        f.guests = format!("Ana Lima <{ANA}>");
        f.assist = true;
    }
    a.ui.dialog = Some(d);
    for _ in 0..4 {
        texts(&ctx, &mut a, vec![]);
    }
    (a, ctx, midnight)
}

/// The form's start and end, as moments.
fn form_times(a: &MailApp) -> (Option<i64>, Option<i64>) {
    let Some(Dialog::Event(f)) = a.ui.dialog.as_ref() else { panic!("the form stays") };
    let clock = a.session.clock;
    let moment =
        |date: &str, time: &str| mailcraft_engine::parse_local(&format!("{date}T{}", crate::pim_dialogs::time_param(time)), &clock).map(|(t, _)| t);
    (moment(&f.date, &f.start), moment(&f.end_date, &f.end))
}

/// Where the assistant's hours' lines are (from their names over its rows), and its first row's
/// middle.
fn assistant_hours(drawn: &[Drawn]) -> (impl Fn(&str) -> f32 + '_, f32) {
    let together = drawn.iter().rev().find(|d| d.text == "All together" && d.clip.intersects(d.ink)).map(|d| d.ink).expect("all together");
    let line = move |h: &str| {
        let over =
            |d: &&Drawn| d.text == h && d.clip.intersects(d.ink) && d.ink.center().y < together.min.y && d.ink.center().y > together.min.y - 30.0;
        drawn.iter().find(over).map(|d| d.rect.min.x - 3.0).unwrap_or_else(|| panic!("{h} over the rows"))
    };
    (line, together.center().y)
}

/// The meeting's band in the Scheduling Assistant dragged moves the meeting by as far, in quarter
/// hours, its length kept; Esc on the way leaves it; a drag begun off the band moves nothing; a
/// click still moves it to the half hour clicked.
#[test]
fn the_meetings_band_is_dragged_in_the_scheduling_assistant() {
    let (mut a, ctx, midnight) = assistant_open("assistant-drag");
    let at = |h: f32| midnight + (h * 3600.0) as i64;
    let drawn = texts(&ctx, &mut a, vec![]);
    let (line, y) = assistant_hours(&drawn);
    let hour = line("11:00") - line("10:00");
    assert!(hour > 20.0, "{hour}");
    // From its middle, an hour and a quarter later.
    let from = egui::pos2(line("10:00") + hour / 2.0, y);
    drag(&ctx, &mut a, from, from + egui::vec2(hour * 1.25, 0.0));
    assert_eq!(form_times(&a), (Some(at(11.25)), Some(at(12.25))), "an hour and a quarter later, an hour long");
    // Esc on the way: where it was.
    let drawn = texts(&ctx, &mut a, vec![]);
    let (line, y) = assistant_hours(&drawn);
    let from = egui::pos2(line("11:00") + hour * 0.75, y);
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let esc = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    texts(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    texts(&ctx, &mut a, vec![press(from, true)]);
    texts(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(hour, 0.0))]);
    texts(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(2.0 * hour, 0.0)), esc]);
    texts(&ctx, &mut a, vec![press(from + egui::vec2(2.0 * hour, 0.0), false)]);
    texts(&ctx, &mut a, vec![]);
    assert_eq!(form_times(&a), (Some(at(11.25)), Some(at(12.25))), "called off, the form left open");
    // A drag begun off the band moves nothing.
    let off = egui::pos2(line("14:00") + hour / 2.0, y);
    drag(&ctx, &mut a, off, off - egui::vec2(2.0 * hour, 0.0));
    assert_eq!(form_times(&a), (Some(at(11.25)), Some(at(12.25))), "off the band");
    // A click: to the half hour clicked.
    click(&ctx, &mut a, egui::pos2(line("15:00") + hour * 0.75, y));
    texts(&ctx, &mut a, vec![]);
    assert_eq!(form_times(&a), (Some(at(15.5)), Some(at(16.5))), "clicked");
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 800.0)));
}

/// A meeting that ends after the day shown (23:00 to 00:30) dragged in the Scheduling Assistant
/// goes the way it was dragged, or stays: it jumped to end at midnight (22:30) whichever way it
/// was dragged, as it was kept within the day shown and was longer than what was left of it.
#[test]
fn a_meeting_past_midnight_is_dragged_the_way_it_goes() {
    let (mut a, ctx, midnight) = assistant_open("assistant-drag-late");
    let at = |h: f32| midnight + (h * 3600.0) as i64;
    let style = a.session.clock.style;
    if let Some(Dialog::Event(f)) = a.ui.dialog.as_mut() {
        f.start = crate::i18n::time_box(23, 0, style);
        f.end_date = mailcraft_engine::model::dates::day_string(a.session.clock.local_day(midnight) + 1);
        f.end = crate::i18n::time_box(0, 30, style);
    }
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    assert_eq!(form_times(&a), (Some(at(23.0)), Some(at(24.5))));
    let drawn = texts(&ctx, &mut a, vec![]);
    let (line, y) = assistant_hours(&drawn);
    // All of its day is shown (it ends on another), so not every hour has room for its name:
    // midnight's and noon's do, however few are named.
    let hour = (line("12:00") - line("00:00")) / 12.0;
    assert!(hour > 10.0, "{hour}");
    // Later: it can't go further past the day shown, so it stays.
    let from = egui::pos2(line("00:00") + hour * 23.5, y);
    drag(&ctx, &mut a, from, from + egui::vec2(hour * 0.75, 0.0));
    assert_eq!(form_times(&a), (Some(at(23.0)), Some(at(24.5))), "dragged later, it stays");
    // Earlier: by as far, its length kept.
    drag(&ctx, &mut a, from, from - egui::vec2(hour * 0.75, 0.0));
    assert_eq!(form_times(&a), (Some(at(22.25)), Some(at(23.75))), "three quarters of an hour earlier");
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 800.0)));
}

/// A guest made optional by their name in the Scheduling Assistant (and required again): said
/// so on their row, their busy times not counted in how many are free nor stopping Next free
/// time, and the meeting saved with them optional (`ROLE=OPT-PARTICIPANT`), as it opens again.
#[test]
fn a_guest_is_made_optional_in_the_scheduling_assistant() {
    let (mut a, ctx, midnight) = assistant_open("assistant-optional");
    ctx.enable_accesskit();
    let at = |h: f32| midnight + (h * 3600.0) as i64;
    // What a screen reader is told of her row's picker: her name, and which she is.
    let role = |a: &mut MailApp| {
        let all = named(&ctx, a, egui::vec2(1280.0, 1000.0));
        let pickers: Vec<_> = all.iter().filter(|n| n.label.as_deref() == Some("Ana Lima") && n.role == egui::accesskit::Role::ComboBox).collect();
        assert_eq!(pickers.len(), 1, "one picker named for her");
        pickers[0].value.clone()
    };
    // Ana busy from 10:00 to 11:00, the meeting's hour.
    let busy = vec![Busy { start: at(10.0), end: at(11.0), show_as: ShowAs::Busy, ..Default::default() }];
    let answers = vec![FreeBusyAnswer { email: ANA.into(), busy, ..Default::default() }];
    a.session.apply(NetEvent::FreeBusy { account: "sample".into(), from: at(-24.0 * 7.0), to: at(24.0 * 14.0), answers });
    let drawn = texts(&ctx, &mut a, vec![]);
    assert!(drawn.iter().any(|d| d.text == "1 of 2 free"), "Ana required");
    let together = drawn.iter().rev().find(|d| d.text == "All together" && d.clip.intersects(d.ink)).map(|d| d.rect).expect("all together");
    // Her row's name (not her chip among the guests, above the rows).
    let name = |drawn: &[Drawn], text: &str| {
        drawn
            .iter()
            .find(|d| d.text == text && d.seen() && d.rect.min.y > together.max.y)
            .map(|d| d.rect.center())
            .unwrap_or_else(|| panic!("{text}'s row"))
    };
    let pick = |a: &mut MailApp, row: &str, choice: &str| {
        let drawn = texts(&ctx, a, vec![]);
        click(&ctx, a, name(&drawn, row));
        let drawn = texts(&ctx, a, vec![]);
        let item = drawn.iter().rev().find(|d| d.text == choice && d.seen()).map(|d| d.rect.center()).unwrap_or_else(|| panic!("{choice} offered"));
        click(&ctx, a, item);
        texts(&ctx, a, vec![]);
    };
    assert_eq!(role(&mut a).as_deref(), Some("Required"));
    pick(&mut a, "Ana Lima", "Optional");
    assert_eq!(role(&mut a).as_deref(), Some("Optional"), "said to a screen reader too");
    let form = |a: &MailApp| match a.ui.dialog.as_ref() {
        Some(Dialog::Event(f)) => f.clone(),
        _ => panic!("the form stays"),
    };
    assert_eq!(form(&a).optional, [ANA]);
    let drawn = texts(&ctx, &mut a, vec![]);
    assert!(drawn.iter().any(|d| d.text == "Ana Lima (optional)"), "said on her row");
    assert!(drawn.iter().any(|d| d.text == "1 of 1 free"), "her time not counted");
    // Next free time: everyone it needs free now, so the half hour after (not after her hour).
    let next = drawn.iter().find(|d| d.text == "Next free time" && d.seen()).map(|d| d.rect.center()).expect("Next free time");
    click(&ctx, &mut a, next);
    texts(&ctx, &mut a, vec![]);
    assert_eq!(form_times(&a), (Some(at(10.5)), Some(at(11.5))));
    // Required again: counted, and so saved.
    pick(&mut a, "Ana Lima (optional)", "Required");
    assert!(form(&a).optional.is_empty());
    assert!(texts(&ctx, &mut a, vec![]).iter().any(|d| d.text == "1 of 2 free"), "her time counted again");
    assert_eq!(form(&a).params()["optional"], "");
    // Optional, saved: she's an optional guest; opened again, still.
    pick(&mut a, "Ana Lima", "Optional");
    let made = a.session.run("event.create", &form(&a).params()).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let saved = a.session.find_event(&uid).unwrap().1.event.clone();
    assert_eq!(saved.attendees.iter().map(|g| (g.email.as_str(), g.is_optional())).collect::<Vec<_>>(), [(ANA, true)]);
    let opened = crate::pim_dialogs::EventForm::open(&a.session, None, &uid, saved.start).expect("opens");
    assert_eq!(opened.optional, [ANA]);
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 800.0)));
}
