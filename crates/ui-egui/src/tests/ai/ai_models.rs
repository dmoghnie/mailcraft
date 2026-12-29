//! AI settings: a model added from its dialog, its key kept out of the settings and the
//! dialog's `Debug`; an account's mail let go to it; the model tested, its answer and the record
//! shown; and each model's buttons named by the model, to a screen reader.

use super::*;

mod compaction;
mod digest;
mod limits;
mod reports;
mod tasks;
use crate::dialogs::{ScriptForm, ServerForm, SkillForm};
use mailcraft_engine::model::{AiAnswer, AiApi, AiDone, AiEffort, McpDone, McpOAuth, McpTarget, McpTool, Secret};
use mailcraft_engine::{AiReach, AiTest};

const KEY: &str = "sk-ui-test-0123";
const TALL: egui::Vec2 = egui::vec2(1280.0, 8000.0);

fn options(name: &str, section: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ui.aiSettings", json!({"section": section}));
    // The page is laid out over its first frames: clicked once it's still.
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, ctx)
}

/// File links to the standalone page. Commands issued directly to the engine (as scripts
/// issue them) navigate the same rail, and an invalid request leaves its selection alone.
#[test]
fn file_and_script_commands_open_ai_settings() {
    use crate::backstage::{AiSection, Backstage, Page, Section};

    let (mut a, _) = app("ai-settings-navigation");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.ui.backstage = Some(Backstage::new(Page::Options));
    crate::tests::options_part(&mut a, Section::Ai);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "AI settings");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(AiSection::Models)));
    for section in AiSection::ALL {
        a.session.run("ui.aiSettings", &json!({"section": section})).unwrap();
        frame(&ctx, &mut a, vec![]);
        assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(section)));
    }
    assert!(a.session.run("ui.aiSettings", &json!({"section": "missing"})).is_err());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(AiSection::Record)));
}

/// The question waiting now (the test's backend takes each job, and sends nothing).
fn waiting(a: &MailApp) -> u64 {
    (0..64).find(|id| a.session.ai.is_waiting(*id)).expect("a question waits")
}

#[test]
fn a_model_is_added_on_options_its_key_kept_out_of_the_settings() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-add", "models");
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Add a model"));
    assert!(!has(&texts, "Whose mail may go to a model"), "no model yet: no account to let");
    assert!(!has(&texts, "What was sent"), "nor a record");
    click_named(&ctx, &mut a, "Add…");
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    f.name = "Cloud".into();
    f.api = AiApi::Anthropic;
    f.url = "https://models.example/v1".into();
    f.model = "large".into();
    f.key = Secret(KEY.into());
    assert!(!format!("{:?}", a.ui.dialog).contains(KEY), "the dialog's Debug hides the key");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "At a cloud provider: mail you let go to it leaves this computer"), "where it is, said as it's typed");
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let p = &a.session.prefs.ai.profiles;
    assert_eq!(p.len(), 1);
    assert!(p[0].has_key, "a key was given");
    assert!(!serde_json::to_string(&a.session.prefs).unwrap().contains(KEY), "the key isn't in the settings");
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["Cloud", "large at models.example", "Its key is kept in this computer's keychain"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
    // The keychain refused it: said, and no key is counted on.
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.session.apply(MailEvent::Ai { done: AiDone::KeySaved { name: id, error: Some("there's no keychain to keep it in".into()) } });
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Its key couldn't be kept: there's no keychain to keep it in"), "{texts:?}");
    assert!(!a.session.prefs.ai.profiles[0].has_key);
}

/// The dialog's temperature (typed with a comma too) and thinking are kept with the model, shown
/// again when it's changed; one that isn't a number keeps the dialog open, saying why.
#[test]
fn a_models_temperature_and_thinking_are_set_in_its_dialog() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-tuning", "models");
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Temperature") && has(&texts, "Thinking"), "{texts:?}");
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    (f.name, f.api, f.url, f.model) = ("Local".into(), AiApi::Ollama, "http://localhost:11434".into(), "qwen3".into());
    f.temperature = "warm".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("still open: {:?}", a.ui.dialog) };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("temperature")), "{:?}", f.error);
    f.temperature = "0,7".into();
    f.effort = Some(AiEffort::High);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let p = &a.session.prefs.ai.profiles[0];
    assert_eq!((p.temperature, p.effort), (Some(70), Some(AiEffort::High)));
    let again = crate::dialogs::AiModelForm::of(p);
    assert_eq!((again.temperature.as_str(), again.effort), ("0.7", Some(AiEffort::High)));
}

