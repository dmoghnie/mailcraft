//! UI tests: spelling in the message being written: the subject checked as you type, as the
//! text is; the Spelling window (F7) going through the misspelled words one by one; and Send
//! opening it first when spelling is checked before sending.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// A message being written beside the list, in English, spelling as you type on.
fn writing(name: &str, subject: &str, body: &str) -> (MailApp, egui::Context) {
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let (mut a, _) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@example.org", "subject": subject, "body": body}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, ctx)
}

/// Click the lowest control named `label`: of two of that name, the dialog's, under the message
/// window's toolbar. By where it is, as the screen reader's nodes come in no set order (a
/// dialog's are placed by its kind's id).
fn click_lowest_named(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let all = named(ctx, a, SIZE);
    let at = all.iter().filter(|n| n.label.as_deref() == Some(label) && !n.disabled).filter_map(Named::centre).max_by(|p, q| p.y.total_cmp(&q.y));
    click(ctx, a, at.unwrap_or_else(|| panic!("no {label} to click")));
}

/// Where the red wavy lines under misspelled words start.
fn wavy_lines(ctx: &egui::Context, a: &mut MailApp) -> Vec<egui::Pos2> {
    let red = a.ui.tokens.danger;
    sized_frame(ctx, a, SIZE, vec![])
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Path(p) if p.stroke.color == egui::epaint::ColorMode::Solid(red) && p.points.len() > 2 => p.points.first().copied(),
            _ => None,
        })
        .collect()
}

/// What the Spelling window shows, if it's open: the word it's at.
fn shown_word(a: &MailApp) -> Option<String> {
    match &a.ui.dialog {
        Some(Dialog::Spelling(f)) => f.shown_word().map(str::to_string),
        _ => None,
    }
}

#[test]
fn the_subject_is_checked_as_you_type() {
    let (mut a, ctx) = writing("spelling-subject", "Abuot the plan", "Hello there");
    let lines = wavy_lines(&ctx, &mut a);
    assert_eq!(lines.len(), 1, "the subject's misspelled word underlined, the text has none: {lines:?}");
    // Its right-click menu offers the dictionary's suggestions over Cut, Copy and Paste.
    let word = lines[0] + egui::vec2(8.0, -6.0);
    click_at(&ctx, &mut a, word, egui::PointerButton::Secondary, Modifiers::NONE);
    let drawn = drawn_text(&ctx, &mut a, SIZE);
    assert!(drawn.iter().any(|d| d.text == "Paste"), "the box's own menu");
    let about = drawn.iter().find(|d| d.text == "About").expect("the suggestion in the menu").rect.center();
    click(&ctx, &mut a, about);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().map(|c| c.subject.as_str()), Some("About the plan"));
    assert!(wavy_lines(&ctx, &mut a).is_empty(), "spelled right now");
    // Off, as the text: none underlined.
    a.run("compose.update", json!({"subject": "Abuot the plan"}));
    a.run("options.spelling", json!({"on": false}));
    frame(&ctx, &mut a, vec![]);
    assert!(wavy_lines(&ctx, &mut a).is_empty(), "spelling as you type off");
}

/// F7 goes through the subject's misspelled words and then the text's: Change, Change all,
/// Ignore, Add to dictionary, then says there are none left.
#[test]
fn f7_goes_through_the_misspelled_words() {
    let (mut a, ctx) = writing("spelling-window", "Abuot the plan", "See you tomorow.\n> I wrot this\nWe recieve it tomorow. Ask Qwzorbix.");
    a.session.prefs.spelling = false;
    frame(&ctx, &mut a, vec![key(Key::F7, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("Abuot"), "the subject's first, even with spelling as you type off");
    // Change: the suggestion picked put in its place.
    click_named(&ctx, &mut a, "About");
    click_named(&ctx, &mut a, "Change");
    frame(&ctx, &mut a, vec![]);
    let c = a.session.compose.clone().unwrap();
    assert_eq!(c.subject, "About the plan");
    assert_eq!(shown_word(&a).as_deref(), Some("tomorow"), "then the text's; not the quoted line's");
    // Change all: each place it's misspelled.
    click_named(&ctx, &mut a, "tomorrow");
    click_named(&ctx, &mut a, "Change all");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().unwrap().body, "See you tomorrow.\n> I wrot this\nWe recieve it tomorrow. Ask Qwzorbix.");
    assert_eq!(shown_word(&a).as_deref(), Some("recieve"));
    // Ignore: left as it is, on to the next.
    click_named(&ctx, &mut a, "Ignore");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("Qwzorbix"));
    assert!(a.session.compose.as_ref().unwrap().body.contains("recieve"));
    // Add to dictionary: kept with the preferences.
    click_named(&ctx, &mut a, "Add to dictionary");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.dictionary.contains("Qwzorbix"));
    assert_eq!(shown_word(&a), None);
    let said = drawn_strings(&ctx, &mut a, SIZE);
    assert!(has(&said, "There are no more misspelled words."), "{said:?}");
    click_named(&ctx, &mut a, "Close");
    assert!(a.ui.dialog.is_none());
    a.run("spelling.addWord", json!({"word": "Qwzorbix", "remove": true}));
}

