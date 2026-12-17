//! The model's plan in the pane: above the reply that wrote it, changing as the model updates
//! it, each item's state shown and told a screen reader. Light, dark and German.

use super::*;

/// The model answers chat `chat`'s question with a plan of three steps in `states`, and a find.
fn plans(a: &mut MailApp, chat: &str, states: [&str; 3]) {
    let steps = ["Find the invoices", "Sum them up", "File them in Receipts"];
    let items: Vec<serde_json::Value> = steps.iter().zip(states).map(|(text, state)| json!({"text": text, "state": state})).collect();
    answers(a, chat, "", &[("update_plan", json!({"items": items})), ("find_messages", json!({"query": "invoice"}))]);
}

#[test]
fn the_plan_shows_above_its_reply_as_it_changes_in_light_dark_and_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de"), (true, "de")] {
        let (mut a, ctx) = ready(&format!("assistant-plan-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        let _dressed = windows::layout::Dressed::new(egui::vec2(1280.0, 1000.0), lang);
        a.run("assistant.pane", json!({"on": true}));
        a.run("assistant.send", json!({"text": "Sort out this week's invoices"}));
        let chat = a.ui.assistant.chat.clone().expect("a chat begun");
        plans(&mut a, &chat, ["in_progress", "pending", "pending"]);
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        let (plan, of) = if lang == "de" { ("Plan", "0 von 3 erledigt") } else { ("Plan", "0 of 3 done") };
        let t = texts(&ctx, &mut a);
        for line in [plan, of, "Find the invoices", "Sum them up", "File them in Receipts"] {
            assert!(has(&t, line), "{lang} dark {dark}: {line}: {t:?}");
        }
        // Over the reply it heads: before the trail of its steps.
        let at = |t: &[String], s: &str| t.iter().position(|x| x.contains(s));
        // The trail's line ends with its model's name.
        assert!(at(&t, of) < at(&t, " · Local"), "{lang}: the plan over the trail: {t:?}");
        // The step in progress in the text's colour; one not started too, and said how far
        // each has come to a screen reader.
        assert_eq!(painted(&ctx, &mut a, "Find the invoices"), Some(a.ui.tokens.text), "{lang} dark {dark}");
        let size = windows::layout::SIZE.with(std::cell::Cell::get);
        let told: Vec<String> = named(&ctx, &mut a, size).iter().filter_map(|n| n.name().map(str::to_string)).collect();
        let (doing, not_yet) = if lang == "de" { ("In Bearbeitung", "Nicht begonnen") } else { ("In progress", "Not started") };
        assert!(told.iter().any(|l| l == &format!("{doing}: Find the invoices")), "{told:?}");
        assert!(told.iter().any(|l| l == &format!("{not_yet}: Sum them up")), "{told:?}");
        // Updated: shown as it is now, the steps done dim.
        plans(&mut a, &chat, ["done", "done", "in_progress"]);
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        let t = texts(&ctx, &mut a);
        let of = if lang == "de" { "2 von 3 erledigt" } else { "2 of 3 done" };
        let was = if lang == "de" { "0 von 3 erledigt" } else { "0 of 3 done" };
        assert!(has(&t, of) && !t.iter().any(|x| x == was), "{lang}: one plan, as it is now: {t:?}");
        assert_eq!(painted(&ctx, &mut a, "Sum them up"), Some(a.ui.tokens.dim), "{lang} dark {dark}: done, dim");
        let card = if lang == "de" { "Plan aktualisiert" } else { "Updated the plan" };
        assert!(has(&t, card), "the step's card: {t:?}");
        // The plan's own text: what's cut elsewhere in the pane (the box's hint in German) isn't its.
        let ours = ["Plan", of, "Find the invoices", "Sum them up", "File them in Receipts"];
        let findings: Vec<String> =
            super::chat::layout_findings(&ctx, &mut a).into_iter().filter(|f| ours.iter().any(|o| f.contains(&format!("\"{o}")))).collect();
        assert!(findings.is_empty(), "{lang} dark {dark}: the plan reads well: {findings:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