/// A model's budgets, for a month and for a day, are set in its dialog, and Options › AI says
/// what it used of each, and when it has used them.
#[test]
fn a_models_budgets_are_set_and_their_use_shown() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-budget", "models");
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    (f.name, f.api, f.url, f.model) = ("Local".into(), AiApi::Ollama, "http://localhost:11434".into(), "qwen3".into());
    (f.budget, f.daily) = ("1000".into(), "500".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    assert_eq!((a.session.prefs.ai.profiles[0].budget, a.session.prefs.ai.profiles[0].daily), (Some(1000), Some(500)));
    a.run("ui.aiSettings", json!({"section": "spending"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["0 of 1,000 tokens used this month", "0 of 500 tokens used today"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.test", json!({"profile": a.session.prefs.ai.profiles[0].id}));
    let id = waiting(&a);
    let answer = AiAnswer { text: "Hello".into(), input_tokens: Some(1200), output_tokens: Some(0), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in [
        "It has used its 1,000 tokens this month: questions go to the model it falls back to",
        "It has used its 500 tokens for today: questions go to the model it falls back to",
    ] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
}

/// A model's prices and spending limits are set in its dialog (a comma for the point too, and
/// one that isn't an amount refused, saying why), shown again when it's changed; Options › AI
/// says what it spent of each, and when it has spent one.
#[test]
fn a_models_prices_and_spending_limits_are_set_and_what_it_spent_shown() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-spending", "models");
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in [
        "Price of a million tokens read",
        "Price of a million tokens written",
        "Price of a million tokens read from the cache",
        "Price of a million tokens written to the cache",
        "Cost a reply, at most",
    ] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    (f.name, f.api, f.url, f.model) = ("Local".into(), AiApi::Ollama, "http://localhost:11434".into(), "qwen3".into());
    (f.price_read, f.price_written) = ("2,5".into(), "lots".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("still open: {:?}", a.ui.dialog) };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("prices")), "{:?}", f.error);
    (f.price_written, f.price_cache_read) = ("10".into(), "0,25".into());
    (f.spend_month, f.spend_day, f.spend_reply) = ("0.01".into(), "0.002".into(), "0.5".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let p = &a.session.prefs.ai.profiles[0];
    let set = (p.prices.map(|x| (x.read, x.written, x.cache_read, x.cache_written)), p.spend_month, p.spend_day, p.spend_reply);
    assert_eq!(set, (Some((2_500_000, 10_000_000, Some(250_000), None)), Some(10_000), Some(2_000), Some(500_000)));
    let again = crate::dialogs::AiModelForm::of(p);
    assert_eq!((again.price_read.as_str(), again.price_written.as_str(), again.spend_day.as_str()), ("2.50", "10.00", "0.002"));
    assert_eq!((again.price_cache_read.as_str(), again.price_cache_written.as_str()), ("0.25", ""), "a cache's price left empty is the price read");
    a.run("ui.aiSettings", json!({"section": "spending"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["0.00 of 0.01 spent this month", "0.00 of 0.002 spent today"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.test", json!({"profile": a.session.prefs.ai.profiles[0].id}));
    let id = waiting(&a);
    let answer = AiAnswer { text: "Hello".into(), input_tokens: Some(1000), output_tokens: Some(0), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["0.0025 of 0.01 spent this month", "It has spent its 0.002 for today: questions go to the model it falls back to"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
}

/// Tokens read from a provider's cache count less against a budget where they cost less, so
/// the month's cache reads are said for themselves, not as a part of the tokens used, which
/// they may be more than.
#[test]
fn a_months_cache_reads_are_said_beside_the_tokens_used() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-cached", "models");
    let prices = json!({"read": 2_500_000, "written": 10_000_000, "cacheRead": 250_000});
    a.run(
        "ai.saveProfile",
        json!({"name": "Local", "api": "ollama", "url": "http://localhost:11434", "model": "qwen3", "budget": 100_000, "prices": prices}),
    );
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.test", json!({"profile": a.session.prefs.ai.profiles[0].id}));
    let id = waiting(&a);
    let answer =
        AiAnswer { text: "Hello".into(), input_tokens: Some(1000), cache_read_tokens: Some(800), output_tokens: Some(0), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    a.run("ui.aiSettings", json!({"section": "spending"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    // 200 read past the cache, and 800 from it at a tenth of the price read.
    for line in ["280 of 100,000 tokens used this month", "800 tokens read from the provider's cache this month, 0 written to it"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
}

#[test]
fn an_account_is_let_a_model_tested_and_the_record_shown() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-test", "accounts");
    a.run("ai.saveProfile", json!({"name": "Ollama", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("ai.saveProfile", json!({"name": "Cloud", "api": "anthropic", "url": "https://models.example/v1", "model": "large"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    // Each account's choice, and each model's buttons, named by their row.
    click_named(&ctx, &mut a, "riley@studio.example: Local models");
    assert_eq!(a.session.prefs.ai.accounts.get("sample"), Some(&AiReach::Local));
    click_named(&ctx, &mut a, "riley@studio.example: Off");
    assert!(a.session.prefs.ai.accounts.is_empty(), "off again");
    a.run("ui.aiSettings", json!({"section": "models"}));
    click_named(&ctx, &mut a, "Ollama: Test");
    assert_eq!(a.session.ai.tests.get("p1"), Some(&AiTest::Asking));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Testing…"));
    a.run("ui.aiSettings", json!({"section": "record"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for line in ["What was sent", "Waiting", "Ollama · small at localhost:11434"] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }
    a.run("ui.aiSettings", json!({"section": "models"}));
    let disabled = named(&ctx, &mut a, TALL).into_iter().any(|n| n.label.as_deref() == Some("Ollama: Test") && n.disabled);
    assert!(disabled, "a model being tested isn't tested again");
    let answer = AiAnswer { text: "OK".into(), ..Default::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: waiting(&a), answer: Some(answer), error: None } });
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "It answered: OK"));
    a.run("ui.aiSettings", json!({"section": "record"}));
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Answered"));
    a.run("ui.aiSettings", json!({"section": "tasks"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    // Which model does each kind of work, with two to choose from.
    assert!(has(&texts, "Model for questions") && has(&texts, "Model for quick decisions"));
    // Changed: the dialog holds the profile, never a key.
    a.run("ui.aiSettings", json!({"section": "models"}));
    click_named(&ctx, &mut a, "Cloud: Change…");
    let Some(Dialog::AiModel(f)) = &a.ui.dialog else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    assert_eq!((f.id.as_deref(), f.model.as_str(), f.key.0.as_str()), (Some("p2"), "large", ""));
    a.ui.dialog = None;
    click_named(&ctx, &mut a, "Cloud: Remove");
    let left: Vec<&str> = a.session.prefs.ai.profiles.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(left, ["Ollama"]);
}

/// AI settings: search by meaning's model, none at first, chosen; how far the mail is
/// embedded, and why it stopped.
#[test]
fn search_by_meanings_model_is_chosen_and_its_progress_shown_on_options() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-meaning", "tasks");
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Embed", "api": "ollama", "url": "http://localhost:11434", "model": "nomic-embed-text"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Model for search by meaning") && has(&texts, "None"), "{texts:?}");
    a.run("ai.use", json!({"task": "meaning", "profile": "p1"}));
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Embed"), "chosen for it: {texts:?}");
    let pass = (0..64).find(|_| a.session.meaning_progress("sample").is_some_and(|p| p.running));
    assert!(pass.is_some(), "a pass began");
    // The test's backend sends nothing on: its reports come from here, to whichever id it has.
    for id in 0..64 {
        let done = AiDone::Meaning { id, account: "sample".into(), embedded: 10, total: 40, sent: 300, finished: false, error: None };
        a.session.apply(MailEvent::Ai { done });
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(texts.iter().any(|t| t.contains("10 of 40 messages ready for search by meaning")), "{texts:?}");
    // One message in all: said as one.
    for id in 0..64 {
        let done = AiDone::Meaning { id, account: "sample".into(), embedded: 0, total: 1, sent: 0, finished: false, error: None };
        a.session.apply(MailEvent::Ai { done });
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(texts.iter().any(|t| t.ends_with("0 of 1 message ready for search by meaning")), "{texts:?}");
    for id in 0..64 {
        let done = AiDone::Meaning {
            id,
            account: "sample".into(),
            embedded: 10,
            total: 40,
            sent: 0,
            finished: true,
            error: Some("no such model or address".into()),
        };
        a.session.apply(MailEvent::Ai { done });
    }
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(texts.iter().any(|t| t.contains("Search by meaning stopped: no such model or address")), "{texts:?}");
}

/// AI settings says how long chats are kept: always at first, as the setting says after.
#[test]
fn how_long_chats_are_kept_is_shown_on_options() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-keep-chats", "assistant");
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Keep chats") && !has(&texts, "For 30 days"), "{texts:?}");
    a.run("ai.keepChats", json!({"days": 30}));
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "For 30 days"));
    assert_eq!(a.session.prefs.ai.chats_days, 30);
    // A day, as the command takes it: said as one.
    a.run("ai.keepChats", json!({"days": 1}));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(texts.iter().any(|t| t == "For 1 day") && !has(&texts, "For 1 days"), "{texts:?}");
}

/// AI settings lists the scripts MailCraft's AI keeps once there's a model: one turned
/// off by its switch, one changed in its dialog (code that doesn't compile refused there), and
/// deleted, each button named by its script.
#[test]
fn saved_script_settings_can_filter_from_an_older_page() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("script-library-pages", "assistant");
    a.run("ai.saveProfile", json!({"name":"Fixture","api":"openAi","url":"http://localhost:11434/v1","model":"local"}));
    for index in 0..24 {
        a.session.run("script.save", &json!({"name":format!("item_{index:02}"),"about":format!("Unique note {index}"),"code":"1"})).unwrap();
    }
    let first = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&first, "item_00"));
    assert!(!has(&first, "item_23"));
    click_named(&ctx, &mut a, "Next");
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "item_23"));
    let field = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.label.as_deref() == Some("Filter"))
        .and_then(|n| n.centre())
        .unwrap();
    crate::tests::click(&ctx, &mut a, field);
    frame(&ctx, &mut a, vec![egui::Event::Text("unique NOTE".into())]);
    let filtered = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&filtered, "item_00"));
    assert!(!has(&filtered, "item_23"));
}

#[test]
fn kept_scripts_are_turned_off_changed_and_deleted_on_options() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-scripts", "assistant");
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "waiting_on_me"), "no model yet: no scripts");
    a.run("ai.saveProfile", json!({"name": "Ollama", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(["Scripts", "waiting_on_me", "today", "tidy"].iter().all(|w| has(&texts, w)), "{texts:?}");
    assert!(texts.iter().any(|text| text.contains("No direct calls recorded")));
    a.session.run("script.run", &json!({"name":"today"})).unwrap();
    assert!(drawn_strings(&ctx, &mut a, TALL).iter().any(|text| text.contains("Direct calls: 1. Last called:")));
    a.session.run("script.run", &json!({"code":"today(#{})"})).unwrap();
    assert!(drawn_strings(&ctx, &mut a, TALL).iter().any(|text| text.contains("Calls from scripts: 1. Last called:")));
    let field = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| {
            matches!(n.role, egui::accesskit::Role::TextInput | egui::accesskit::Role::MultilineTextInput)
                && n.label.as_deref() == Some("Blocked domains for scripts (one per line)")
        })
        .and_then(|n| n.centre())
        .expect("the script host editor");
    crate::tests::click(&ctx, &mut a, field);
    frame(&ctx, &mut a, vec![egui::Event::Text("api.example".into())]);
    click_named(&ctx, &mut a, "Save");
    assert_eq!(a.session.prefs.ai.script_blocked_hosts, ["api.example"]);
    let browser_switch = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::CheckBox && n.label.as_deref() == Some("Allow scripts to use a local browser"))
        .and_then(|n| n.centre())
        .expect("the browser access switch");
    crate::tests::click(&ctx, &mut a, browser_switch);
    assert!(a.session.prefs.ai.active_browser_endpoint().is_some());
    assert!(!crate::tests::named(&ctx, &mut a, TALL).iter().any(|n| n.label.as_deref() == Some("Browser debugging endpoint")));
    click_named(&ctx, &mut a, "Advanced browser settings");
    let address = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.label.as_deref() == Some("Browser debugging endpoint"))
        .and_then(|n| n.centre())
        .expect("the endpoint editor");
    crate::tests::click(&ctx, &mut a, address);
    frame(&ctx, &mut a, vec![crate::tests::key(egui::Key::A, egui::Modifiers::COMMAND)]);
    frame(&ctx, &mut a, vec![egui::Event::Text("[::1]:9333".into())]);
    click_named(&ctx, &mut a, "Save");
    assert_eq!(a.session.prefs.ai.active_browser_endpoint().map(|a| a.to_string()).as_deref(), Some("[::1]:9333"));
    let switch = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::CheckBox && n.label.as_deref() == Some("tidy"))
        .and_then(|n| n.centre())
        .expect("tidy's switch");
    crate::tests::click(&ctx, &mut a, switch);
    let kept = |a: &mut MailApp| a.session.run("script.list", &json!({})).unwrap()["scripts"].as_array().unwrap().clone();
    assert!(kept(&mut a).iter().any(|k| k["name"] == "tidy" && k["off"] == true), "turned off");
    click_named(&ctx, &mut a, "today: Change…");
    let Some(Dialog::Script(f)) = a.ui.dialog.as_mut() else { panic!("the script's dialog: {:?}", a.ui.dialog) };
    assert_eq!(f.was.as_deref(), Some("today"));
    f.name = "the_day".into();
    f.code = "let x = ;".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    let Some(Dialog::Script(f)) = a.ui.dialog.as_mut() else { panic!("kept open: {:?}", a.ui.dialog) };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("compile")), "{:?}", f.error);
    f.code = "find_tasks(#{}).total".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "the_day: Delete");
    let names: Vec<serde_json::Value> = kept(&mut a).iter().map(|k| k["name"].clone()).collect();
    assert_eq!(names, ["waiting_on_me", "waiting_on_them", "person_history", "tidy"]);
    click_named(&ctx, &mut a, "Install reviewer");
    assert!(kept(&mut a).iter().any(|script| script["name"] == "review_saved_script" && script["pinned"] == true));
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "Install reviewer"));
}

