//! Calendars subscribed to by their link, in the Calendar's side pane, and the menu each
//! calendar there has (its colour, issue #337).

use super::*;

/// A frame of the Calendar with `events`: the texts it draws.
fn texts(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<Drawn> {
    drawn_with(ctx, a, windows::layout::SIZE.with(std::cell::Cell::get), events)
}

/// Where the text `what` is drawn, seen.
fn at(texts: &[Drawn], what: &str) -> egui::Pos2 {
    texts.iter().find(|d| d.text == what && d.seen()).map(|d| d.rect.center()).unwrap_or_else(|| {
        panic!("{what} drawn: {:?}", texts.iter().map(|d| d.text.as_str()).collect::<Vec<_>>());
    })
}

fn subscribed(a: &MailApp) -> usize {
    a.session.pim.values().map(|p| p.subscribed.len()).sum()
}

/// The Calendar with one calendar subscribed to, named Holidays (never read: there's no network
/// here), where its name is drawn, and the right end of the pane it's in.
fn with_holidays(name: &str) -> (MailApp, egui::Context, egui::Pos2, f32) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    a.run("view.calendar", json!({}));
    a.run("calendar.subscribe", json!({"url": "https://calendar.example/holidays.ics", "name": "Holidays"}));
    assert_eq!(subscribed(&a), 1);
    for _ in 0..2 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let pane = drawn.iter().find(|d| d.text == "Holidays").map_or(0.0, |d| d.clip.right());
    (a, ctx, at(&drawn, "Holidays"), pane)
}

/// Issue #119: a subscribed calendar couldn't be removed. Remove is on its
/// right-click menu, but its name, a text that could be selected, took the right-click, and the
/// row was only as wide as its name and tag: the menu opened from nowhere one would click. It
/// opens from the name and from the rest of the row, and Remove takes the calendar away.
#[test]
fn a_right_click_on_a_subscribed_calendar_removes_it() {
    let (mut a, ctx, name, pane) = with_holidays("calendar-unsubscribe");
    // The row's far end, past its name and tag, then its name.
    assert!(pane > name.x + 100.0, "{pane}");
    for p in [egui::pos2(pane - 12.0, name.y), name] {
        click_at(&ctx, &mut a, p, egui::PointerButton::Secondary, Modifiers::NONE);
        let menu = texts(&ctx, &mut a, vec![]);
        at(&menu, "Refresh");
        at(&menu, "Remove this calendar");
        assert_eq!(subscribed(&a), 1, "the menu is open, nothing done yet");
        if p != name {
            texts(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
            texts(&ctx, &mut a, vec![]);
        }
    }
    let remove = at(&texts(&ctx, &mut a, vec![]), "Remove this calendar");
    click(&ctx, &mut a, remove);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(subscribed(&a), 0, "removed");
    let left: Vec<String> = texts(&ctx, &mut a, vec![]).into_iter().map(|d| d.text).collect();
    assert!(!has(&left, "Holidays"), "{left:?}");
}

/// On a Mac, a Control-click is the right-click (issue #119: the reporter's was a Mac). It came as
/// a click, so no right-click menu opened on a Mac with no second button or two-finger click; now
/// it opens the calendar's, its release read with it though Control was let go first.
#[test]
fn a_control_click_on_a_mac_opens_a_calendars_menu() {
    let (mut a, ctx, name, _) = with_holidays("calendar-control-click");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    // A frame whose input is read as each window's is on a Mac.
    let mac = |a: &mut MailApp, events: Vec<Event>| {
        let mut raw = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
        crate::control_click(&ctx, &mut raw, true);
        let mut out = ctx.run_ui(raw, |ui| a.ui(ui));
        out.textures_delta.clear();
        texts_in(&out.shapes)
    };
    let control = Modifiers { ctrl: true, ..Default::default() };
    let press = |pressed, modifiers| Event::PointerButton { pos: name, button: egui::PointerButton::Primary, pressed, modifiers };
    mac(&mut a, vec![Event::ModifiersChanged(control), Event::PointerMoved(name)]);
    mac(&mut a, vec![press(true, control)]);
    mac(&mut a, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    mac(&mut a, vec![press(false, Modifiers::NONE)]);
    let menu = mac(&mut a, vec![]);
    at(&menu, "Remove this calendar");
    assert_eq!(subscribed(&a), 1, "the menu is open, nothing done yet");
}

/// Issue #337: a calendar's colour couldn't be chosen. Its right-click menu has Colour, as
/// Outlook's: Automatic (its own) and the palette's colours by name, the one it has ticked; one
/// picked is its box's colour, and Automatic gives it its own again.
#[test]
fn a_calendars_colour_is_chosen_from_its_menu() {
    let (mut a, ctx, name, _) = with_holidays("calendar-colour-menu");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    // The fill of its box, at the start of its row.
    let fill = |a: &mut MailApp| {
        let out = sized_frame(&ctx, a, size, vec![]);
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Rect(r) if (r.rect.width() - 14.0).abs() < 0.5 && (r.rect.center().y - name.y).abs() < 8.0 && r.rect.max.x < name.x => {
                Some(r.fill)
            }
            _ => None,
        })
    };
    let chosen = |a: &MailApp| a.session.pim.values().find_map(|p| p.chosen_colors.values().next().copied());
    let own = fill(&mut a);
    let teal = crate::theme::category_color(6, a.ui.tokens.dark);
    assert_ne!(own, Some(teal));
    let pick = |a: &mut MailApp, colour: &str| {
        click_at(&ctx, a, name, egui::PointerButton::Secondary, Modifiers::NONE);
        let colour_item = at(&texts(&ctx, a, vec![]), "Colour");
        click(&ctx, a, colour_item);
        let menu = texts(&ctx, a, vec![]);
        for n in ["Automatic", "Red", "Orange", "Green", "Blue", "Purple", "Yellow", "Teal", "Pink"] {
            at(&menu, n);
        }
        click(&ctx, a, at(&menu, colour));
        frame(&ctx, a, vec![]);
    };
    pick(&mut a, "Teal");
    assert_eq!(chosen(&a), Some(mailcraft_engine::model::pim::ChosenColor::Palette(6)));
    assert_eq!(fill(&mut a), Some(teal), "its box in the colour chosen");
    pick(&mut a, "Automatic");
    assert_eq!(chosen(&a), None);
    assert_eq!(fill(&mut a), own, "its own again");
}

