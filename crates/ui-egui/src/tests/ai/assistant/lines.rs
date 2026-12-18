//! What a card and the review inbox say a change does, and what a tool did, in the window's
//! language: the engine's lines came out in English in a German window ("Mark … flagged",
//! "Move … to …"). The data in them (a subject, a folder the person named) stays as it is.
//! Light, dark and German.

use super::*;

/// A few frames, for what was decided to show.
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// What's drawn in `lang`, dark or not.
fn drawn_in(ctx: &egui::Context, a: &mut MailApp, lang: &str, dark: bool) -> Vec<String> {
    a.ui.dark = Some(dark);
    a.ui.language = lang.into();
    frame(ctx, a, vec![]);
    let t = texts(ctx, a);
    a.ui.language = "en".into();
    a.ui.dark = Some(false);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    t
}

#[test]
fn a_proposals_line_is_said_in_the_windows_language_its_subject_kept() {
    let (mut a, ctx) = ready("assistant-lines-cards");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let first = a.session.list.first().cloned().expect("the sample's mail");
    let two: Vec<String> = a.session.list.iter().skip(1).take(2).map(|m| m.key.to_id()).collect();
    let calls =
        [("mark_messages", json!({"ids": [first.key.to_id()], "flagged": true})), ("move_messages", json!({"ids": two, "folder": "archive"}))];
    answers(&mut a, &chat, "", &calls);
    settle(&ctx, &mut a);
    let flag_en = format!("Mark “{}” flagged", first.subject);
    let flag_de = format!("„{}“ kennzeichnen", first.subject);
    for (lang, dark, flag, moved, gone) in [
        ("en", false, flag_en.as_str(), "Move 2 messages to Archive", "kennzeichnen"),
        ("en", true, flag_en.as_str(), "Move 2 messages to Archive", "kennzeichnen"),
        ("de", false, flag_de.as_str(), "2 Nachrichten nach Archiv verschieben", "Mark “"),
    ] {
        let t = drawn_in(&ctx, &mut a, lang, dark);
        assert!(has(&t, flag), "{lang} dark={dark}: {flag}: {t:?}");
        assert!(has(&t, moved), "{lang} dark={dark}: {moved}: {t:?}");
        assert!(!t.iter().any(|s| s.contains(gone)), "{lang} dark={dark}: nothing in another language ({gone}): {t:?}");
    }
    // The engine says it in English still: for the model, the CLI and outside agents.
    let run = a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).cloned().expect("its run");
    assert_eq!(run.what, flag_en);
    // Listed in the review inbox, with no chat shown: said there in German too.
    a.ui.assistant.chat = None;
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let t = drawn_in(&ctx, &mut a, "de", false);
    assert!(has(&t, &flag_de), "the review inbox: {t:?}");
}

#[test]
fn what_a_tool_did_is_said_in_the_windows_language() {
    let (mut a, ctx) = ready("assistant-lines-reads");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What's in my folders?"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("find_messages", json!({"query": "invoice"}))]);
    answers(&mut a, &chat, "Nothing much.", &[]);
    settle(&ctx, &mut a);
    super::chat::open_trail(&ctx, &mut a);
    for (lang, dark, line) in [("en", false, "Find “invoice”"), ("en", true, "Find “invoice”"), ("de", false, "„invoice“ suchen")] {
        let t = drawn_in(&ctx, &mut a, lang, dark);
        assert!(has(&t, line), "{lang} dark={dark}: {line}: {t:?}");
    }
}

/// A folder a line names by its path is named as the folders pane names it: "New folder … in
/// Inbox" stayed English in German, the Inbox passed as data.
#[test]
fn a_folder_a_line_names_is_named_as_the_folders_pane_names_it() {
    let (mut a, ctx) = ready("assistant-lines-folders");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Make a folder for receipts"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("create_folder", json!({"account": "sample", "name": "Receipts", "parent": "INBOX"}))]);
    settle(&ctx, &mut a);
    for (lang, dark, line) in [
        ("en", false, "New folder “Receipts” in Inbox"),
        ("en", true, "New folder “Receipts” in Inbox"),
        ("de", false, "Neuer Ordner „Receipts“ in Posteingang"),
    ] {
        let t = drawn_in(&ctx, &mut a, lang, dark);
        assert!(has(&t, line), "{lang} dark={dark}: {line}: {t:?}");
    }
    // The engine says it in English still.
    let run = a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).cloned().expect("its run");
    assert_eq!(run.what, "New folder “Receipts” in Inbox");
}