/// AI settings lists the skills once there's a model: one turned off by its switch, one
/// changed in its dialog (a name taken refused there), one added, and one deleted, each button
/// named by its skill.
#[test]
fn skills_are_turned_off_changed_added_and_deleted_on_options() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-skills", "assistant");
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "Catch up"), "no model yet: no skills");
    a.run("ai.saveProfile", json!({"name": "Ollama", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(["Skills", "Catch up", "Tidy my Inbox", "Answer what waits on me"].iter().all(|w| has(&texts, w)), "{texts:?}");
    let switch = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::CheckBox && n.label.as_deref() == Some("Tidy my Inbox"))
        .and_then(|n| n.centre())
        .expect("its switch");
    crate::tests::click(&ctx, &mut a, switch);
    let kept = |a: &mut MailApp| a.session.run("skill.list", &json!({})).unwrap()["skills"].as_array().unwrap().clone();
    assert!(kept(&mut a).iter().any(|k| k["name"] == "Tidy my Inbox" && k["off"] == true), "turned off");

    click_named(&ctx, &mut a, "Catch up: Change…");
    let Some(Dialog::Skill(f)) = a.ui.dialog.as_mut() else { panic!("the skill's dialog: {:?}", a.ui.dialog) };
    assert!(f.was.as_deref() == Some("Catch up") && f.reads, "{f:?}");
    f.name = "Tidy my Inbox".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    let Some(Dialog::Skill(f)) = a.ui.dialog.as_mut() else { panic!("kept open: {:?}", a.ui.dialog) };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("kept already")), "{:?}", f.error);
    f.name = "Morning".into();
    f.reads = false;
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);

    let form = SkillForm { name: "Invoices".into(), instructions: "Find this month's invoices.".into(), ..SkillForm::default() };
    a.ui.dialog = Some(Dialog::Skill(Box::new(form)));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Answer what waits on me: Delete");
    let skills = kept(&mut a);
    let names: Vec<&serde_json::Value> = skills.iter().map(|k| &k["name"]).collect();
    assert_eq!(names, ["Morning", "Tidy my Inbox", "Invoices"]);
    assert!(skills[0]["tools"] == "all" && skills[2]["tools"] == "all" && skills[2].get("profile").is_none(), "{skills:?}");
}

