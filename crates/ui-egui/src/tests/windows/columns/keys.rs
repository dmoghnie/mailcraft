//! Gap 32: the single-line list's column names from the keyboard: one Tab stop, the arrows going
//! from name to name, Ctrl with them moving a column, Shift widening it, a screen reader told.

use egui::accesskit::Role;

use super::*;

/// What holds the keyboard, as a screen reader is told, and what the frame said.
fn focus_and_said(out: &egui::FullOutput) -> (Option<String>, Vec<String>) {
    let u = out.platform_output.accesskit_update.as_ref().expect("AccessKit is on");
    // Its label, or a name that isn't a button's its value.
    let focus = u.nodes.iter().find(|(id, _)| *id == u.focus).and_then(|(_, n)| n.label().or(n.value()).map(str::to_string));
    let said = u.nodes.iter().filter(|(_, n)| n.role() == Role::Status).filter_map(|(_, n)| n.label().map(str::to_string)).collect();
    (focus, said)
}

/// A key pressed, and the frame after it (where what it did shows).
fn press(ctx: &egui::Context, a: &mut MailApp, k: Key, m: Modifiers) -> (Option<String>, Vec<String>) {
    sized_frame(ctx, a, SIZE, vec![key(k, m)]);
    focus_and_said(&sized_frame(ctx, a, SIZE, vec![]))
}

/// Whether `name` is one of the header's names, as a screen reader hears it.
fn a_column(name: &str) -> bool {
    ListColumn::ALL.iter().any(|c| name == c.label() || name.strip_prefix(c.label()).is_some_and(|rest| rest.starts_with(", sorted")))
}

