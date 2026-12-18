//! Helpers in the window: a `delegate` call's card in its chat (its title, where it stands, its
//! answer, Open helper), the helper's own chat read-only with the way back, its reply under the
//! one that started it in AI settings › Record, and the Helpers switch in AI settings ›
//! Assistant. Light, dark and German.

use super::*;

/// A chat whose model hands the storyboard to a helper: the chat's id, and the helper's.
fn delegated(a: &mut MailApp) -> (String, String) {
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What does Zoe want for the storyboard?"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(a, &chat, "", &[("delegate", json!({"task": "Find what Zoe wants for the storyboard", "title": "Zoe's storyboard"}))]);
    let helper = a.session.ai.assistant.heads().find(|h| h.parent.as_deref() == Some(chat.as_str())).map(|h| h.id.clone()).expect("a helper began");
    (chat, helper)
}

#[test]
fn a_helpers_card_shows_in_its_chat_and_its_chat_is_read_only_in_light_dark_and_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de"), (true, "de")] {
        let (mut a, ctx) = ready(&format!("assistant-helpers-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        let _dressed = windows::layout::Dressed::new(egui::vec2(1280.0, 1000.0), lang);
        let de = lang == "de";
        let (chat, helper) = delegated(&mut a);
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        let title = if de { "Helfer: Zoe's storyboard" } else { "Helper: Zoe's storyboard" };
        let working = if de { "Arbeitet…" } else { "Working…" };
        let t = texts(&ctx, &mut a);
        assert!(has(&t, title) && has(&t, working), "{lang} dark {dark}: {t:?}");
        assert!(has(&t, "Find what Zoe wants for the storyboard"), "its task: {t:?}");
        assert!(has(&t, "Local · "), "{lang}: the model its helper asks, local: {t:?}");
        // It answers: its card says so, and its answer is there to open; the chat goes on.
        answers(&mut a, &helper, "Zoe wants the revised frames by Thursday.", &[]);
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        let (answered, its) = if de { ("Beantwortet", "Seine Antwort") } else { ("Answered", "Its answer") };
        let t = texts(&ctx, &mut a);
        assert!(has(&t, answered) && has(&t, its), "{lang} dark {dark}: {t:?}");
        // Open helper: its own chat, read-only, with the way back.
        click_named(&ctx, &mut a, if de { "Helfer öffnen" } else { "Open helper" });
        assert_eq!(a.ui.assistant.chat.as_deref(), Some(helper.as_str()));
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        let t = texts(&ctx, &mut a);
        let back = if de { "Zurück zu What does Zoe want" } else { "Back to What does Zoe want" };
        let read_only = if de { "Der Chat eines Helfers ist schreibgeschützt" } else { "A helper's chat is read-only" };
        let hint = if de { "Fragen zu Ihren E-Mails…" } else { "Ask about your mail…" };
        assert!(has(&t, back) && has(&t, read_only), "{lang} dark {dark}: {t:?}");
        assert!(has(&t, "Zoe wants the revised frames by Thursday."), "its answer, in its chat: {t:?}");
        assert!(!has(&t, hint), "{lang}: no box to write in: {t:?}");
        let back_named = a.session.ai.assistant.heads().find(|h| h.id == chat).map(|h| h.title.clone()).unwrap();
        click_named(&ctx, &mut a, &if de { format!("Zurück zu {back_named}") } else { format!("Back to {back_named}") });
        assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "back in the chat that started it");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// The way back over a helper's chat is one line, the long title of the chat that started it cut
/// short (all of it to a screen reader): wrapped, its second line went under the arrow.
#[test]
fn the_way_back_from_a_helper_is_one_line() {
    let (mut a, ctx) = ready("assistant-helper-back-line");
    let _dressed = windows::layout::Dressed::new(egui::vec2(1280.0, 1000.0), "");
    a.run("assistant.pane", json!({"on": true}));
    let asked = "What does Zoe want for the storyboard, the colour key and the revised frames for scenes four to seven on Thursday?";
    a.run("assistant.send", json!({"text": asked}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(&mut a, &chat, "", &[("delegate", json!({"task": "Find what Zoe wants", "title": "Zoe's storyboard"}))]);
    let helper = a.session.ai.assistant.heads().find(|h| h.parent.as_deref() == Some(chat.as_str())).map(|h| h.id.clone()).expect("a helper");
    answers(&mut a, &helper, "The revised frames.", &[]);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Open helper");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let title = a.session.ai.assistant.heads().find(|h| h.id == chat).map(|h| h.title.clone()).unwrap();
    let back = named(&ctx, &mut a, egui::vec2(1280.0, 1000.0))
        .into_iter()
        .find(|n| n.label.as_deref().is_some_and(|l| l.starts_with("Back to ")))
        .expect("the way back");
    assert_eq!(back.label.as_deref(), Some(format!("Back to {}", crate::widgets::shorten(&title, 60)).as_str()), "named in full");
    let rect = back.rect.expect("on screen");
    assert!(rect.height() < 2.0 * crate::sizes::CAPTION, "one line: {rect:?}");
}

/// A helper's reply is under the one that started it in AI settings › Record; the Helpers switch
/// in AI settings › Assistant turns them off and on.
#[test]
fn a_helpers_reply_is_nested_and_helpers_are_switched_in_settings() {
    let _tall = windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    let (mut a, ctx) = ready("assistant-helpers-settings");
    let (chat, helper) = delegated(&mut a);
    answers(&mut a, &helper, "Nothing found.", &[]);
    answers(&mut a, &chat, "Nothing yet.", &[]);
    a.run("ui.aiSettings", json!({"section": "record"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    let at = |s: &str| t.iter().position(|x| x.contains(s));
    assert!(at("A helper's reply").is_some(), "{t:?}");
    assert_eq!(t.iter().filter(|x| x.contains("Questions: 2")).count(), 1, "the chat's reply, once: {t:?}");
    assert!(at("Questions: 2") < at("A helper's reply"), "the helper's under its chat's: {t:?}");
    a.run("ui.aiSettings", json!({"section": "assistant"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&texts(&ctx, &mut a), "Helpers"));
    click_named(&ctx, &mut a, "Helpers");
    assert!(a.session.prefs.ai.helpers_off, "turned off");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Helpers");
    assert!(!a.session.prefs.ai.helpers_off, "on again");
}