/// The script dialog colours its Rhai as it's written, and Try runs the code as it is, with the
/// values given for what it takes: what it printed and its value shown, or why it failed, and
/// nothing saved.
#[test]
fn a_script_is_coloured_and_tried_in_its_dialog() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-try", "assistant");
    let kept = |a: &mut MailApp| a.session.run("script.list", &json!({})).unwrap()["scripts"].clone();
    let before = kept(&mut a);
    let code = "let n = params.days; // given\nprint(\"got \" + n);\nn * 2";
    let form = ScriptForm {
        name: "doubled".into(),
        about: "Twice the days".into(),
        params: "days: how many".into(),
        code: code.into(),
        try_with: "days: 7".into(),
        ..ScriptForm::default()
    };
    a.ui.dialog = Some(Dialog::Script(Box::new(form)));
    frame(&ctx, &mut a, vec![]);
    let out = crate::tests::sized_frame(&ctx, &mut a, TALL, vec![]);
    let job = out
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.job.text == code => Some(t.galley.job.clone()),
            _ => None,
        })
        .expect("the code drawn");
    let colour_of = |word: &str| {
        let at = job.text.find(word).unwrap();
        job.sections.iter().find(|s| s.byte_range.contains(&egui::epaint::text::ByteIndex(at))).map(|s| s.format.color)
    };
    let t = a.ui.tokens;
    assert_eq!(colour_of("let"), Some(t.accent));
    assert_eq!(colour_of("// given"), Some(t.faint));
    assert_eq!(colour_of("\"got \""), Some(t.ok));
    assert_eq!(colour_of("params"), Some(t.text));

    click_named(&ctx, &mut a, "Try");
    let Some(Dialog::Script(f)) = a.ui.dialog.as_mut() else { panic!("still open: {:?}", a.ui.dialog) };
    assert_eq!(f.tried, Some(Ok("got 7\nIts value: 14".to_string())));
    f.code = "let x = ;".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Try");
    let Some(Dialog::Script(f)) = a.ui.dialog.as_ref() else { panic!("still open: {:?}", a.ui.dialog) };
    let why = match &f.tried {
        Some(Err(why)) => why.clone(),
        other => panic!("why it failed: {other:?}"),
    };
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), &why), "said: {why}");
    assert_eq!(kept(&mut a), before, "nothing saved");
}