/// Gap 27: a calendar's colour was one of eight, kept on this computer. Its menu's Colour has
/// More colours…, a window with any colour to pick, which Apply gives the calendar; and it says
/// where the colour chosen is kept: on this computer for one subscribed to, on its server for
/// the account's own CalDAV calendar.
#[test]
fn any_colour_is_chosen_and_where_its_kept_is_said() {
    use mailcraft_engine::model::pim::ChosenColor;
    let (mut a, ctx, name, _) = with_holidays("calendar-colour-any");
    let colour_menu = |a: &mut MailApp, at_name: egui::Pos2| {
        click_at(&ctx, a, at_name, egui::PointerButton::Secondary, Modifiers::NONE);
        let colour_item = at(&texts(&ctx, a, vec![]), "Colour");
        click(&ctx, a, colour_item);
        texts(&ctx, a, vec![])
    };
    let menu = colour_menu(&mut a, name);
    at(&menu, "Kept on this computer only");
    click(&ctx, &mut a, at(&menu, "More colours…"));
    let Some(Dialog::CalendarColor { name: shown, rgb, .. }) = &mut a.ui.dialog else { panic!("no colour window: {:?}", a.ui.dialog.is_some()) };
    assert_eq!(shown, "Holidays");
    *rgb = [0x12, 0x34, 0x56];
    // Where it settles, once it's come in.
    for _ in 0..10 {
        texts(&ctx, &mut a, vec![]);
    }
    let window = texts(&ctx, &mut a, vec![]);
    at(&window, "Calendar colour");
    at(&window, "Kept on this computer only");
    click(&ctx, &mut a, at(&window, "Apply"));
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "closed");
    let chosen = a.session.pim.values().find_map(|p| p.chosen_colors.values().next().copied());
    assert_eq!(chosen, Some(ChosenColor::Rgb([0x12, 0x34, 0x56])));

    // The account's own calendar on its CalDAV server: written there.
    {
        let p = a.session.pim.get_mut("sample").unwrap();
        p.caldav_home = Some("https://dav.example/cal/".into());
        p.calendars.push(mailcraft_engine::model::pim::CalendarInfo {
            id: "https://dav.example/cal/work/".into(),
            name: "Studio work".into(),
            ..Default::default()
        });
    }
    texts(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    let work = at(&texts(&ctx, &mut a, vec![]), "Studio work");
    let menu = colour_menu(&mut a, work);
    at(&menu, "Saved to the calendar's server");
}

/// Gap 27: the window that picks any colour for a calendar was egui's picker, which draws words
/// of its own no catalog translates and an emoji button (a "U8" toggle, a 📋 copy button). It's
/// MailCraft's own, every word in the language shown: a square of shades and a bar of hues to
/// click, and the colour's code to type.
#[test]
fn the_colour_window_is_in_the_language_shown() {
    let (mut a, _) = app("calendar-colour-window");
    let ctx = egui::Context::default();
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    a.ui.language = "de".into();
    crate::i18n::set_current(crate::i18n::Lang::from_code("de").unwrap());
    a.ui.dialog =
        Some(Dialog::CalendarColor { account: "sample".into(), calendar: "local".into(), name: "Calendar".into(), rgb: [0x01, 0x82, 0xC9] });
    let rgb = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::CalendarColor { rgb, .. }) => *rgb,
        _ => panic!("the window closed"),
    };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let out = sized_frame(&ctx, &mut a, size, vec![]);
    let words: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
    // The square of shades, the tallest of what's painted in steps.
    let square = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Mesh(m) if !m.vertices.is_empty() => Some(m.calc_bounds()),
            _ => None,
        })
        .max_by(|x, y| x.height().total_cmp(&y.height()));
    let field = texts_in(&out.shapes).into_iter().find(|d| d.text == "#0182C9").map(|d| d.rect);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    for egui_own in ["U8", "📋", "F"] {
        assert!(!words.iter().any(|w| w == egui_own), "{egui_own}: {words:?}");
    }
    for german in ["Kalenderfarbe", "Farbcode", "Übernehmen"] {
        assert!(words.iter().any(|w| w == german), "{german}: {words:?}");
    }

    // A click at the square's top right: the hue's full colour.
    let square = square.expect("the square of shades");
    click(&ctx, &mut a, square.right_top() + egui::vec2(-1.0, 1.0));
    let [r, g, b] = rgb(&a);
    assert!(b > 0xF0 && r < 0x10 && g < b, "{:?}", rgb(&a));
    // Its code typed.
    click(&ctx, &mut a, field.expect("its code drawn").center());
    let mut keys = vec![key(Key::End, Modifiers::NONE)];
    keys.extend((0..9).map(|_| key(Key::Backspace, Modifiers::NONE)));
    keys.push(Event::Text("#123456".into()));
    frame(&ctx, &mut a, keys);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(rgb(&a), [0x12, 0x34, 0x56]);
}
