//! UI tests (fork issue 190): **Memory used** under an answer lists the facts its model was
//! given, said as given, each changed or forgotten from there; and the box's Memory switch
//! leaves memory out of one chat. Light, dark and German.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1000.0);

/// The fold named `label` opened, and what's drawn then: its card takes its place in its second
/// frame, and a fold opens over a few.
fn opened(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Vec<String> {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    click_named(ctx, a, label);
    for _ in 0..8 {
        frame(ctx, a, vec![]);
    }
    texts(ctx, a)
}

/// `text` remembered by the person, pinned: its id.
fn pinned(a: &mut MailApp, text: &str) -> String {
    let added = a.session.run("memory.add", &json!({"text": text, "kind": "business", "pinned": true})).unwrap();
    added["id"].as_str().unwrap().to_string()
}

/// A chat begun in the pane and answered with `answer`: its id.
fn answered(a: &mut MailApp, answer: &str) -> String {
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "When do we ship?"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    answers(a, &chat, answer, &[]);
    chat
}

/// An answer given a pinned fact says so, folded; opened, the fact is there with where it
/// came from and that it was given, not that the answer rests on it. Change… opens it to be
/// changed; Forget deletes it (said, with Undo), and the answer then counts it as forgotten.
#[test]
fn memory_used_lists_what_the_answer_was_given_and_forgets_it() {
    let (mut a, ctx) = ready("assistant-memory-used");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let fact = pinned(&mut a, "Ships on Tuesdays");
    let chat = answered(&mut a, "By the next working day.");
    let kept = a.session.ai.assistant.chat(&chat).and_then(|c| c.turns.last()).map(|t| t.memory.clone());
    assert_eq!(kept, Some(vec![fact]), "kept with the answer");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Memory used: 1") && !has(&t, "Ships on Tuesdays"), "folded: {t:?}");
    let t = opened(&ctx, &mut a, "Memory used: 1");
    for said in
        ["Ships on Tuesdays", "Given to the model with this answer. That doesn't mean the answer rests on it", "Written by you", "Change…", "Forget"]
    {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    click_named(&ctx, &mut a, "Ships on Tuesdays: Change…");
    assert!(matches!(a.ui.dialog, Some(crate::dialogs::Dialog::Memory(_))), "opened to be changed");
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Ships on Tuesdays: Forget");
    assert_eq!(a.session.run("memory.list", &json!({})).unwrap()["total"], 0, "forgotten");
    let said: Vec<String> = a.session.notices.iter().map(|n| n.text.clone()).collect();
    assert!(said.iter().any(|n| n == "Memory deleted"), "{said:?}");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Forgotten since: 1") && !has(&t, "Ships on Tuesdays") && !has(&t, "Written by you"), "{t:?}");
}

/// An answer given nothing says nothing of memory.
#[test]
fn an_answer_given_no_memory_says_nothing_of_it() {
    let (mut a, ctx) = ready("assistant-memory-none");
    answered(&mut a, "On Tuesdays.");
    assert!(!has(&texts(&ctx, &mut a), "Memory used"));
}

/// The node named Memory in the box: the switch.
fn switch(ctx: &egui::Context, a: &mut MailApp) -> Named {
    named(ctx, a, SIZE).into_iter().find(|n| n.label.as_deref() == Some("Memory")).expect("the box's Memory switch")
}

/// The box's Memory switch, turned off for a new chat, begins it with memory left out: its
/// answer was given none. While the chat answers the switch can't be changed; once it has,
/// turned on again, the chat uses memory. A new chat begins with it on.
#[test]
fn the_memory_switch_leaves_memory_out_of_one_chat() {
    let (mut a, ctx) = ready("assistant-memory-switch");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let fact = pinned(&mut a, "Ships on Tuesdays");
    a.run("assistant.pane", json!({"on": true}));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(switch(&ctx, &mut a).selected, "on until turned off");
    click_named(&ctx, &mut a, "Memory");
    assert!(!switch(&ctx, &mut a).selected);
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let left_out = |a: &MailApp| a.session.ai.assistant.chat(&chat).map(|c| c.memory_out);
    assert_eq!(left_out(&a), Some(true), "begun with memory left out");
    frame(&ctx, &mut a, vec![]);
    let now = switch(&ctx, &mut a);
    assert!(!now.selected && now.disabled, "not changed while it answers: {now:?}");
    answers(&mut a, &chat, "Nothing urgent.", &[]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Nothing urgent.") && !has(&t, "Memory used"), "given none: {t:?}");
    // Turned on again: the chat's next answer is given the pinned fact.
    click_named(&ctx, &mut a, "Memory");
    assert_eq!(left_out(&a), Some(false));
    a.run("assistant.send", json!({"chat": chat, "text": "And tomorrow?"}));
    answers(&mut a, &chat, "The same.", &[]);
    let kept = a.session.ai.assistant.chat(&chat).and_then(|c| c.turns.last()).map(|t| t.memory.clone());
    assert_eq!(kept, Some(vec![fact]));
    assert!(has(&texts(&ctx, &mut a), "Memory used: 1"));
    // Another new chat isn't begun without it: the switch was for that one chat.
    click_named(&ctx, &mut a, "New chat");
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(switch(&ctx, &mut a).selected, "a new chat uses memory again");
}

/// Light, dark and German: the fold opened is drawn, in German in German, nothing cut or over
/// other text.
#[test]
fn memory_used_reads_in_dark_and_in_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        let (mut a, ctx) = ready(&format!("assistant-memory-used-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        let _dressed = windows::layout::Dressed::new(SIZE, lang);
        pinned(&mut a, "Ships on Tuesdays");
        answered(&mut a, "By the next working day.");
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let said = if lang == "de" { ["Verwendetes Gedächtnis: 1", "Vergessen"] } else { ["Memory used: 1", "Forget"] };
        let t = opened(&ctx, &mut a, said[0]);
        for line in said {
            assert!(has(&t, line), "{lang} dark {dark}: {line}: {t:?}");
        }
        if lang == "de" {
            assert!(!has(&t, "Memory used") && !has(&t, "Given to the model"), "{t:?}");
        }
        let findings: Vec<String> = super::super::chat::layout_findings(&ctx, &mut a)
            .into_iter()
            .filter(|f| said.iter().any(|o| f.contains(o)) || f.contains("Ships on Tuesdays"))
            .collect();
        assert!(findings.is_empty(), "{lang} dark {dark}: {findings:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
