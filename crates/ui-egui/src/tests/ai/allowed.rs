//! AI settings › Always allowed in the window: the pause switch, what's always asked said
//! plainly, the rules grouped by chats and each automation with Forget, one added from its
//! drop-downs, and the way to the outside agents' own list. An automation's rules are said under
//! it in Automations too. Drawn in light, dark and German. The Chrome card, and the folders
//! MailCraft's AI may save files into.

use super::*;
use crate::backstage::{AiSection, Page, Section};

const TALL: egui::Vec2 = egui::vec2(1280.0, 4000.0);

/// The app with a model on this computer, an automation, and two rules: moving messages in
/// chats, flagging in the automation.
fn allowing(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.session.run("automation.save", &json!({"name": "Morning sort", "job": "Sort the Inbox", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
    a.session.run("assistant.allow", &json!({"action": "moveMessages", "accounts": "all"})).unwrap();
    let source = json!({"kind": "automation", "name": "Morning sort"});
    a.session.run("assistant.allow", &json!({"action": "flag", "accounts": ["sample"], "source": source})).unwrap();
    a.run("ui.aiSettings", json!({"section": "allowed"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, ctx)
}

#[test]
fn the_always_allowed_page_lists_the_rules_in_light_dark_and_german() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = allowing("always-page");
    assert_eq!(a.ui.backstage.as_ref().map(|b| b.page), Some(Page::Ai(AiSection::Allowed)));
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let shown = drawn_strings(&ctx, &mut a, TALL);
        let labels = ["Always allowed", "Pause Always allow", "Always asked", "Rules", "Moving messages", "Flagging", "Add a rule"]
            .map(|l| crate::i18n::t(l).to_string());
        let asked = crate::i18n::t(
            "Sending (beyond a conversation you approved), deleting, moving to Junk Email, rules, settings, and anything arriving mail started",
        )
        .to_string();
        crate::i18n::set_current(crate::i18n::Lang::EN);
        a.ui.language = "en".into();
        for label in labels.iter().chain([&asked]) {
            assert!(has(&shown, label), "{lang} dark={dark}: {label}: {shown:?}");
        }
        // Each rule's accounts under it, grouped by where it applies.
        assert!(shown.iter().any(|s| s.contains("riley@studio.example")), "{lang}: {shown:?}");
        if lang == "de" {
            assert!(has(&shown, "Immer zugelassen") && !has(&shown, "Moving messages"), "translated: {shown:?}");
        } else {
            assert!(has(&shown, "In chats") && has(&shown, "In automation “Morning sort”"), "grouped: {shown:?}");
            // Pause says what it covers: every rule, MailCraft's AI's and outside agents'; not their list.
            for covers in ["nothing runs under a rule", "an outside AI agent proposes", "aren't paused"] {
                assert!(has(&shown, covers), "{covers}: {shown:?}");
            }
        }
    }
    a.ui.dark = Some(false);
}

#[test]
fn a_rule_is_forgotten_added_and_paused_from_the_page() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = allowing("always-page-acts");
    click_named(&ctx, &mut a, "Moving messages in chats: Forget");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.ai.always.len(), 1, "forgotten: {:?}", a.session.prefs.ai.always);
    // Added from the drop-downs as they start: moving messages, every account, in chats.
    click_named(&ctx, &mut a, "Add a rule: Add");
    frame(&ctx, &mut a, vec![]);
    let rule = a.session.prefs.ai.always.iter().find(|r| r.source == mailcraft_engine::allowing::AllowSource::Chats).cloned();
    assert_eq!(
        rule.map(|r| (r.action, r.accounts.into_iter().collect::<Vec<_>>())),
        Some((mailcraft_engine::allowing::Allowable::MoveMessages, vec!["sample".to_string()]))
    );
    // Paused: the rules kept.
    click_named(&ctx, &mut a, "Pause Always allow");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.ai.always_paused && a.session.prefs.ai.always.len() == 2);
    // Every rule forgotten: said plainly.
    click_named(&ctx, &mut a, "Moving messages in chats: Forget");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Flagging in automation “Morning sort”: Forget");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.ai.always.is_empty());
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "No rules yet"));
    // Outside agents' own list is elsewhere: there.
    click_named(&ctx, &mut a, "AI agents: Open");
    frame(&ctx, &mut a, vec![]);
    let b = a.ui.backstage.as_ref().expect("the File page");
    assert_eq!((b.page, b.section), (Page::Options, Section::Agents));
}