/// MCP servers, once there's a model: one added from its dialog (a program, its key kept out of
/// the dialog's `Debug` and the settings), its tools counted once listed, turned off by its
/// switch and removed, each button named by its server.
#[test]
fn an_mcp_server_is_added_turned_off_and_removed_on_options() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-mcp", "assistant");
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "MCP servers"), "no model yet: no servers");
    a.run("ai.saveProfile", json!({"name": "Ollama", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Add an MCP server"));
    a.ui.dialog = Some(Dialog::Server(Box::new(ServerForm::new())));
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::Server(f)) = a.ui.dialog.as_mut() else { panic!("the server's dialog: {:?}", a.ui.dialog) };
    (f.name, f.command, f.key_env, f.key) = ("notes".into(), "notes-mcp".into(), "NOTES_KEY".into(), Secret(KEY.into()));
    assert!(!format!("{f:?}").contains(KEY), "the key out of the dialog's Debug");
    assert_eq!((f.sampling, f.ask_person), (mailcraft_engine::McpSampling::Off, true), "no model at first; asking the person on");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Models it may ask while its tools run") && has(&texts, "None"), "{texts:?}");
    if let Some(Dialog::Server(f)) = a.ui.dialog.as_mut() {
        f.sampling = mailcraft_engine::McpSampling::LocalModels;
    }
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let saved = a.session.prefs.ai.mcp.first().expect("added").clone();
    assert!(saved.on && saved.has_key, "{saved:?}");
    assert_eq!((saved.sampling, saved.ask_person), (mailcraft_engine::McpSampling::LocalModels, true), "{saved:?}");
    assert!(matches!(&saved.target, McpTarget::Program { key_env: Some(e), .. } if e == "NOTES_KEY"), "{saved:?}");
    assert!(!serde_json::to_string(&a.session.prefs).unwrap().contains(KEY), "the key out of the settings");
    let tool = McpTool { name: "find_note".into(), read_only: true, ..McpTool::default() };
    a.session.apply(MailEvent::Mcp { done: McpDone::Listed { server: saved.id.clone(), tools: vec![tool], error: None } });
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(["MCP servers", "notes", "A program on this computer: notes-mcp", "Tools: 1"].iter().all(|w| has(&texts, w)), "{texts:?}");
    let switch = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::CheckBox && n.label.as_deref() == Some("notes"))
        .and_then(|n| n.centre())
        .expect("the server's switch");
    crate::tests::click(&ctx, &mut a, switch);
    assert!(!a.session.prefs.ai.mcp[0].on, "turned off");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "notes: Remove");
    assert!(a.session.prefs.ai.mcp.is_empty(), "removed");
}

