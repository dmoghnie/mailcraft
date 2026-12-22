//! UI tests (fork issue 186): AI settings › Automations › Open loops, where the hold on the AI's
//! messages and reading an account's mail for commitments are set, in light, dark and German,
//! nothing cut or over other text. (What its controls run: `panes/backstage/tests.rs`.)

use super::*;
use crate::backstage::{AiSection, Backstage, Page};

#[test]
fn the_open_loops_settings_read_in_dark_and_in_german() {
    let size = egui::vec2(1280.0, 2400.0);
    for (dark, lang) in [(false, ""), (true, ""), (false, "de")] {
        let _sized = crate::tests::windows::layout::Dressed::new(size, lang);
        let (mut a, _) = app(&format!("settings-open-loops-{dark}-{lang}"));
        a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:9999/v1", "model": "local"}));
        a.ui.dark = Some(dark);
        let ctx = egui::Context::default();
        a.ui.backstage = Some(Backstage::new(Page::Ai(AiSection::Automations)));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let email = a.session.account("sample").map(|x| x.config.email.clone()).unwrap_or_default();
        let (title, hold, find, ask) = if lang == "de" {
            ("Offene Vorgänge", "Nachrichten vor dem Senden zurückhalten", format!("Zusagen in E-Mails finden: {email}"), "Vor jeder Nachricht der KI fragen")
        } else {
            ("Open loops", "Hold messages before they go", format!("Find commitments in mail: {email}"), "Ask before every message the AI sends")
        };
        let out = sized_frame(&ctx, &mut a, size, vec![]);
        let texts: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
        for said in [title, hold, find.as_str(), ask] {
            assert!(has(&texts, said), "{dark} {lang}: {said}: {texts:?}");
        }
        if lang == "de" {
            assert!(!has(&texts, "Hold messages before they go") && !has(&texts, "Find commitments in mail"), "{texts:?}");
        }
        let ours = [hold, find.as_str(), ask];
        let bad: Vec<String> = windows::layout::findings(&out.shapes).into_iter().filter(|f| ours.iter().any(|o| f.contains(o))).collect();
        assert!(bad.is_empty(), "{dark} {lang}: {bad:?}");
    }
}
