//! Gap 32: Outlook's columns the list doesn't show at first: who it went to, when it was sent, a
//! follow-up's due day and the mailbox, each chosen in the columns' menu and saying its part.

use super::*;

/// Wide enough for every column.
const WIDE: egui::Vec2 = egui::vec2(1920.0, 900.0);
const TO: &str = "Bram Visser";
const SENT_DAYS_AGO: i64 = 3;

/// The sample with a message sent to Bram three days before it came, first in its Inbox, in the
/// single-line list.
fn sent_earlier(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.session.prefs.animations = false;
    let to = vec![mailcraft_engine::model::EmailAddress::new(TO, "bram@example.com")];
    let d = mailcraft_engine::mime::Draft { subject: SUBJECT.into(), body: "Late.".into(), to, ..Default::default() };
    let from = mailcraft_engine::model::EmailAddress::new(NAME, "alexandra@example.com");
    let raw = mailcraft_engine::mime::build(&d, &from, NOW - SENT_DAYS_AGO * 86_400, "<added@x>").unwrap();
    // Come now, as the server says.
    let store = a.session.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid: 9904 };
    let mut m = mailcraft_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW);
    m.received = NOW;
    inbox.messages.insert(0, m.into());
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    a.session.apply(MailEvent::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.session.prefs.reading_pane = ReadingPane::Bottom;
    a.run("view.singleLine", json!({"on": true}));
    (a, ctx)
}

/// The texts on the header's line (where "Subject" is), left to right.
fn header_names(shown: &[Drawn]) -> Vec<String> {
    let line = at(shown, "Subject").center().y;
    let mut on: Vec<&Drawn> = shown.iter().filter(|d| d.seen() && (d.rect.center().y - line).abs() < 1.0).collect();
    on.sort_by(|x, y| x.rect.left().total_cmp(&y.rect.left()));
    on.into_iter().map(|d| d.text.clone()).collect()
}

/// None at first; chosen in the header's menu, each is named over the rows and says its part of
/// the message under its name: the recipients, the time it was sent (not when it came), the day
/// its follow-up is due, its account. Each sorts the list by what it says.
#[test]
fn outlooks_other_columns_say_their_part() {
    let (mut a, ctx) = sent_earlier("columns-added");
    let names = header_names(&drawn(&ctx, &mut a, WIDE));
    for name in ["To", "Sent", "Due date", "Mailbox"] {
        assert!(!names.iter().any(|n| n.starts_with(name)), "{name} not at first: {names:?}");
    }
    // Chosen in the header's right-click menu, as the others are.
    for name in ["To", "Sent", "Due date", "Mailbox"] {
        let shown = drawn(&ctx, &mut a, WIDE);
        click_at(&ctx, &mut a, at(&shown, "Subject").center(), egui::PointerButton::Secondary, Modifiers::NONE);
        let menu = named(&ctx, &mut a, WIDE);
        let b = menu.iter().find(|n| n.role == egui::accesskit::Role::CheckBox && n.name() == Some(name)).and_then(Named::centre);
        click(&ctx, &mut a, b.unwrap_or_else(|| panic!("{name} in the menu")));
    }
    let key = a.session.list.iter().find(|m| m.subject == SUBJECT).map(|m| m.key.clone()).unwrap();
    a.run("list.select", json!({"key": key.to_id()}));
    a.run("mail.flag", json!({"due": "tomorrow"}));
    let shown = drawn(&ctx, &mut a, WIDE);
    let names = header_names(&shown);
    for name in ["From", "To", "Subject", "Received ↓", "Sent", "Size", "Categories", "Due date", "Mailbox"] {
        assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
    }
    let clock = &a.session.clock;
    let sent = crate::i18n::date(&mailcraft_engine::model::dates::list_time(NOW - SENT_DAYS_AGO * 86_400, clock));
    let received = crate::i18n::date(&mailcraft_engine::model::dates::list_time(NOW, clock));
    let due = mailcraft_engine::model::dates::FollowUp::from_code("tomorrow").unwrap().due(clock);
    let due = crate::i18n::date(&mailcraft_engine::model::dates::day_short(due, clock));
    let mailbox = a.session.account("sample").unwrap().mailbox_name().to_string();
    // Each under its name, on our row.
    let row = at(&shown, SUBJECT).center().y;
    let on_row = |text: &str| {
        shown.iter().find(|d| d.text == text && d.seen() && (d.rect.center().y - row).abs() < 2.0).map(|d| d.rect).unwrap_or_else(|| {
            let near: Vec<_> = shown.iter().filter(|d| (d.rect.center().y - row).abs() < 8.0).map(|d| (&d.text, d.rect)).collect();
            panic!("{text} on the row: {near:?}")
        })
    };
    for (name, part) in
        [("To", TO), ("Sent", sent.as_str()), ("Received ↓", received.as_str()), ("Due date", due.as_str()), ("Mailbox", mailbox.as_str())]
    {
        assert!((at(&shown, name).left() - on_row(part).left()).abs() < 1.0, "{part} under {name}");
    }
    assert_ne!(sent, received, "when it was sent, not when it came");
    // And to a screen reader, the row read as one item, each named by its column.
    let spoken = named(&ctx, &mut a, WIDE);
    let row = spoken.iter().find(|n| n.role == egui::accesskit::Role::ListItem && n.name().is_some_and(|l| l.contains(SUBJECT)));
    let row = row.and_then(Named::name).unwrap_or_default();
    for part in [format!("To: {TO}"), format!("Sent: {sent}"), format!("Due date: {due}"), format!("Mailbox: {mailbox}")] {
        assert!(row.contains(&format!(", {part}")), "{part} in {row:?}");
    }

    // Each sorts, by what it says (gap 32): a button saying so to a screen reader.
    let spoken = named(&ctx, &mut a, WIDE);
    let role = |name: &str| spoken.iter().find(|n| n.name() == Some(name)).map(|n| n.role);
    for name in ["To", "Sent", "Due date", "Mailbox"] {
        assert_eq!(role(name), Some(egui::accesskit::Role::Button), "{name}");
    }
    use mailcraft_engine::Arrange;
    for (name, by, arrow) in
        [("To", Arrange::To, "↑"), ("Sent", Arrange::Sent, "↓"), ("Due date", Arrange::DueDate, "↑"), ("Mailbox", Arrange::Mailbox, "↑")]
    {
        // The name on the header's line (the folder pane has a Sent too).
        let shown = drawn(&ctx, &mut a, WIDE);
        let line = at(&shown, "Subject").center().y;
        let over = shown.iter().find(|d| d.seen() && d.text == name && (d.rect.center().y - line).abs() < 1.0).map(|d| d.rect.center());
        let over = over.unwrap_or_else(|| panic!("{name} over the list"));
        // Clicked in the wide window (the columns stand elsewhere in a narrower one).
        for event in [Event::PointerMoved(over), press(over, true), press(over, false)] {
            sized_frame(&ctx, &mut a, WIDE, vec![event]);
        }
        assert_eq!((a.session.prefs.arrange, a.session.prefs.reverse_sort), (by, false), "{name}");
        let names = header_names(&drawn(&ctx, &mut a, WIDE));
        assert!(names.contains(&format!("{name} {arrow}")), "{name} sorted its own way first: {names:?}");
    }

    // Kept as chosen, to the next start.
    let (mut b, _) = app("columns-added-again");
    b.restore_state(&a.saved_state());
    assert_eq!(b.session.prefs.list_columns, a.session.prefs.list_columns);
}