#[test]
fn an_automations_rules_are_said_under_it() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = allowing("always-automation-line");
    a.run("ui.aiSettings", json!({"section": "automations"}));
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Always allowed: Flagging"));
    // Deleted, its rules go with it.
    a.session.run("automation.delete", &json!({"name": "Morning sort"})).unwrap();
    assert!(a.session.prefs.ai.always.iter().all(|r| r.source == mailcraft_engine::allowing::AllowSource::Chats));
}

/// A rule's drop-downs read as the rule does, from the row's start: the change, the accounts,
/// where, then Add (they ran the other way, Add first).
#[test]
fn a_new_rules_drop_downs_read_in_order_then_add() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = allowing("always-page-order");
    let shown = named(&ctx, &mut a, TALL);
    let x = |name: &str, role: egui::accesskit::Role| {
        shown.iter().find(|n| n.role == role && n.label.as_deref() == Some(name)).and_then(|n| n.rect).map(|r| r.center().x)
    };
    let drop_down = egui::accesskit::Role::ComboBox;
    let order = [("Change", drop_down), ("Accounts", drop_down), ("Where", drop_down), ("Add a rule: Add", egui::accesskit::Role::Button)]
        .map(|(n, role)| x(n, role).unwrap_or_else(|| panic!("{n}: {shown:?}")));
    assert!(order.windows(2).all(|w| w[0] < w[1]), "from the start: {order:?}");
}

/// The Chrome card: downloads, uploads and submitting forms each picked from their three choices
/// (allowed on approved sites at first), how sites are approved, and the connection's sites.
#[cfg(target_os = "macos")]
#[test]
fn the_chrome_card_sets_downloads_uploads_and_forms_and_shows_the_connection() {
    use mailcraft_engine::ChromeFiles;
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = allowing("always-chrome");
    let shown = drawn_strings(&ctx, &mut a, TALL);
    for label in [
        "Downloads in Chrome",
        "Uploads in Chrome",
        "Submitting forms",
        "Allowed on approved sites",
        "Site approval",
        "Per site",
        "Chrome isn't connected to a chat",
    ] {
        assert!(has(&shown, label), "{label}: {shown:?}");
    }
    assert!(shown.iter().any(|s| s.contains("Approvals last until the connection ends or moves")), "{shown:?}");
    for (setting, choice, want) in [
        ("Downloads in Chrome", "Ask each time", (ChromeFiles::Ask, ChromeFiles::Approved)),
        ("Uploads in Chrome", "Off", (ChromeFiles::Ask, ChromeFiles::Off)),
        ("Downloads in Chrome", "Allowed on approved sites", (ChromeFiles::Approved, ChromeFiles::Off)),
    ] {
        click_named(&ctx, &mut a, setting);
        frame(&ctx, &mut a, vec![]);
        click_named(&ctx, &mut a, choice);
        frame(&ctx, &mut a, vec![]);
        assert_eq!((a.session.prefs.ai.chrome_downloads, a.session.prefs.ai.chrome_uploads), want, "{setting}: {choice}");
    }
    assert!(shown.iter().any(|s| s.contains("Enter in a form")), "{shown:?}");
    assert_eq!(a.session.prefs.ai.chrome_forms, ChromeFiles::Approved, "allowed on approved sites at first");
    for (choice, want) in [("Ask each time", ChromeFiles::Ask), ("Off", ChromeFiles::Off), ("Allowed on approved sites", ChromeFiles::Approved)] {
        click_named(&ctx, &mut a, "Submitting forms");
        frame(&ctx, &mut a, vec![]);
        click_named(&ctx, &mut a, choice);
        frame(&ctx, &mut a, vec![]);
        assert_eq!(a.session.prefs.ai.chrome_forms, want, "Submitting forms: {choice}");
        assert_eq!((a.session.prefs.ai.chrome_downloads, a.session.prefs.ai.chrome_uploads), (ChromeFiles::Approved, ChromeFiles::Off), "only forms");
    }
    // A chat holding Chrome, no site approved in it yet.
    a.run("ai.scriptWeb", json!({"on": true}));
    a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "chrome-tab"}));
    let chat = a.session.run("assistant.send", &json!({"text": "Use Chrome"})).unwrap()["chat"].as_str().unwrap().to_string();
    a.session.apply(MailEvent::Ai { done: mailcraft_engine::model::AiDone::ChromeAsked { request: 1, profile: "Chrome".into() } });
    a.session.allow_chrome(&chat).unwrap();
    frame(&ctx, &mut a, vec![]);
    let shown = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&shown, "The current connection") && has(&shown, "No site approved yet"), "{shown:?}");
}