/// Check spelling before sending (off at first): Send opens the Spelling window when there are
/// misspelled words, which sends anyway when asked; with none, or turned off, Send sends.
#[test]
fn send_shows_the_misspelled_words_first_when_asked_to() {
    let (mut a, ctx) = writing("spelling-send", "Plans", "See you tomorow.");
    assert!(!a.session.prefs.spelling_before_send);
    a.run("options.spellingBeforeSend", json!({"on": true}));
    click_named(&ctx, &mut a, "Send");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("tomorow"), "the window first");
    assert!(a.session.compose.is_some(), "not sent");
    // Cancel: nothing sent.
    click_named(&ctx, &mut a, "Cancel");
    assert!(a.ui.dialog.is_none() && a.session.compose.is_some());
    // Sent anyway, as it is.
    click_named(&ctx, &mut a, "Send");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Send anyway");
    assert!(a.session.compose.is_none(), "sent");

    // Dealt with: Send in the window sends it.
    let (mut a, ctx) = writing("spelling-send-fixed", "Plans", "See you tomorow.");
    a.run("options.spellingBeforeSend", json!({"on": true}));
    frame(&ctx, &mut a, vec![Event::ModifiersChanged(Modifiers::ALT), key(Key::S, Modifiers::ALT)]);
    frame(&ctx, &mut a, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("tomorow"), "Alt+S too");
    click_named(&ctx, &mut a, "tomorrow");
    click_named(&ctx, &mut a, "Change");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a), None);
    // The Spelling window's Send, drawn over the message's own.
    click_lowest_named(&ctx, &mut a, "Send");
    assert!(a.session.compose.is_none(), "sent");

    // Nothing misspelled, or the option off: sent at once.
    for (on, body) in [(true, "See you tomorrow."), (false, "See you tomorow.")] {
        let (mut a, ctx) = writing("spelling-send-none", "Plans", body);
        a.run("options.spellingBeforeSend", json!({"on": on}));
        click_named(&ctx, &mut a, "Send");
        assert!(a.ui.dialog.is_none(), "{on} {body}");
        assert!(a.session.compose.is_none(), "sent: {on} {body}");
    }
}