/// Tab reaches the header's names once (they're one stop); Right goes to the next name, Ctrl+Right
/// moves its column a place and says so, Shift+Right widens it and Shift+Left narrows it, each
/// kept; the list's own keys don't run meanwhile.
#[test]
fn the_columns_are_moved_and_widened_from_the_keyboard() {
    let (mut a, ctx) = single_line("columns-keys");
    // A message the list's keys would act on: Left folds its group, Right shows it, Enter opens it.
    let ours = a.session.list.iter().find(|m| m.subject == SUBJECT).map(|m| m.key.clone()).expect("ours listed");
    a.run("list.select", json!({"key": ours.to_id()}));
    assert_eq!(a.session.focus.as_ref(), Some(&ours));
    drawn(&ctx, &mut a, SIZE);
    let rows = a.session.rows().to_vec();
    assert!(rows.iter().any(|r| matches!(r, mailcraft_engine::Row::Group(_) | mailcraft_engine::Row::Header(_))), "in groups, to fold");
    let untouched = |a: &MailApp, what: &str| {
        assert_eq!(a.session.rows(), &rows[..], "{what}: nothing folded or shown");
        assert!(a.session.windows.is_empty(), "{what}: no message opened");
        assert_eq!(a.session.focus.as_ref(), Some(&ours), "{what}: the list's focus stays");
    };
    // Tab from the start until a name has the keyboard; the next Tab leaves the header.
    let mut reached = None;
    for _ in 0..400 {
        let (focus, _) = press(&ctx, &mut a, Key::Tab, Modifiers::NONE);
        if let Some(f) = focus.filter(|f| a_column(f)) {
            reached = Some(f);
            break;
        }
    }
    let first = reached.expect("Tab reaches the column names");
    assert_eq!(first, "Importance", "the first name laid out");
    let (after, _) = press(&ctx, &mut a, Key::Tab, Modifiers::NONE);
    assert!(!after.as_deref().is_some_and(a_column), "one stop: Tab went on to {after:?}");
    let (back, _) = press(&ctx, &mut a, Key::Tab, Modifiers::SHIFT);
    assert_eq!(back.as_deref(), Some("Importance"), "and back to it");

    // Right to the sender's name (past the clip's); Left at the first goes nowhere.
    let (stays, _) = press(&ctx, &mut a, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(stays.as_deref(), Some("Importance"));
    let (clip, _) = press(&ctx, &mut a, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(clip.as_deref(), Some("Attachments"));
    let (from, _) = press(&ctx, &mut a, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(from.as_deref(), Some("From"));
    let arranged = a.session.prefs.arrange;

    // Ctrl+Right: the sender after the subject, the keyboard still on it, the place said.
    let (still, said) = press(&ctx, &mut a, Key::ArrowRight, Modifiers::CTRL);
    let chosen = &a.session.prefs.list_columns;
    let order: Vec<ListColumn> = chosen.ordered().into_iter().filter(|c| chosen.shown(*c)).collect();
    let place = |c: ListColumn| order.iter().position(|x| *x == c);
    assert_eq!(place(ListColumn::From), place(ListColumn::Subject).map(|p| p + 1), "{order:?}");
    assert_eq!(still.as_deref(), Some("From"), "the keyboard moved with it");
    assert!(said.iter().any(|s| s == "From moved to place 4 of 8"), "{said:?}");
    let shown = drawn(&ctx, &mut a, SIZE);
    assert!(at(&shown, "From").left() > at(&shown, "Subject").left(), "drawn moved");

    // Shift+Right: a step wider, kept; Shift+Left: back.
    let own = at(&shown, "Received ↓").left() - crate::sizes::GAP_S - at(&shown, "From").left();
    let (_, said) = press(&ctx, &mut a, Key::ArrowRight, Modifiers::SHIFT);
    let kept = a.session.prefs.list_columns.widths.get(&ListColumn::From).copied().map(f32::from);
    assert!(kept.is_some_and(|w| (w - own - crate::sizes::GAP_S).abs() <= 1.0), "kept {kept:?}, from {own}");
    assert!(said.iter().any(|s| s == "From made wider"), "{said:?}");
    let (_, said) = press(&ctx, &mut a, Key::ArrowLeft, Modifiers::SHIFT);
    let kept = a.session.prefs.list_columns.widths.get(&ListColumn::From).copied().map(f32::from);
    assert!(kept.is_some_and(|w| (w - own).abs() <= 1.0), "kept {kept:?}, from {own}");
    assert!(said.iter().any(|s| s == "From made narrower"), "{said:?}");

    // On the subject, which takes what's left: Shift+Right narrows the column after it.
    press(&ctx, &mut a, Key::ArrowLeft, Modifiers::NONE);
    let (subject, _) = press(&ctx, &mut a, Key::ArrowRight, Modifiers::NONE);
    let (subject_again, _) = press(&ctx, &mut a, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!((subject.as_deref(), subject_again.as_deref()), (Some("From"), Some("Subject")));
    let before = a.session.prefs.list_columns.widths.get(&ListColumn::From).copied();
    press(&ctx, &mut a, Key::ArrowRight, Modifiers::SHIFT);
    let after = a.session.prefs.list_columns.widths.get(&ListColumn::From).copied();
    assert_eq!(after, before.map(|w| w - 8), "the sender's, after it, a step narrower");

    // Nothing of the list's ran: not arranged, nothing folded, no message opened.
    assert_eq!(a.session.prefs.arrange, arranged);
    untouched(&a, "the arrows");
    // Enter sorts by the name with the keyboard, as a click does, and opens nothing.
    let (_, _) = press(&ctx, &mut a, Key::Enter, Modifiers::NONE);
    assert_eq!(a.session.prefs.arrange, mailcraft_engine::Arrange::Subject);
    assert!(a.session.windows.is_empty(), "Enter: no message opened");
}

/// A screen reader is told how a name is used from the keyboard; not where the organisation keeps
/// the columns as they are, where the keys move and widen nothing.
#[test]
fn the_keys_are_described_and_held_by_a_lock() {
    let (mut a, ctx) = single_line("columns-keys-locked");
    let described = |out: &egui::FullOutput| {
        let u = out.platform_output.accesskit_update.as_ref().expect("AccessKit is on");
        u.nodes.iter().filter(|(_, n)| n.label() == Some("From")).any(|(_, n)| n.description().is_some_and(|d| d.contains("Ctrl+Left")))
    };
    sized_frame(&ctx, &mut a, SIZE, vec![]);
    assert!(described(&sized_frame(&ctx, &mut a, SIZE, vec![])));
    let org = mailcraft_engine::policy::Organisation::from_sources(vec![(
        "test".into(),
        json!({"settings": {"listColumns": {"value": {"hidden": ["size"]}, "locked": true}}}),
        true,
    )]);
    a.set_organisation(org, None);
    assert!(a.session.command_locked("view.listColumns").is_some());
    sized_frame(&ctx, &mut a, SIZE, vec![]);
    assert!(!described(&sized_frame(&ctx, &mut a, SIZE, vec![])));
}

/// Shift+Right on a name makes its column wider only as far as the list draws it: with the
/// subject at its least, nothing changes, so nothing is kept and nothing is said (a width the
/// list wouldn't draw was kept, and "made wider" said each press, with nothing changed).
#[test]
fn a_column_is_made_wider_only_where_its_drawn_so() {
    let (mut a, ctx) = single_line("columns-keys-full");
    let shown = drawn(&ctx, &mut a, SIZE);
    // The sender's border dragged as far as it goes: the subject at its least.
    let subject = at(&shown, "Subject");
    drag(&ctx, &mut a, egui::pos2(subject.left() - crate::sizes::GAP_S / 2.0, subject.center().y), 2000.0);
    let kept = a.session.prefs.list_columns.widths.get(&ListColumn::From).copied();
    assert!(kept.is_some(), "the drag kept a width");
    drawn(&ctx, &mut a, SIZE);
    let mut on = None;
    for _ in 0..400 {
        let (focus, _) = press(&ctx, &mut a, Key::Tab, Modifiers::NONE);
        if let Some(f) = focus.filter(|f| a_column(f)) {
            on = Some(f);
            break;
        }
    }
    assert!(on.is_some(), "Tab reaches the column names");
    for _ in 0..ListColumn::ALL.len() {
        if on.as_deref() == Some("From") {
            break;
        }
        on = press(&ctx, &mut a, Key::ArrowRight, Modifiers::NONE).0;
    }
    assert_eq!(on.as_deref(), Some("From"));
    for _ in 0..2 {
        let (_, said) = press(&ctx, &mut a, Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(a.session.prefs.list_columns.widths.get(&ListColumn::From).copied(), kept, "no wider than drawn");
        assert!(!said.iter().any(|s| s.contains("made wider")), "{said:?}");
    }
    // Narrower still is.
    let (_, said) = press(&ctx, &mut a, Key::ArrowLeft, Modifiers::SHIFT);
    assert_eq!(a.session.prefs.list_columns.widths.get(&ListColumn::From).copied(), kept.map(|w| w - 8));
    assert!(said.iter().any(|s| s == "From made narrower"), "{said:?}");
}
