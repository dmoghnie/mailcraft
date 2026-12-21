//! AI settings' standing instructions, spending report and replies step by step: the
//! instructions read when the card is first drawn and kept as a box is left; what was used by
//! model and feature; and each reply's steps on the Record page.

use super::*;

/// A model on this computer, which the sample's mail may go to.
fn local_model(a: &mut MailApp) {
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "llama3.2"}));
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
}

/// The card reads the instructions; one for every account, and the sample's, are shown.
#[test]
fn standing_instructions_are_shown_on_the_assistant_page() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-standing", "assistant");
    a.session.run("ai.setInstructions", &json!({"text": "Sign as Sam."})).unwrap();
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["Standing instructions", "For every account", "Sign as Sam."] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
}

/// What a question used shows by model and by what it was for, with what came from a cache.
#[test]
fn spending_is_shown_by_model_and_feature() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-spending-report", "spending");
    local_model(&mut a);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Nothing used yet."), "{texts:?}");
    a.run("ai.test", json!({"profile": a.session.prefs.ai.profiles[0].id}));
    let id = waiting(&a);
    let answer =
        AiAnswer { text: "OK".into(), input_tokens: Some(1200), output_tokens: Some(3), cache_read_tokens: Some(1000), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["What was used", "By model", "By what it was for", "Other", "Tokens: 1,203", "From the server's cache: 1,000", "By day"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
    // The range is one of three choices: segments, as the interface has them, and choosing one
    // shows it.
    let year = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::RadioButton && n.label.as_deref() == Some("Last 13 months"))
        .and_then(|n| n.centre())
        .expect("the ranges as segments");
    crate::tests::click(&ctx, &mut a, year);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "By month") && !has(&texts, "By day"), "{texts:?}");
}

/// A reply of the assistant is shown on the Record page with its steps.
#[test]
fn replies_are_shown_step_by_step_on_the_record_page() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-record-steps", "record");
    local_model(&mut a);
    a.session.run("assistant.send", &json!({"text": "Hello"})).unwrap();
    let id = waiting(&a);
    let answer = AiAnswer { text: "Hi.".into(), input_tokens: Some(50), output_tokens: Some(5), millis: Some(1_200), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["How the replies went", "Steps: 1"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
}

/// The Record page names each account a question's mail came from by its address, also when a
/// chat held several (the record keeps their ids between commas: they were shown as "a1, a5"),
/// and a page read in a Chrome tab by its site alone, with no empty name before it (" · at …").
#[test]
fn the_record_names_every_account_and_leaves_out_what_a_record_hasnt() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-record-names", "record");
    local_model(&mut a);
    let asked = |purpose: &str, profile: &str, model: &str, server: &str, account: Option<&str>| mailcraft_engine::AiLogEntry {
        at: NOW,
        purpose: purpose.into(),
        profile: profile.into(),
        server: server.into(),
        model: model.into(),
        account: account.map(str::to_string),
        sent: 2048,
        received: 512,
        outcome: "answered".into(),
    };
    a.session.ai.log.push_back((1, asked("assistant", "Local", "llama3.2", "localhost:11434", Some("sample, gone"))));
    a.session.ai.log.push_back((2, asked("chrome tab", "", "", "pages.example", None)));
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    let lines: Vec<&str> = texts.iter().flat_map(|t| t.lines()).collect();
    assert!(lines.contains(&"Mail of riley@studio.example, gone"), "every account, by its address: {lines:?}");
    assert!(lines.contains(&"pages.example"), "the site alone: {lines:?}");
    assert!(!lines.iter().any(|l| l.trim_start().starts_with('·') || l.contains(" at pages.example")), "{lines:?}");
}