/// A server on the web has Sign in…: it begins the sign-in, and the row says to finish it in
/// the browser; signed in, it says so and offers to sign in again. A program has none.
#[test]
fn an_mcp_server_on_the_web_is_signed_in_to_on_options() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-mcp-sign-in", "assistant");
    a.run("ai.saveProfile", json!({"name": "Ollama", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("mcpServer.save", json!({"name": "files", "command": "files-mcp"}));
    a.run("mcpServer.save", json!({"name": "notes", "url": "https://mcp.example/mcp"}));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert_eq!(texts.iter().filter(|t| t.as_str() == "Sign in…").count(), 1, "the server on the web alone: {texts:?}");
    assert!(!has(&texts, "Signed in"), "{texts:?}");
    a.session.take_jobs();
    click_named(&ctx, &mut a, "notes: Sign in…");
    let id = a.session.prefs.ai.mcp[1].id.clone();
    assert!(a.session.mcp_tools().get(&id).is_some_and(|k| k.signing), "the sign-in began");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Finish signing in in your browser"));
    let how = McpOAuth { issuer: "https://auth.example".into(), resource: "https://mcp.example/mcp".into(), ..McpOAuth::default() };
    a.session.apply(MailEvent::Mcp { done: McpDone::SignedIn { server: id, oauth: Some(how), error: None } });
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Signed in") && has(&texts, "Sign in again…"), "{texts:?}");
}

/// Fill in for: each server known fills in its name, format and address; one on this computer
/// is said to be, a cloud provider's said to take the mail let go to it away.
#[test]
fn a_known_server_fills_in_the_model() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-known", "models");
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let filled = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::AiModel(f)) => (f.name.clone(), f.api, f.url.clone()),
        other => panic!("the model's dialog: {other:?}"),
    };
    for (name, api, url, local) in [
        ("llama.cpp", AiApi::OpenAi, "http://localhost:8080/v1", true),
        ("Google Gemini", AiApi::OpenAi, "https://generativelanguage.googleapis.com/v1beta/openai", false),
        ("xAI", AiApi::OpenAi, "https://api.x.ai/v1", false),
        ("Mistral", AiApi::OpenAi, "https://api.mistral.ai/v1", false),
        ("OpenRouter", AiApi::OpenAi, "https://openrouter.ai/api/v1", false),
    ] {
        click_named(&ctx, &mut a, name);
        assert_eq!(filled(&a), (name.to_string(), api, url.to_string()));
        frame(&ctx, &mut a, vec![]);
        let texts = drawn_strings(&ctx, &mut a, TALL);
        let said = if local { "On this computer or its network" } else { "At a cloud provider: mail you let go to it leaves this computer" };
        assert!(has(&texts, said), "{name}: {said}");
    }
}

/// Services that keep the notifications shown: each one's title and text.
#[derive(Default, Clone)]
struct Shown(std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>);

impl crate::Services for Shown {
    stub_services!();
    fn notify_about(&mut self, title: &str, body: &str, _opens: Option<mailcraft_engine::model::MessageKey>, _sound: bool) {
        self.0.lock().unwrap().push((title.to_string(), body.to_string()));
    }
}

/// Automations, once there's a model: one added from its dialog and listed with when it runs;
/// run now, its chat shown in MailCraft's AI's pane, and its answer told in a notification as
/// the run ends, once; changed from its dialog as it was saved, and its chat opened again.
#[test]
fn an_automation_is_added_run_now_and_told_of() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-automations", "automations");
    let shown = Shown::default();
    a.services = Box::new(shown.clone());
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "Add an automation"), "no model yet");
    a.session.run("ai.saveProfile", &json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"})).unwrap();
    a.session.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Automations: Add…");
    let Some(Dialog::Automation(f)) = a.ui.dialog.as_mut() else { panic!("the automation's dialog: {:?}", a.ui.dialog) };
    f.name = "Morning digest".into();
    f.job = "A digest of what needs me".into();
    (f.at, f.days) = (7 * 60 + 30, 0x1f);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    let when = format!("At {} on Mon, Tue, Wed, Thu, Fri", crate::dialogs::time_shown(&a.session, 7 * 60 + 30));
    for line in ["Morning digest", when.as_str()] {
        assert!(has(&texts, line), "{line}: {texts:?}");
    }

    click_named(&ctx, &mut a, "Morning digest: Run now");
    assert!(a.ui.backstage.is_none() && a.session.prefs.assistant_pane.shown, "its chat shown");
    let chat = a.ui.assistant.chat.clone().expect("its chat");
    let answer = AiAnswer { text: "Nothing needs you this morning.".into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: waiting(&a), answer: Some(answer), error: None } });
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let told = [("Morning digest ran".to_string(), "Nothing needs you this morning.".to_string())];
    assert_eq!(*shown.0.lock().unwrap(), told, "told once");

    a.run("ui.aiSettings", json!({"section": "automations"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Last ran "), "its last run said");
    click_named(&ctx, &mut a, "Morning digest: Change…");
    let Some(Dialog::Automation(f)) = a.ui.dialog.as_ref() else { panic!("the automation's dialog: {:?}", a.ui.dialog) };
    assert_eq!((f.was.as_deref(), f.at, f.days, f.kind), (Some("Morning digest"), 7 * 60 + 30, 0x1f, crate::dialogs::WhenKind::Daily));
    a.ui.dialog = None;
    a.ui.assistant.chat = None;
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Morning digest: Open its chat");
    assert_eq!((a.ui.assistant.chat.as_deref(), a.ui.backstage.is_none()), (Some(chat.as_str()), true));
}

/// The longest a reply may take, set on a model: its box hints the usual time for where the
/// model is, and what's typed is kept; minutes it can't take are refused, the dialog left open.
#[test]
fn the_time_a_reply_may_take_is_set_on_a_model() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-options-reply-time", "models");
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    (f.name, f.api, f.url, f.model) = ("Local".into(), AiApi::Ollama, "http://localhost:11434".into(), "qwen3".into());
    f.reply_minutes = "2000".into();
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Minutes a reply may take, at most"), "{texts:?}");
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_mut() else { panic!("still open: {:?}", a.ui.dialog) };
    assert!(f.error.as_deref().is_some_and(|e| e.contains("replyMinutes")), "{:?}", f.error);
    f.reply_minutes = "45".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let p = &a.session.prefs.ai.profiles[0];
    assert_eq!((p.reply_minutes, p.reply_seconds()), (Some(45), 45 * 60));
    assert_eq!(crate::dialogs::AiModelForm::of(p).reply_minutes, "45");
}

#[test]
fn default_browser_explains_where_each_route_opens() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-default-browser-location", "assistant");
    a.run("ai.saveProfile", json!({"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small"}));
    for (target, location) in [
        ("cef", "Opens in the Browser view of each chat."),
        ("agent-browser", "Opens in the Browser view of each chat."),
        ("chrome-tab", "Choose Connect in the MailCraft extension in Chrome, then allow it in the chat."),
        ("mcp:fixture", "The selected MCP server controls the browser. Check its connection in MCP servers."),
        ("127.0.0.1:9333", "Connects to a browser on this computer. Check its address in advanced browser settings."),
    ] {
        a.session.prefs.ai.script_browser_endpoint = Some(target.parse().unwrap());
        let texts = drawn_strings(&ctx, &mut a, TALL);
        assert!(has(&texts, "Default browser") && has(&texts, location.trim_end_matches('.')), "{target}: {texts:?}");
    }
}

