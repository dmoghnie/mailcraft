//! Gap 32: the two-line list's own columns, of those its lines can show: chosen, each says its
//! part at the first line's end (when it was sent, its size, its follow-up's due day, its
//! mailbox), the time (at the subject's line's end, issue #515) goes when it's hidden, and
//! nothing is drawn over anything else; in light and dark, in English and German.

use super::*;

/// Wide enough for every column.
const WIDE: egui::Vec2 = egui::vec2(1920.0, 900.0);
const WHO: &str = "Bea Lindqvist";
const TOPIC: &str = "Prints for the studio wall";
const SENT_AGO: i64 = 3 * 86_400;

/// The sample with a message sent three days before it came, first in its Inbox and flagged
/// for tomorrow, in the two-line list (the reading pane under it); and its key.
fn two_line(name: &str) -> (MailApp, egui::Context, MessageKey) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.session.prefs.animations = false;
    let d = mailcraft_engine::mime::Draft { subject: TOPIC.into(), body: "Here they are.".into(), ..Default::default() };
    let from = mailcraft_engine::model::EmailAddress::new(WHO, "bea@studio.example");
    let raw = mailcraft_engine::mime::build(&d, &from, NOW - SENT_AGO, "<two-line@studio.example>").unwrap();
    let store = a.session.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid: 9905 };
    let mut m = mailcraft_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW);
    m.received = NOW;
    m.size = u32::try_from(raw.len()).unwrap();
    inbox.messages.insert(0, m.into());
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    store.write_body(&key, &raw).unwrap();
    a.session.apply(MailEvent::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.session.prefs.reading_pane = ReadingPane::Bottom;
    assert!(!a.session.prefs.single_line, "the two-line list");
    a.run("list.select", json!({"key": key.to_id()}));
    a.run("mail.flag", json!({"due": "tomorrow"}));
    (a, ctx, key)
}

/// The texts drawn on the first line of our row (where the sender is), left to right.
fn first_line(shown: &[Drawn]) -> Vec<Drawn> {
    let line = at(shown, WHO).center().y;
    let mut on: Vec<Drawn> = shown.iter().filter(|d| d.seen() && (d.rect.center().y - line).abs() < 3.0).cloned().collect();
    on.sort_by(|x, y| x.rect.left().total_cmp(&y.rect.left()));
    on
}