/// The desktop's folder picker, answering with the folder a test sets.
#[derive(Clone)]
struct Picker(Shared<Option<std::path::PathBuf>>);

impl crate::Services for Picker {
    stub_services!();
    fn pick_ai_folder(&mut self) -> Option<std::path::PathBuf> {
        self.0.borrow().clone()
    }
}

/// The folders card (fork issue 212): none at first, so nothing is saved; a folder added through the
/// system's folder picker (cancelled, nothing), listed by its path, set to ask each time and back,
/// and removed.
#[test]
fn the_folders_card_adds_a_folder_from_the_picker_sets_how_and_removes_it() {
    use mailcraft_engine::SaveMode;
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (a, ctx) = allowing("always-folders");
    let picker = Picker(Shared::new(None));
    let mut a = MailApp::new(a.session, Box::new(NullBackend), Box::new(picker.clone()));
    a.run("ui.aiSettings", json!({"section": "allowed"}));
    frame(&ctx, &mut a, vec![]);
    let shown = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&shown, "Folders for files") && has(&shown, "None yet: MailCraft's AI saves nothing on your computer"), "{shown:?}");
    // Cancelled: nothing granted.
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.ai.save_folders.is_empty());
    let dir = crate::tests::scratch("always-folders-picked");
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    *picker.0.borrow_mut() = Some(dir.clone());
    click_named(&ctx, &mut a, "Add…");
    frame(&ctx, &mut a, vec![]);
    let path = dir.to_string_lossy().to_string();
    assert_eq!(a.session.prefs.ai.save_folders.iter().map(|f| (f.path.as_str(), f.mode)).collect::<Vec<_>>(), [(path.as_str(), SaveMode::Allowed)]);
    let shown = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&shown, &path) && has(&shown, "Saved into at once"), "{shown:?}");
    click_named(&ctx, &mut a, &path);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Ask each time");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.prefs.ai.save_folders[0].mode, SaveMode::Ask);
    let shown = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&shown, "A card for each save, naming the file, the folder and the path"), "{shown:?}");
    // The files already in it are indexed only once its switch is turned on (fork issue 213):
    // off at first, said under the folder, and how its index stands once it has documents.
    assert!(!a.session.prefs.ai.save_folders[0].index_existing);
    assert!(has(&shown, "Index the files already in it"), "{shown:?}");
    std::fs::write(dir.join("ledger.txt"), b"Quartz ledger").unwrap();
    click_named(&ctx, &mut a, &format!("{path}: Index the files already in it"));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.ai.save_folders[0].index_existing);
    a.session.documents_look_now();
    assert_eq!(a.session.documents_count(), 1);
    let shown = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&shown, "Documents indexed: 1"), "{shown:?}");
    click_named(&ctx, &mut a, &format!("{path}: Remove"));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.prefs.ai.save_folders.is_empty());
    assert_eq!(a.session.documents_count(), 0, "what was indexed of it is forgotten");
    assert!(dir.is_dir(), "the folder itself left alone");
}
