//! UI tests (fork issue 191): once a reply is no longer going, the chat names the one thing to
//! do by what failed. **Retry answer** says which model is asked and that what was changed
//! stays, and the answer stopped as it came can be got back; a model past its budget names the
//! cap and the model it may go to; a send whose outcome isn't known is checked before anything
//! else is offered. Light, dark and German.

use super::*;
use mailcraft_engine::loops::{CreatedBy, LoopItem, LoopState, send_unsettled};

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1000.0);

/// A chat begun in the pane, its answer stopped as "So far" came: its id.
fn stopped(a: &mut MailApp) -> String {
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    let q = a.session.ai.assistant.asking(&chat).expect("asked");
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id: q, text: "So far".into(), thinking: String::new() } });
    a.run("assistant.stop", json!({"chat": chat}));
    chat
}

/// A stopped answer is asked for again by name, the line over the button saying which model is
/// asked and that what the reply changed stays; the answer stopped as it came isn't lost: once
/// the new one has come, the arrows over it go back to it.
#[test]
fn a_stopped_answer_is_retried_by_name_and_can_be_got_back() {
    let (mut a, ctx) = ready("assistant-recover-retry");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let chat = stopped(&mut a);
    let t = texts(&ctx, &mut a);
    for said in ["So far", "Stopped", "Retry answer", "Asks Local (small at localhost:11434) again. What this reply already changed stays as it is"] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    assert!(!has(&t, "Try again") && !has(&t, "Run automation again") && !has(&t, "Check sending status"), "one thing, by what failed: {t:?}");
    click_named(&ctx, &mut a, "Retry answer");
    answers(&mut a, &chat, "Two messages came.", &[]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Two messages came.") && !has(&t, "So far") && !has(&t, "Retry answer"), "the new answer in its place: {t:?}");
    click_named(&ctx, &mut a, "Previous version");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "So far") && has(&t, "Stopped") && !has(&t, "Two messages came."), "got back: {t:?}");
}

/// A chat whose model has used its budget names the cap, the model it may go to instead and
/// where its limits are changed; gone to the other model, the chat asks that one.
#[test]
fn a_budget_stop_names_the_cap_and_the_model_it_may_go_to() {
    let (mut a, _) = app("assistant-recover-budget");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    let small = json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "budget": 100});
    let small = a.session.run("ai.saveProfile", &small).unwrap()["id"].as_str().unwrap().to_string();
    let big = json!({"name": "Big", "api": "openAi", "url": "http://localhost:11434/v1", "model": "big"});
    let big = a.session.run("ai.saveProfile", &big).unwrap()["id"].as_str().unwrap().to_string();
    let falls =
        json!({"id": small, "name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "budget": 100, "fallback": big});
    a.session.run("ai.saveProfile", &falls).unwrap();
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?", "profile": small}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let q = a.session.ai.assistant.asking(&chat).expect("asked");
    let answer = AiAnswer { text: "Two messages.".into(), input_tokens: Some(150), output_tokens: Some(0), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: Some(answer), error: None } });
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    for said in ["Small has used its 100 tokens for this month", "Ask Big instead", "Change its limits"] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    assert!(!has(&t, "Retry answer"), "its model can't be asked: {t:?}");
    click_named(&ctx, &mut a, "Ask Big instead");
    assert_eq!(a.session.ai.assistant.chat(&chat).and_then(|c| c.profile.clone()), Some(big), "the chat asks the other model now");
    let t = texts(&ctx, &mut a);
    assert!(!has(&t, "Small has used its"), "nothing stops it now: {t:?}");
}

/// A send whose outcome isn't known comes first: the chat offers to check its sending status,
/// and the person's word, and nothing else, until it's settled.
#[test]
fn an_unsettled_send_is_checked_before_the_answer_is_asked_again() {
    let (mut a, ctx) = ready("assistant-recover-unsettled");
    let _sized = windows::layout::Dressed::new(SIZE, "");
    let chat = stopped(&mut a);
    let new = LoopItem::new(
        "l0000000001".into(),
        "Get the storyboard signed off",
        "sample",
        "me@sample.example",
        CreatedBy::Chat { id: chat.clone() },
        NOW - 3_600,
    );
    let unsettled = LoopItem { state: LoopState::Escalated { why: "not known whether its message went: look in Sent".into() }, ..new };
    assert!(send_unsettled(&unsettled), "as the engine says it");
    a.session.loop_keep_for_tests(unsettled).unwrap();
    let t = texts(&ctx, &mut a);
    for said in ["Check sending status", "It went", "It didn't go", "It isn't known whether its message went"] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    assert!(!has(&t, "Retry answer"), "nothing else is offered first: {t:?}");
    // Looked for: no copy in Sent Items, said; the person's word settles it.
    click_named(&ctx, &mut a, "Check sending status");
    let said: Vec<String> = a.session.notices.iter().map(|n| n.text.clone()).collect();
    assert!(said.iter().any(|n| n.starts_with("No copy of it is in Sent Items")), "{said:?}");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "It went");
    let l = a.session.loop_items().first().cloned().expect("the loop");
    assert_eq!(l.state, LoopState::Sent, "settled by the person's word");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Retry answer") && !has(&t, "Check sending status"), "then the answer may be asked again: {t:?}");
}

/// Light, dark and German: what stands and the button are drawn, in German in German, nothing
/// cut or over other text.
#[test]
fn where_a_stopped_chat_stands_reads_in_dark_and_in_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        let (mut a, ctx) = ready(&format!("assistant-recover-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        let _dressed = windows::layout::Dressed::new(SIZE, lang);
        stopped(&mut a);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let t = texts(&ctx, &mut a);
        let said = if lang == "de" { ["Antwort erneut anfordern", "Fragt Local"] } else { ["Retry answer", "Asks Local"] };
        for line in said {
            assert!(has(&t, line), "{lang} dark {dark}: {line}: {t:?}");
        }
        if lang == "de" {
            assert!(!has(&t, "Retry answer") && !has(&t, "Asks Local"), "{t:?}");
        }
        let findings: Vec<String> =
            super::super::chat::layout_findings(&ctx, &mut a).into_iter().filter(|f| said.iter().any(|o| f.contains(o))).collect();
        assert!(findings.is_empty(), "{lang} dark {dark}: {findings:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