/// At first the time alone, as before it had columns. With Sent, Size, Due date and Mailbox
/// chosen and the time hidden, each says its part after the sender, in the order the columns
/// stand, none over another or past the row; a screen reader hears them named. Light and
/// dark, English and German.
#[test]
fn the_two_line_list_shows_the_columns_chosen() {
    for dark in [false, true] {
        for lang in ["en", "de"] {
            let when = format!("{lang}, dark {dark}");
            let (mut a, ctx, key) = two_line(&format!("two-line-columns-{lang}-{dark}"));
            a.ui.dark = Some(dark);
            a.ui.language = lang.into();
            // The first frame readies the fonts; the language is taken from the next.
            drawn(&ctx, &mut a, WIDE);
            let clock = a.session.clock;
            let list_time = |t: i64| crate::i18n::date(&mailcraft_engine::model::dates::list_time(t, &clock));
            let (sent, received) = (list_time(NOW - SENT_AGO), list_time(NOW));
            assert_ne!(sent, received, "{when}");
            let due = mailcraft_engine::model::dates::FollowUp::from_code("tomorrow").unwrap().due(&clock);
            let due = crate::i18n::date(&mailcraft_engine::model::dates::day_short(due, &clock));
            let mailbox = a.session.account("sample").unwrap().mailbox_name().to_string();
            assert!(mailbox.chars().count() <= 24, "shown whole: {mailbox}");
            let size = a.session.list.iter().find(|m| m.key == key).map(|m| m.size).unwrap();
            assert!(size > 0);
            let size = crate::widgets::human_bytes(u64::from(size));
            let sent_text = tf!("{column}: {value}", column = crate::i18n::t("Sent"), value = sent);
            let due_text = tf!("Due {date}", date = due);

            let texts = |shown: &[Drawn]| first_line(shown).into_iter().map(|d| d.text).collect::<Vec<_>>();
            let first = drawn(&ctx, &mut a, WIDE);
            let at_first = texts(&first);
            // The time alone at first, at the end of the subject's line (issue #515).
            let topic = at(&first, TOPIC);
            let time = first.iter().find(|d| d.seen() && d.text == received && (d.rect.center().y - topic.center().y).abs() < 4.0);
            assert!(time.is_some_and(|d| d.rect.left() > topic.right()), "{when}: the time at the subject's line's end, at first: {at_first:?}");
            for part in [&sent_text, &due_text, &mailbox, &size] {
                assert!(!at_first.contains(part), "{when}: {part} not at first: {at_first:?}");
            }

            for column in ["sent", "size", "dueDate", "mailbox"] {
                a.run("view.listColumns", json!({"column": column, "shown": true, "twoLine": true}));
            }
            a.run("view.listColumns", json!({"column": "received", "shown": false, "twoLine": true}));
            let shown = drawn(&ctx, &mut a, WIDE);
            let line = first_line(&shown);
            let words: Vec<&str> = line.iter().map(|d| d.text.as_str()).collect();
            assert!(!words.contains(&received.as_str()), "{when}: the time hidden: {words:?}");
            let place = |part: &str| line.iter().position(|d| d.text == part).unwrap_or_else(|| panic!("{when}: {part} in {words:?}"));
            let places = [place(WHO), place(&sent_text), place(&size), place(&due_text), place(&mailbox)];
            assert!(places.windows(2).all(|w| w[0] < w[1]), "{when}: in the columns' order after the sender: {words:?}");
            // Nothing over anything else, nothing past the row (the list's own width).
            for pair in line.windows(2) {
                assert!(pair[0].ink.right() <= pair[1].ink.left(), "{when}: {} over {}", pair[0].text, pair[1].text);
            }
            let subject = at(&shown, TOPIC);
            let beside = |d: &&Drawn| d.seen() && d.text == received && (d.rect.center().y - subject.center().y).abs() < 4.0;
            assert!(!shown.iter().any(|d| beside(&d)), "{when}: the time hidden on the subject's line too");
            let end = line.last().map_or(0.0, |d| d.ink.right());
            assert!(end <= WIDE.x && end > subject.right(), "{when}: at the row's end");

            let spoken = named(&ctx, &mut a, WIDE);
            let row = spoken.iter().find(|n| n.role == egui::accesskit::Role::ListItem && n.name().is_some_and(|l| l.contains(TOPIC)));
            let row = row.and_then(Named::name).unwrap_or_default();
            let named_as = |column: &str, value: &str| tf!("{column}: {value}", column = crate::i18n::t(column), value = value);
            for part in [named_as("Sent", &sent), named_as("Due date", &due), named_as("Mailbox", &mailbox)] {
                assert!(row.contains(&part), "{when}: {part} in {row:?}");
            }
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// The arrangement menu's Columns in the two-line list are its own: those its lines can show,
/// each ticked as it shows there (not the sender, the subject, the recipients or the
/// checkboxes); a click shows one there, and the single-line list's stay as they were.
#[test]
fn the_two_line_lists_columns_are_chosen_in_its_menu() {
    let (mut a, ctx, _) = two_line("two-line-columns-menu");
    let size = SIZE;
    drawn(&ctx, &mut a, size);
    click_named(&ctx, &mut a, "By Date");
    let columns = named(&ctx, &mut a, size).into_iter().find(|n| n.name() == Some("Columns")).and_then(|n| n.centre()).expect("Columns in the menu");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(columns)]);
    }
    let menu = named(&ctx, &mut a, size);
    let mut boxes: Vec<(&str, bool)> =
        menu.iter().filter(|n| n.role == egui::accesskit::Role::CheckBox).filter_map(|n| Some((n.name()?, n.selected))).collect();
    boxes.sort_unstable();
    let mut want = [
        ("Importance", true),
        ("Attachments", true),
        ("Received", true),
        ("Sent", false),
        ("Size", false),
        ("Categories", true),
        ("Flag status", true),
        ("Due date", false),
        ("Mailbox", false),
    ];
    want.sort_unstable();
    assert_eq!(boxes, want);
    let single = a.session.prefs.list_columns.clone();
    let size_box = menu.iter().find(|n| n.role == egui::accesskit::Role::CheckBox && n.name() == Some("Size")).and_then(Named::centre).unwrap();
    click(&ctx, &mut a, size_box);
    let now = &a.session.prefs.list_columns;
    assert!(now.two_line_shown(mailcraft_engine::ListColumn::Size), "shown in the two-line list");
    assert_eq!((&now.hidden, &now.added), (&single.hidden, &single.added), "the single-line list's as they were");
}