/// A settings search shows the kept scripts it finds, and not the script library's own filter,
/// pickers and empty message, which matched nothing searched for.
#[test]
fn a_settings_search_shows_the_scripts_it_finds_without_the_librarys_own_filters() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-search-library", "assistant");
    a.run("ai.saveProfile", json!({"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small"}));
    a.session.run("script.save", &json!({"name":"tidy_browser_tabs","about":"Closes old pages","code":"1"})).unwrap();
    a.session.run("script.save", &json!({"name":"weekly_digest","about":"Sums up the week","code":"1"})).unwrap();
    // The search field: the page's topmost text field.
    let field = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .filter(|n| n.role == egui::accesskit::Role::TextInput)
        .filter_map(|n| n.centre())
        .min_by(|p, q| p.y.total_cmp(&q.y))
        .unwrap();
    crate::tests::click(&ctx, &mut a, field);
    crate::tests::sized_frame(&ctx, &mut a, TALL, vec![egui::Event::Text("browser".into())]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Default browser") && has(&texts, "tidy_browser_tabs"), "{texts:?}");
    assert!(!has(&texts, "weekly_digest"), "{texts:?}");
    for own in ["Filter", "Sort by", "Nothing yet"] {
        assert!(!has(&texts, own), "{own} shown in a search: {texts:?}");
    }
    // Without a search, the library's filters are back, with every script.
    crate::tests::click(&ctx, &mut a, field);
    let select_all = crate::tests::key(egui::Key::A, egui::Modifiers::COMMAND);
    crate::tests::sized_frame(&ctx, &mut a, TALL, vec![select_all, crate::tests::key(egui::Key::Backspace, egui::Modifiers::NONE)]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Sort by") && has(&texts, "weekly_digest"), "{texts:?}");
}

/// The default browser's drop-down is named for a screen reader and chosen from with the
/// keyboard, as its list's choices can't be reached by one.
#[test]
fn the_default_browser_is_named_and_chosen_with_the_keys() {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-default-browser-keys", "assistant");
    a.run("ai.saveProfile", json!({"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small"}));
    a.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef","alternate":"agent-browser"}));
    let tree = crate::tests::sized_frame(&ctx, &mut a, TALL, vec![]).platform_output.accesskit_update.unwrap();
    let (id, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == egui::accesskit::Role::ComboBox && node.label() == Some("Default browser"))
        .expect("the drop-down is named");
    let focus = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Focus, target_node: *id, target_tree: TreeId::ROOT, data: None });
    frame(&ctx, &mut a, vec![focus]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![crate::tests::key(egui::Key::End, egui::Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.ai.browser_endpoint().to_string(), "agent-browser");
    assert_eq!(a.session.prefs.ai.alternate_browser().map(|b| b.to_string()).as_deref(), Some("cef"), "the other is the alternate");
}

#[test]
fn a_managed_browser_disables_both_endpoint_editors() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("ai-managed-browser", "assistant");
    a.run("ai.saveProfile", json!({"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small"}));
    let check_fields = |a: &mut MailApp, locked: bool| {
        let frame = crate::tests::sized_frame(&ctx, a, TALL, vec![]);
        let tree = frame.platform_output.accesskit_update.unwrap();
        for label in ["Browser debugging endpoint", "Alternate browser"] {
            let (_, field) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == egui::accesskit::Role::TextInput && n.label() == Some(label))
                .unwrap_or_else(|| panic!("missing {label} (locked: {locked})"));
            assert_eq!(field.is_disabled(), locked, "{label}");
            assert_eq!(field.description(), locked.then_some("Set by your organisation"), "{label}");
        }
    };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Advanced browser settings");
    check_fields(&mut a, false);
    let endpoint = crate::tests::named(&ctx, &mut a, TALL)
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.label.as_deref() == Some("Browser debugging endpoint"))
        .and_then(|n| n.centre())
        .unwrap();
    crate::tests::click(&ctx, &mut a, endpoint);
    crate::tests::sized_frame(&ctx, &mut a, TALL, vec![crate::tests::key(egui::Key::Tab, egui::Modifiers::NONE)]);
    let next = crate::tests::sized_frame(&ctx, &mut a, TALL, vec![]).platform_output.accesskit_update.unwrap();
    let focused = next.nodes.iter().find(|(id, _)| *id == next.focus).unwrap();
    assert_eq!(focused.1.label(), Some("Alternate browser"));
    let config = json!({"settings":{"ai.scriptBrowserOn":{"value":false,"locked":true}}});
    a.set_organisation(mailcraft_engine::policy::Organisation::from_sources(vec![("fixture".into(), config, true)]), None);
    check_fields(&mut a, true);
    assert!(a.session.run("ai.scriptBrowser", &json!({"on":true,"alternate":"127.0.0.1:9333"})).is_err());
    assert!(a.session.prefs.ai.script_browser_alternate.is_none());
}

