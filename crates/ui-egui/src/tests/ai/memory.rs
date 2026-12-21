//! AI settings › Memory in the window: what MailCraft's AI remembers listed by kind and what
//! it's about, with the accounts each came from; what waits for review kept or deleted; a memory
//! changed in its form, deleted with Undo; the latest changes MailCraft's AI made undone; Delete
//! all memory asked first. Drawn in light, dark and German. And a memory written in a chat
//! undone from its card.

use super::*;
use crate::backstage::{AiSection, Page};
use mailcraft_engine::model::{AiAnswer, AiDone, AiToolCall};
use serde_json::Value;

const TALL: egui::Vec2 = egui::vec2(1280.0, 8000.0);
const AT: i64 = 1_790_000_000;
const SHIPS: &str = "Ships on Tuesdays";
const ZOE: &str = "Zoe Park signs off the storyboards";
const BANK: &str = "The print shop has new bank details";

fn fact(id: &str, text: &str, by: Value, review: &str, extra: Value) -> Value {
    let mut f = json!({"id": id, "kind": "business", "scope": {"on": "global"}, "text": text, "by": by, "review": review,
        "created": AT, "updated": AT, "rev": 1});
    if let (Some(f), Some(extra)) = (f.as_object_mut(), extra.as_object()) {
        f.extend(extra.clone());
    }
    f
}

/// The app with a model on this computer, and a memory kept as an earlier run left it: one of
/// the person's own, pinned; one MailCraft's AI wrote from the sample account's mail; one an
/// automation an arriving message started wrote, to review.
fn remembering(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    let zoe = fact(
        "k0000000002",
        ZOE,
        json!({"who": "assistant", "chat": "c1"}),
        "kept",
        json!({"kind": "person", "scope": {"on": "contact", "address": "zoe@studio.example"}, "sources": ["sample"]}),
    );
    let book = json!({
        "version": 1,
        "facts": {
            "k0000000001": fact("k0000000001", SHIPS, json!({"who": "person"}), "kept", json!({"pinned": true})),
            "k0000000002": zoe,
            "k0000000003": fact("k0000000003", BANK, json!({"who": "automation", "name": "Invoices", "byMail": true}), "toReview", json!({"sources": ["sample"]})),
        },
        "changes": [{"seq": 1, "at": AT, "by": {"who": "assistant", "chat": "c1"}, "chat": "c1", "call": "call_0", "fact": "k0000000002", "after": zoe}],
        "seq": 1,
    });
    let store = a.session.store.clone().expect("a store");
    store.save_doc("memory.json", &book).unwrap();
    a.run("ui.aiSettings", json!({"section": "memory"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, ctx)
}

fn listed(a: &mut MailApp, review: &str) -> Vec<String> {
    let v = a.session.run("memory.list", &json!({"review": review})).unwrap();
    v["facts"].as_array().unwrap().iter().map(|f| f["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_memory_page_lists_what_is_remembered_in_light_dark_and_german() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = remembering("memory-page");
    assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(AiSection::Memory)));
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let shown = drawn_strings(&ctx, &mut a, TALL);
        let labels = ["Let MailCraft's AI remember", "To review", "Memories", "Recent changes", "Delete all memory", "Find a memory", "All kinds"]
            .map(|l| crate::i18n::t(l).to_string());
        crate::i18n::set_current(crate::i18n::Lang::EN);
        a.ui.language = "en".into();
        for label in labels {
            assert!(has(&shown, &label), "{lang} dark={dark}: {label}: {shown:?}");
        }
        assert!(has(&shown, SHIPS) && has(&shown, ZOE) && has(&shown, BANK), "{lang} dark={dark}: {shown:?}");
        // What it's about and whose mail it came from, under it.
        assert!(shown.iter().any(|s| s.contains("zoe@studio.example") && s.contains("riley@studio.example")), "{lang}: {shown:?}");
        if lang == "de" {
            assert!(has(&shown, "Erinnerungen") && !has(&shown, "Memories"), "translated: {shown:?}");
            // One word for it on the page: the memory is "Gedächtnis", never "Speicher" (storage).
            assert!(has(&shown, "Gesamtes Gedächtnis löschen") && !has(&shown, "Speicher"), "{shown:?}");
        }
    }
    a.ui.dark = Some(false);
}

#[test]
fn memories_are_kept_changed_deleted_with_undo_and_deleted_all_after_asking() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = remembering("memory-page-acts");
    // Kept from review: used from now on.
    click_named(&ctx, &mut a, &format!("{BANK}: Keep"));
    assert!(listed(&mut a, "toReview").is_empty() && listed(&mut a, "kept").contains(&BANK.to_string()));
    // Deleted at once, said with Undo, which puts it back.
    click_named(&ctx, &mut a, &format!("{SHIPS}: Delete"));
    assert!(!listed(&mut a, "kept").contains(&SHIPS.to_string()), "deleted");
    assert!(a.session.notices.last().is_some_and(|n| n.text == "Memory deleted") && a.ui.toast_undo.is_some(), "said, with Undo");
    a.run("edit.undo", json!({}));
    assert!(listed(&mut a, "kept").contains(&SHIPS.to_string()), "put back");
    frame(&ctx, &mut a, vec![]);
    // Changed in its form.
    click_named(&ctx, &mut a, &format!("{SHIPS}: Change…"));
    match a.ui.dialog.as_mut() {
        Some(Dialog::Memory(f)) if f.text == SHIPS => f.text = "Ships on Tuesdays and Fridays".into(),
        other => panic!("its form opens: {:?}", other.is_some()),
    }
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "saved and closed");
    assert!(listed(&mut a, "kept").contains(&"Ships on Tuesdays and Fridays".to_string()));
    // What MailCraft's AI wrote, undone from Recent changes.
    click_named(&ctx, &mut a, &format!("Remembered “{ZOE}”: Undo"));
    assert!(!listed(&mut a, "kept").contains(&ZOE.to_string()), "undone");
    // Delete all memory asks first.
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Delete all…");
    assert!(matches!(a.ui.dialog, Some(Dialog::ClearMemory)), "asked first");
    assert!(!listed(&mut a, "kept").is_empty(), "nothing deleted yet");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Delete all");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none() && listed(&mut a, "kept").is_empty(), "everything deleted");
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Nothing remembered yet"), "said plainly");
}

