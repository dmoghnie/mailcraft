//! What a model's server said it takes in, in its dialog (fork issue 146): under the context
//! box, a number typed past it said so, and nothing of it once another model is typed.

use super::*;
use mailcraft_engine::model::ModelLimits;

/// The dialog of profile `id` as saved, drawn.
fn opened(ctx: &egui::Context, a: &mut MailApp, id: &str) {
    let p = a.session.prefs.ai.profile(id).unwrap().clone();
    a.ui.dialog = Some(Dialog::AiModel(Box::new(crate::dialogs::AiModelForm::of(&p))));
    frame(ctx, a, vec![]);
}

#[test]
fn what_the_server_said_is_shown_under_the_context() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-limits", "models");
    a.run("ai.saveProfile", json!({"name": "Local", "api": "ollama", "url": "http://localhost:11434", "model": "qwen4"}));
    let p = a.session.prefs.ai.profiles[0].clone();
    let said = |a: &mut MailApp, limits: Option<ModelLimits>, error: Option<&str>| {
        let done = AiDone::Limits { profile: p.id.clone(), endpoint: p.endpoint.clone(), limits, error: error.map(str::to_string) };
        a.session.apply(MailEvent::Ai { done });
    };
    said(&mut a, None, Some("connection refused"));
    opened(&ctx, &mut a, &p.id);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Its server couldn't say what the model takes in: connection refused"));
    said(&mut a, Some(ModelLimits { trained: None, server: Some(8_192), fixed: false }), None);
    opened(&ctx, &mut a, &p.id);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "The model's own setting is 8192 tokens."));
    said(&mut a, Some(ModelLimits { trained: Some(1_048_576), server: Some(65_536), fixed: false }), None);
    opened(&ctx, &mut a, &p.id);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "The model takes in up to 1048576 tokens; its own setting is 65536."));
    said(&mut a, Some(ModelLimits { trained: Some(262_144), server: Some(40_960), fixed: true }), None);
    opened(&ctx, &mut a, &p.id);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Its server takes in 40960 tokens at once, as it was started: MailCraft sends no more."), "{texts:?}");
    assert!(texts.iter().any(|t| t == "40960"), "the box's hint, alone: what's used when it's empty: {texts:?}");
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the dialog: {:?}", a.ui.dialog) };
    f.context = "100000".into();
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "More than its server takes in: MailCraft uses 40960."));
    // Another model typed: what was said is of the one before.
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the dialog: {:?}", a.ui.dialog) };
    f.model = "gemma4".into();
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(!texts.iter().any(|t| t.contains("Its server takes in") || t.contains("More than its server")), "{texts:?}");
}