#[test]
fn script_library_details_open_from_the_keyboard_for_a_long_name() {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("script-library-evidence", "assistant");
    a.run("ai.saveProfile", json!({"name":"Fixture","api":"openAi","url":"http://localhost:11434/v1","model":"local"}));
    let name = "a".repeat(40);
    a.session.run("script.save", &json!({"name":name,"about":"Long helper","code":"1"})).unwrap();
    a.session.run("script.save", &json!({"name":"caller","about":"Calls the helper","code":format!("{name}(#{{}})")})).unwrap();
    a.session.run("script.run", &json!({"name":"caller"})).unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let label = format!("{name}: Details");
    let frame_out = crate::tests::sized_frame(&ctx, &mut a, TALL, vec![]);
    let tree = frame_out.platform_output.accesskit_update.unwrap();
    let focus =
        |id| egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Focus, target_node: id, target_tree: TreeId::ROOT, data: None });
    let (id, _) = tree.nodes.iter().find(|(_, node)| node.label() == Some(&label)).unwrap();
    frame(&ctx, &mut a, vec![focus(*id)]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![crate::tests::key(egui::Key::Enter, egui::Modifiers::NONE)]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Observed callers · caller"), "{texts:?}");
    assert!(has(&texts, "Task solved · Not known"));
    let (id, _) = tree.nodes.iter().find(|(_, node)| node.role() == egui::accesskit::Role::ComboBox && node.label() == Some("Last used")).unwrap();
    frame(&ctx, &mut a, vec![focus(*id)]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![crate::tests::key(egui::Key::End, egui::Modifiers::NONE)]);
    let filtered = drawn_strings(&ctx, &mut a, TALL);
    assert!(!has(&filtered, &name), "{filtered:?}");
    assert!(has(&filtered, "waiting_on_me"));
}

#[test]
fn earlier_failed_automation_attempts_can_be_paged_without_a_model() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = options("automation-failure-history", "automations");
    a.session.run("automation.save", &json!({"name":"Review queue","job":"Review","when":{"kind":"arrives"}})).unwrap();
    for _ in 0..12 {
        assert!(a.session.run("automation.run", &json!({"name":"Review queue"})).is_err());
    }
    click_named(&ctx, &mut a, "Activity history");
    for _ in 0..6 {
        frame(&ctx, &mut a, vec![]);
    }
    let first = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&first, "1 / 2") && first.iter().any(|line| line.contains("Couldn't run")));
    click_named(&ctx, &mut a, "Next");
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "2 / 2"));
}

#[test]
fn narrow_long_script_pin_has_its_name_and_keyboard_state_in_both_appearances() {
    use egui::accesskit::{Action, ActionRequest, Role, Toggled, TreeId};
    let size = egui::vec2(960., 740.);
    let name = "a".repeat(40);
    for (lang, dark) in [("en", false), ("en", true), ("de", false), ("de", true)] {
        let _dressed = crate::tests::windows::layout::Dressed::new(size, lang);
        let (mut app, ctx) = options(&format!("narrow-long-pin-{lang}-{dark}"), "assistant");
        app.ui.dark = Some(dark);
        app.run("ai.saveProfile", json!({"name":"Fixture","api":"openAi","url":"http://localhost:11434/v1","model":"local"}));
        app.session.run("script.save", &json!({"name":name,"about":"Review a synthetic note","code":"1"})).unwrap();
        app.session.run("script.pin", &json!({"name":name,"pinned":true})).unwrap();
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        let label = format!("{} {name}", tl!("Pin"));
        let read = |a: &mut MailApp| crate::tests::sized_frame(&ctx, a, size, vec![]).platform_output.accesskit_update.unwrap();
        let tree = read(&mut app);
        let (id, node) = tree.nodes.iter().find(|(_, n)| n.role() == Role::CheckBox && n.label() == Some(&label)).unwrap();
        assert_eq!(node.toggled(), Some(Toggled::True));
        let id = *id;
        frame(
            &ctx,
            &mut app,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Focus,
                target_node: id,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![crate::tests::key(egui::Key::Space, egui::Modifiers::NONE)]);
        let tree = read(&mut app);
        let (_, node) = tree.nodes.iter().find(|(_, n)| n.label() == Some(&label)).unwrap();
        assert_eq!(node.toggled(), Some(Toggled::False));
        assert!(!app.session.ai.assistant.kept_scripts().iter().find(|k| k.name == name).unwrap().pinned);
    }
}