/// In a message's own window, F7 opens the Spelling window only when no dialog is open there: it
/// replaced the one open (a Spelling window opened by Send, whose send was lost; Want to save your
/// changes?), as the main window's F7 never does.
#[test]
fn f7_in_a_message_s_window_leaves_an_open_dialog_alone() {
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let (mut a, _) = app("spelling-window-f7");
    a.session.prefs.new_mail_window = true;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.set_embed_viewports(false);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@example.org", "subject": "Plans", "body": "See you tomorow."}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let id = a.session.compose.as_ref().filter(|c| c.window).map(|c| c.id).expect("in a window of its own");
    a.ui.dialog = Some(Dialog::SaveChanges);
    a.ui.dialog_for = Some(id);
    frame(&ctx, &mut a, vec![key(Key::F7, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::SaveChanges)), "the dialog open kept");
    // With none open, F7 there opens the Spelling window.
    a.ui.dialog = None;
    a.ui.dialog_for = None;
    frame(&ctx, &mut a, vec![key(Key::F7, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("tomorow"));
}

/// The text an HTML signature or a pasted table stands for, which the editor keeps unseen under
/// the signature or table drawn over it, isn't gone through: the Spelling window, and Send with
/// spelling checked before sending, stopped at words the person couldn't see, and a change there
/// turned the signature or table back into plain text.
#[test]
fn the_text_under_a_signature_or_table_drawn_is_left_alone() {
    let (mut a, ctx) = writing("spelling-cards", "Plans", "");
    a.run("compose.discard", json!({}));
    let code = "<table><tr><td><b>Riley</b></td><td>Will recieve it</td></tr></table>";
    a.run("account.setSignature", json!({"account": "sample", "signature": "", "code": code}));
    a.run("mail.new", json!({}));
    let signed = a.session.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default();
    a.run("compose.update", json!({"to": "ann@example.org", "subject": "Plans", "body": format!("We recieve it tomorow.{signed}")}));
    let table = "<table><tr><td>Frames</td><td>Recieve</td></tr></table>";
    a.run("compose.pasteHtml", json!({"html": table, "at": "We recieve it tomorow.".len()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let cards = |a: &MailApp| a.session.compose.as_ref().map(|c| (c.signature_card().is_some(), c.table_places().len()));
    assert_eq!(cards(&a), Some((true, 1)), "{:?}", a.session.compose.as_ref().map(|c| &c.body));
    frame(&ctx, &mut a, vec![key(Key::F7, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("recieve"));
    click_named(&ctx, &mut a, "receive");
    click_named(&ctx, &mut a, "Change all");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("tomorow"), "the table's and the signature's left alone");
    click_named(&ctx, &mut a, "tomorrow");
    click_named(&ctx, &mut a, "Change");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a), None, "none left that can be seen");
    assert_eq!(cards(&a), Some((true, 1)), "the signature and the table still drawn");
    let body = a.session.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default();
    assert!(body.starts_with("We receive it tomorrow.") && body.contains("Will recieve it") && body.contains("Recieve"), "{body:?}");
    click_named(&ctx, &mut a, "Close");
    // Sent at once with spelling checked before sending: nothing seen is misspelled.
    a.run("options.spellingBeforeSend", json!({"on": true}));
    click_named(&ctx, &mut a, "Send");
    assert!(a.ui.dialog.is_none() && a.session.compose.is_none(), "sent");
}

/// The original under a reply isn't gone through: written in plain text, it's in the reply's
/// text unquoted, under who sent it to whom (the line over it an empty paragraph drawn as a
/// rule, not a line of underscores). The window stopped at the sender's name, Send opened it for
/// every reply to them, and Change all changed what they wrote.
#[test]
fn the_original_under_a_reply_is_left_alone() {
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let (mut a, _) = app("spelling-reply");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let raw = b"From: Ngozi Okafor <ngozi@far.example>\r\nTo: Sam <sam@studio.example>\r\nSubject: Frames\r\n\
Date: Fri, 13 Nov 2026 10:00:00 +0000\r\nMessage-ID: <frames@far.example>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
Can you send the framess? Thanks, Ngozi Okafor\r\n";
    let k = with_raw(&mut a, 9_101, raw);
    a.run("list.open", json!({"key": k.to_id()}));
    a.run("mail.reply", json!({}));
    let quoted = a.session.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default();
    assert!(quoted.contains("Can you send the framess?") && a.session.compose.as_ref().is_some_and(|c| c.quote.is_none()), "{quoted:?}");
    // Typed on its first line, the original's rule kept (compose.update's text has none).
    if let Some(c) = a.session.compose.as_mut() {
        c.body.insert_str(0, "I'll send the framess");
        c.styles.fit(&c.body);
    }
    assert!(a.session.compose.as_ref().and_then(|c| c.original_at()).is_some(), "the line over the original");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    frame(&ctx, &mut a, vec![key(Key::F7, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("framess"));
    click_named(&ctx, &mut a, "frames");
    click_named(&ctx, &mut a, "Change all");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a), None, "nothing in the original");
    let body = a.session.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default();
    assert!(body.starts_with("I'll send the frames\n") && body.contains("Can you send the framess?"), "what they wrote kept: {body:?}");
    click_named(&ctx, &mut a, "Close");
    // Sent at once with spelling checked before sending: the reply's own text is spelled right.
    a.run("options.spellingBeforeSend", json!({"on": true}));
    click_named(&ctx, &mut a, "Send");
    assert!(a.ui.dialog.is_none() && a.session.compose.is_none(), "sent");
}

/// Gap 6: Ignore all in the subject's menu takes the line off its word and keeps it with the
/// preferences; clearing the words ignored marks it again, and Undo ignores it again. (A word no
/// other test uses: the checker's words are the process's.)
#[test]
fn ignore_all_lasts_until_the_words_ignored_are_cleared() {
    let (mut a, ctx) = writing("spelling-ignored", "Ask Vrexquillon", "Hello there");
    let lines = wavy_lines(&ctx, &mut a);
    assert_eq!(lines.len(), 1, "{lines:?}");
    click_at(&ctx, &mut a, lines[0] + egui::vec2(8.0, -6.0), egui::PointerButton::Secondary, Modifiers::NONE);
    let ignore = drawn_text(&ctx, &mut a, SIZE).into_iter().find(|d| d.text == "Ignore all").expect("Ignore all in the menu").rect.center();
    click(&ctx, &mut a, ignore);
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.spelling_ignored.contains("Vrexquillon"), "kept with the preferences");
    // Out of the box, so the word isn't taken for one being typed (the test's clock is at 0).
    ctx.memory_mut(|m| m.stop_text_input());
    assert!(wavy_lines(&ctx, &mut a).is_empty(), "ignored");

    a.run("spelling.ignoreAll", json!({"clear": true}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(wavy_lines(&ctx, &mut a).len(), 1, "marked again once cleared");
    a.run("edit.undo", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert!(wavy_lines(&ctx, &mut a).is_empty(), "ignored again with Undo");
    a.run("spelling.ignoreAll", json!({"clear": true}));
    frame(&ctx, &mut a, vec![]);
}

/// Gap 6: the Spelling window's Ignore all keeps the word with the preferences and goes on to
/// the next misspelled word, the word ignored left out of it from then on.
#[test]
fn the_spelling_windows_ignore_all_keeps_the_word() {
    let (mut a, ctx) = writing("spelling-window-ignored", "Plans", "Ask Plorvendax. Then Plorvendax again, tomorow.");
    frame(&ctx, &mut a, vec![key(Key::F7, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(shown_word(&a).as_deref(), Some("Plorvendax"));
    click_named(&ctx, &mut a, "Ignore all");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.spelling_ignored.contains("Plorvendax"), "kept with the preferences");
    assert_eq!(shown_word(&a).as_deref(), Some("tomorow"), "on past each place it's written");
    a.run("spelling.ignoreAll", json!({"clear": true}));
    frame(&ctx, &mut a, vec![]);
}