/// The model answers the question chat `chat` waits on with `text`, calling `tools`.
fn answers(a: &mut MailApp, chat: &str, text: &str, tools: &[(&str, Value)]) {
    let id = a.session.ai.assistant.asking(chat).expect("the chat waits on its model");
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let answer = AiAnswer { text: text.into(), calls, ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
}

#[test]
fn a_memory_written_in_a_chat_is_undone_from_its_card() {
    let (mut a, _) = app("memory-chat-card");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Remember that we ship on Tuesdays"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(&mut a, &chat, "", &[("remember", json!({"text": SHIPS, "kind": "business"}))]);
    let size = crate::tests::windows::layout::SIZE.with(std::cell::Cell::get);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let shown = drawn_strings(&ctx, &mut a, size);
    assert!(has(&shown, "Remembered") && has(&shown, &format!("Remembered “{SHIPS}”")), "its card: {shown:?}");
    click_named(&ctx, &mut a, "Undo");
    assert!(listed(&mut a, "kept").is_empty(), "undone");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, size), "Undone"), "its card says so");
    assert!(named(&ctx, &mut a, size).iter().all(|n| n.label.as_deref() != Some("Undo")), "nothing left to undo");
}

/// MailCraft opened again, a chat's card still has Undo for the memory it wrote, before any
/// question is asked or AI settings opened.
#[test]
fn a_memory_card_has_undo_after_mailcraft_opens_again() {
    let (mut a, _) = app("memory-chat-card-again");
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Remember that we ship on Tuesdays"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(&mut a, &chat, "", &[("remember", json!({"text": SHIPS, "kind": "business"}))]);
    answers(&mut a, &chat, "Done.", &[]);
    // Kept as the jobs are taken.
    a.session.take_jobs();
    let store = a.session.store.clone().expect("a store");
    store.flush_docs();
    let prefs = a.session.prefs.clone();
    let mut again = Session::open(Some(store), Clock::new(crate::tests::NOW, 0));
    again.prefs = prefs;
    let mut b = MailApp::new(again, Box::new(NullBackend), Box::new(NullServices(crate::tests::NOW)));
    b.ui.assistant.chat = Some(chat);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let size = crate::tests::windows::layout::SIZE.with(std::cell::Cell::get);
    for _ in 0..3 {
        frame(&ctx, &mut b, vec![]);
    }
    // The reply's steps, unfolded.
    click_named(&ctx, &mut b, "Worked for 0 s · 1 step · Local");
    let shown = |b: &mut MailApp| has(&drawn_strings(&ctx, b, size), &format!("Remembered “{SHIPS}”"));
    // Unfolding takes a few passes.
    assert!((0..5).any(|_| shown(&mut b)), "its card is shown");
    click_named(&ctx, &mut b, "Undo");
    assert!(listed(&mut b, "kept").is_empty(), "undone from its card");
}
