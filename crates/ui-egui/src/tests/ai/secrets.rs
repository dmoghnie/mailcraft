//! AI settings › Assistant › Secrets in the window (issue #225): each secret by its name and
//! the hosts it goes to, never its value; a kept script holding a key flagged with a way to move
//! it. Drawn in light, dark and German. And a key about to be said in a chat: not sent, offered
//! to be kept as a secret, and what's said then holding its name alone.

use super::*;
use crate::backstage::{AiSection, Page};

const TALL: egui::Vec2 = egui::vec2(1280.0, 6000.0);
const HOST: &str = "api.postscan.example";
const NOW: i64 = 1_791_979_200;

/// A made-up key: letters and digits, no real one.
fn fake_key(seed: u64) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut x = seed.wrapping_add(11);
    (0..40)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from(ALPHABET[((x >> 33) % ALPHABET.len() as u64) as usize])
        })
        .collect()
}

/// The app with a model on this computer.
fn with_model(name: &str) -> (MailApp, egui::Context) {
    with_model_in(app(name).0)
}

/// App `a` with a model on this computer.
fn with_model_in(mut a: MailApp) -> (MailApp, egui::Context) {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    (a, ctx)
}

#[test]
fn the_secrets_card_lists_names_and_hosts_and_flags_a_script_holding_a_key() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    // A script kept before keys were refused, holding one: in the data folder as MailCraft
    // opens.
    let (a, _) = app("secrets-card");
    let store = a.session.store.clone().expect("a store");
    drop(a);
    let held = fake_key(2);
    let code = format!(r#"http(#{{url: "https://{HOST}/v1", headers: #{{Authorization: "Bearer {held}"}}}}).body"#);
    let script = mailcraft_engine::KeptScript { name: "scans".into(), about: "Looks up scans".into(), code, ..Default::default() };
    mailcraft_engine::store::plugins::Resources::Scripts.save(&store, &[script]).unwrap();
    let session = mailcraft_engine::Session::open(Some(store), mailcraft_engine::model::dates::Clock::new(NOW, 0));
    let a = MailApp::new(session, Box::new(crate::NullBackend), Box::new(crate::NullServices(NOW)));
    let (mut a, ctx) = with_model_in(a);
    let value = fake_key(1);
    a.session.run("ai.secretSave", &json!({"name": "postscan", "hosts": [HOST], "value": value})).unwrap();
    a.session.run("script.list", &json!({})).unwrap();
    a.run("ui.aiSettings", json!({"section": "assistant"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(AiSection::Assistant)));
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let shown = drawn_strings(&ctx, &mut a, TALL);
        let labels =
            [crate::i18n::t("Secrets").to_string(), crate::i18n::t("Add a secret").to_string(), crate::i18n::t("Move to a secret…").to_string()];
        let goes = crate::i18n::tfmt("Goes to {hosts}", &[("hosts", HOST)]);
        let flagged = crate::i18n::tfmt("{script} holds a key", &[("script", "scans")]);
        crate::i18n::set_current(crate::i18n::Lang::EN);
        a.ui.language = "en".into();
        for label in labels.iter().chain([&goes, &flagged]) {
            assert!(has(&shown, label), "{lang} dark={dark}: {label}: {shown:?}");
        }
        assert!(has(&shown, "postscan"), "{lang}: {shown:?}");
        assert!(!shown.iter().any(|s| s.contains(&value) || s.contains(&held)), "no value is ever drawn: {shown:?}");
        if lang == "de" {
            assert!(!has(&shown, "Secrets") && !has(&shown, "Add a secret"), "translated: {shown:?}");
        }
    }
    a.ui.dark = Some(false);
    // Moved from its row: asked for a name and hosts, then the script reads it.
    click_named(&ctx, &mut a, "scans: Move to a secret…");
    match a.ui.dialog.as_mut() {
        Some(Dialog::Secret(f)) => {
            f.name = "scans_key".into();
            f.hosts = HOST.into();
        }
        _ => panic!("its form opens"),
    }
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Move");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "moved and closed");
    assert!(a.session.scripts_holding_keys().is_empty());
    assert!(a.session.prefs.ai.secrets.iter().any(|k| k.name == "scans_key"));
}

#[test]
fn a_key_about_to_be_said_is_offered_to_be_kept_as_a_secret() {
    let (mut a, ctx) = with_model("secrets-pasted");
    let value = fake_key(3);
    let text = format!("The scans API is https://{HOST}/v1, with {{\"api_key\": \"{value}\"}}");
    a.act(crate::Action::Run("assistant.send", json!({"text": text})));
    frame(&ctx, &mut a, vec![]);
    match a.ui.dialog.as_ref() {
        Some(Dialog::Secret(f)) => assert_eq!((f.name.as_str(), f.hosts.as_str()), ("postscan", HOST)),
        _ => panic!("the offer opens"),
    }
    assert!(a.session.ai.assistant.listed().next().is_none(), "nothing said, no chat begun");
    let shown = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    for label in ["Keep it as a secret?", "Keep as a secret", "Send anyway"] {
        assert!(has(&shown, label), "{label}: {shown:?}");
    }
    assert!(!shown.iter().any(|s| s.contains(&value)), "the key isn't drawn: {shown:?}");
    click_named(&ctx, &mut a, "Keep as a secret");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "kept and closed");
    assert!(a.session.prefs.ai.secrets.iter().any(|k| k.name == "postscan" && k.hosts == [HOST]));
    let chat = a.session.ai.assistant.listed().next().map(|h| h.id.clone()).expect("said, in a new chat");
    let said = a.session.run("assistant.chat", &json!({"chat": chat})).unwrap().to_string();
    assert!(said.contains("secret(\\\"postscan\\\")") && !said.contains(&value), "{said}");
}