/// In Sent the sender's column says who a message went to, named "To"; with the To column beside
/// it, it says who it's from again, so the two aren't the same. The time's column is the date
/// there either way: sent mail was never received.
#[test]
fn in_sent_the_to_column_leaves_the_sender_its_own() {
    let (mut a, ctx) = single_line("columns-added-sent");
    a.run("folder.open", json!({"account": "sample", "folder": "Sent"}));
    let names = header_names(&drawn(&ctx, &mut a, WIDE));
    assert_eq!(names.iter().filter(|n| n.starts_with("To")).count(), 1, "{names:?}");
    assert!(!names.iter().any(|n| n == "From"), "{names:?}");
    let dated = |names: &[String]| names.iter().any(|n| n.starts_with("Date")) && !names.iter().any(|n| n.starts_with("Received"));
    assert!(dated(&names), "{names:?}");
    a.run("view.listColumns", json!({"column": "to", "shown": true}));
    let shown = drawn(&ctx, &mut a, WIDE);
    let names = header_names(&shown);
    assert!(names.iter().any(|n| n == "From") && names.iter().filter(|n| n.starts_with("To")).count() == 1, "{names:?}");
    assert!(dated(&names), "the time's column still the date: {names:?}");
    // The sender's column: who it's from, not "To: …".
    let from = at(&shown, "From");
    let under: Vec<&Drawn> = shown.iter().filter(|d| d.seen() && (d.rect.left() - from.left()).abs() < 1.0 && d.rect.top() > from.bottom()).collect();
    assert!(!under.is_empty() && under.iter().all(|d| !d.text.starts_with("To:")), "{:?}", under.iter().map(|d| &d.text).collect::<Vec<_>>());
    // A screen reader hears the row as it's shown: who it's from first, then who it went to.
    let m = a.session.list.iter().find(|m| m.to.first().is_some_and(|t| t.display() != m.from.display())).expect("sent mail").clone();
    let spoken = named(&ctx, &mut a, WIDE);
    let row = spoken
        .iter()
        .filter(|n| n.role == egui::accesskit::Role::ListItem)
        .filter_map(Named::name)
        .find(|l| l.contains(&m.subject))
        .unwrap_or_else(|| panic!("{} read", m.subject));
    let to = mailcraft_engine::model::addr::display_list(&m.to);
    assert!(row.starts_with(&format!("{}, ", m.from.display())) && row.contains(&format!(", To: {to}")), "{row:?}");
}
