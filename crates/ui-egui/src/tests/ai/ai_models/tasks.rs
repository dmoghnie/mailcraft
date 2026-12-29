//! AI settings › Tasks: the model for scripts and the browser (fork issue 230), a row among the
//! models per task: the chat's own model until one is chosen, then the one chosen. Light, dark
//! and German.

use super::*;

/// The Tasks page drawn in `lang`, dark or not.
fn drawn_in(ctx: &egui::Context, a: &mut MailApp, lang: &str, dark: bool) -> Vec<String> {
    a.ui.dark = Some(dark);
    a.ui.language = lang.into();
    frame(ctx, a, vec![]);
    let t = drawn_strings(ctx, a, TALL);
    a.ui.language = "en".into();
    a.ui.dark = Some(false);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    t
}

#[test]
fn the_model_for_scripts_and_the_browser_is_a_row_of_its_own() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-scripting", "tasks");
    a.run("ai.saveProfile", json!({"name": "Small", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    // One model: there's nothing to choose between.
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "Model for scripts and the browser"));
    a.run("ai.saveProfile", json!({"name": "Strong", "api": "openAi", "url": "https://models.example/v1", "model": "strong", "scripts": true}));
    let about =
        "Scripts and work in a browser: from a chat's first such step, this model takes the reply's next ones. None chosen, the chat's own model";
    for (lang, dark, row, none) in [
        ("en", false, "Model for scripts and the browser", "The chat's own model"),
        ("en", true, "Model for scripts and the browser", "The chat's own model"),
        ("de", false, "Modell für Skripte und den Browser", "Das eigene Modell des Chats"),
    ] {
        let t = drawn_in(&ctx, &mut a, lang, dark);
        assert!(has(&t, row) && has(&t, none), "{lang} dark={dark}: {t:?}");
        assert_eq!(lang == "en", has(&t, about), "{lang}: what it's for, in its language: {t:?}");
    }
    // Chosen, the row names it.
    a.run("ai.use", json!({"task": "scripting", "profile": "p2"}));
    assert_eq!(a.session.prefs.ai.uses.get(&mailcraft_engine::AiTask::Scripting).map(String::as_str), Some("p2"));
    let t = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&t, "Model for scripts and the browser") && !has(&t, "The chat's own model"), "{t:?}");
    // Its box is the row's, to a screen reader, and opens the models to choose from.
    let rows = named(&ctx, &mut a, TALL);
    assert!(rows.iter().any(|n| n.name().is_some_and(|l| l.contains("Strong"))), "{:?}", rows.iter().filter_map(Named::name).collect::<Vec<_>>());
}
