//! An offscreen approval stays with the run that requested it.
use super::*;

mod internals;
mod page_tabs;
mod pages;
mod recovery;
mod schedule;
mod script_pages;
mod while_hidden;

#[test]
fn a_background_approval_can_be_opened_without_stopping_the_foreground_chat() {
    let (mut a, ctx) = ready("assistant-background-approval");
    a.run("assistant.pane", json!({"on":true}));
    a.run("assistant.send", json!({"text":"Plan the review"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    a.run("assistant.send", json!({"text":"Read the agenda"}));
    let second = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &first, "", &[("add_task", json!({"title":"Review the agenda"}))]);
    assert_eq!(a.ui.assistant.chat.as_ref(), Some(&second));
    assert!(!has(&texts(&ctx, &mut a), "Approve"));
    click_named(&ctx, &mut a, "Chats");
    assert!(has(&texts(&ctx, &mut a), "Needs your approval"));
    assert!(a.session.ai.assistant.heads().find(|h| h.id == first).unwrap().unread);
    click_named(&ctx, &mut a, "Plan the review");
    frame(&ctx, &mut a, vec![]);
    assert!(!a.session.ai.assistant.heads().find(|h| h.id == first).unwrap().unread);
    click_named(&ctx, &mut a, "Approve");
    assert_eq!(a.session.tasks("Review the agenda").len(), 1);
    assert!(a.session.ai.assistant.asking(&second).is_some());
    answers(&mut a, &second, "Agenda reviewed", &[]);
    click_named(&ctx, &mut a, "Chats");
    click_named(&ctx, &mut a, "Read the agenda");
    assert!(has(&texts(&ctx, &mut a), "Agenda reviewed"));
}

#[test]
fn returning_to_a_chat_restores_the_same_visible_paragraph() {
    let (mut a, ctx) = ready("assistant-background-scroll");
    a.run("assistant.pane", json!({"on":true}));
    a.run("assistant.send", json!({"text":"First transcript"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    let long = (1..=80).map(|i| format!("Paragraph {i:02}")).collect::<Vec<_>>().join("\n\n");
    answers(&mut a, &first, &long, &[]);
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let visible = |a: &mut MailApp| {
        drawn_text(&ctx, a, size).into_iter().find(|d| d.text.starts_with("Paragraph ") && d.clip.contains(d.rect.center())).unwrap()
    };
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let bottom = visible(&mut a);
    let at = bottom.rect.center();
    frame(&ctx, &mut a, vec![Event::PointerMoved(at)]);
    for _ in 0..8 {
        frame(
            &ctx,
            &mut a,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 40.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            }],
        );
    }
    for _ in 0..50 {
        frame(&ctx, &mut a, vec![]);
    }
    let before = visible(&mut a);
    assert_ne!(bottom.text, before.text, "the first transcript was scrolled away from its end");
    a.run("assistant.send", json!({"text":"Second transcript"}));
    let second = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &second, &long, &[]);
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(visible(&mut a).text, bottom.text);
    a.act(crate::Action::OpenChat(first));
    let after = visible(&mut a);
    assert_eq!(after.text, before.text);
    assert!((after.rect.top() - before.rect.top()).abs() <= 1.0);
}

#[test]
fn choosing_a_browser_before_sending_applies_to_the_first_message() {
    let (mut a, ctx) = ready("assistant-browser-choice");
    a.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef","alternate":"127.0.0.1:9333"}));
    a.run("assistant.pane", json!({"on":true}));
    // Named by its label, with its choice as its value.
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let picker = named(&ctx, &mut a, size).into_iter().find(|n| n.label.as_deref() == Some("Browser for this chat")).expect("the picker is named");
    assert_eq!(picker.value.as_deref(), Some("Default browser · CEF"));
    click_named(&ctx, &mut a, "Browser for this chat");
    click_named(&ctx, &mut a, "127.0.0.1:9333");
    a.ui.assistant.draft = "Open the page".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Send");
    // Its status over the box: the box settles in a frame.
    frame(&ctx, &mut a, vec![]);
    let chat = a.ui.assistant.chat.clone().unwrap();
    assert_eq!(a.session.ai.assistant.chat(&chat).unwrap().browser_override.as_ref().unwrap().to_string(), "127.0.0.1:9333");
    assert_eq!(a.session.prefs.ai.browser_endpoint().to_string(), "cef");
    click_named(&ctx, &mut a, "Browser for this chat");
    click_named(&ctx, &mut a, "Default browser · CEF");
    assert!(!a.session.ai.assistant.chat(&chat).unwrap().alternate_browser);
    assert!(a.session.ai.assistant.chat(&chat).unwrap().browser_override.is_none());
}

#[test]
fn a_chat_warns_when_the_reported_input_nearly_fills_the_model_window() {
    let (mut a, ctx) = ready("assistant-context-nearly-full");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "First question"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let id = a.session.ai.assistant.asking(&chat).unwrap();
    let trace = a.session.latest_chat_trace(&chat).unwrap().context.as_ref().unwrap();
    let capacity = u64::from(trace.window - trace.output_reserve);
    let answer = AiAnswer { input_tokens: Some(capacity - 1), text: "Done".into(), ..Default::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    // Answered, the box's row settles in a frame.
    frame(&ctx, &mut a, vec![]);
    assert!(has(&texts(&ctx, &mut a), "Context nearly full"));
    a.run("assistant.send", json!({"text": "Another chat"}));
    assert!(!has(&texts(&ctx, &mut a), "Context nearly full"));
}

/// The context line's details say how many earlier turns a compaction left out of what the model
/// was sent; a server's count below the estimate (one that reuses what it read before counts
/// only what's new) gives way to the estimate (fork issue 145).
#[test]
fn the_meter_says_what_a_compaction_left_out() {
    let (mut a, ctx) = ready("assistant-context-compacted");
    a.run("assistant.pane", json!({"on": true}));
    let mut omitted = 0;
    for n in 0..12 {
        let chat = a.ui.assistant.chat.clone();
        a.run("assistant.send", json!({"chat": chat, "text": format!("{}{n}", "word ".repeat(3000))}));
        let chat = a.ui.assistant.chat.clone().unwrap();
        // Turns left out are summed up first; then the chat's own question goes.
        if let Some(q) = a.session.ai.assistant.summarising(&chat) {
            let summary = AiAnswer { text: "Long notes were said.".into(), ..Default::default() };
            a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: Some(summary), error: None } });
        }
        omitted = a.session.latest_chat_trace(&chat).and_then(|r| r.context.as_ref()).map_or(0, |c| c.turns_omitted);
        if omitted > 0 {
            break;
        }
        let id = a.session.ai.assistant.asking(&chat).unwrap();
        let answer = AiAnswer { input_tokens: Some(1), text: "Noted.".into(), ..Default::default() };
        a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
        frame(&ctx, &mut a, vec![]);
        assert!(texts(&ctx, &mut a).iter().any(|t| t.starts_with('≈') && t.contains(" of ")), "the estimate, not 1");
    }
    assert!(omitted > 0, "compacted");
    // Said in the line's details, a click away (the box settled in a frame).
    frame(&ctx, &mut a, vec![]);
    let line = texts(&ctx, &mut a)
        .into_iter()
        .find(|t| t.starts_with('≈') && t.contains(" of "))
        .unwrap_or_else(|| panic!("the context line: {:?}", texts(&ctx, &mut a)));
    click_named(&ctx, &mut a, &line);
    frame(&ctx, &mut a, vec![]);
    assert!(has(&texts(&ctx, &mut a), &format!("Earlier turns summarized: {omitted}")));
}

/// The browser tab can be opened and closed from the chat for either configured route.
#[test]
fn chat_browser_navigation_controls_work_for_both_routes() {
    for (name, alternate) in [("pane-cef-controls", false), ("pane-agent-browser-controls", true)] {
        let (mut app, ctx) = ready(name);
        app.run("ai.scriptWeb", json!({"on":true}));
        app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef","alternate":"agent-browser"}));
        app.run("assistant.pane", json!({"on":true}));
        app.run("assistant.send", json!({"text":"Open the sample page","alternateBrowser":alternate}));
        let chat = app.ui.assistant.chat.clone().unwrap();
        frame(&ctx, &mut app, vec![]);
        let size = windows::layout::SIZE.with(std::cell::Cell::get);
        let open = named(&ctx, &mut app, size).into_iter().find(|n| n.role == egui::accesskit::Role::Tab && n.name() == Some("Browser")).unwrap();
        click(&ctx, &mut app, open.centre().unwrap());
        frame(&ctx, &mut app, vec![]);
        assert!(app.session.assistant_browser_pane(&chat).is_some());
        let controls = named(&ctx, &mut app, size);
        for name in ["Back", "Next", "Refresh", "Close tab"] {
            assert!(controls.iter().any(|n| n.role == egui::accesskit::Role::Button && n.name() == Some(name)), "missing {name}");
        }
        let tab = |nodes: &[Named], label: &str| {
            nodes.iter().find(|n| n.role == egui::accesskit::Role::Tab && n.name() == Some(label)).and_then(Named::centre).unwrap()
        };
        click(&ctx, &mut app, tab(&controls, "Chat"));
        assert!(app.session.assistant_browser_pane(&chat).is_some());
        let tabs = named(&ctx, &mut app, size);
        click(&ctx, &mut app, tab(&tabs, "Browser"));
        click_named(&ctx, &mut app, "Close tab");
        assert!(app.session.assistant_browser_pane(&chat).is_none());
    }
}

#[test]
fn a_picker_preserves_unseen_replies_and_external_open_reveals_the_chat() {
    let (mut a, ctx) = ready("assistant-picker-unseen");
    a.run("assistant.pane", json!({"on":true}));
    a.run("assistant.send", json!({"text":"Check receipts"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    click_named(&ctx, &mut a, "Chats");
    answers(&mut a, &first, "New receipt", &[]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.ai.assistant.heads().find(|h| h.id == first).unwrap().unread);
    let nodes = named(&ctx, &mut a, egui::vec2(1280., 900.));
    assert!(nodes.iter().any(|n| n.name() == Some("Delete Check receipts")));
    a.act(crate::Action::OpenChat(first.clone()));
    assert!(has(&texts(&ctx, &mut a), "New receipt"));
    assert!(!a.session.ai.assistant.heads().find(|h| h.id == first).unwrap().unread);
}

#[test]
fn escape_closes_only_the_foreground_dialog_then_the_picker_and_restores_focus() {
    let (mut a, ctx) = ready("assistant-picker-modal");
    a.run("assistant.pane", json!({"on":true}));
    a.run("assistant.send", json!({"text":"Check receipts"}));
    click_named(&ctx, &mut a, "Chats");
    a.ui.dialog = Some(Dialog::Replies { chat: None });
    frame(&ctx, &mut a, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(a.ui.dialog.is_none());
    assert!(named(&ctx, &mut a, egui::vec2(1280., 900.)).iter().any(|n| n.name() == Some("Delete Check receipts")));
    frame(&ctx, &mut a, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    let out = sized_frame(&ctx, &mut a, egui::vec2(1280., 900.), vec![]);
    let tree = out.platform_output.accesskit_update.unwrap();
    assert!(tree.nodes.iter().any(|(id, n)| id == &tree.focus && n.label() == Some("Chats")));
    frame(&ctx, &mut a, vec![key(egui::Key::Tab, egui::Modifiers::NONE)]);
    let out = sized_frame(&ctx, &mut a, egui::vec2(1280., 900.), vec![]);
    let tree = out.platform_output.accesskit_update.unwrap();
    assert!(tree.nodes.iter().any(|(id, n)| id == &tree.focus && n.label() != Some("Chats")));
}

#[test]
fn a_browser_call_before_the_next_frame_belongs_to_the_selected_chat() {
    let (mut app, ctx) = ready("assistant-browser-before-frame");
    let id = app.session.prefs.ai.profiles[0].id.clone();
    app.run("ai.saveProfile", json!({"id":id,"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small","scripts":true}));
    app.run("ai.allow", json!({"account":"sample","reach":"off"}));
    app.run("script.save", json!({"name":"open_sample","about":"Show the sample tab","code":r#"browser(#{action:"request_handoff"})"#}));
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Open the page"}));
    let chat = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &chat, "", &[("open_sample", json!({}))]);
    let request = app
        .session
        .take_jobs()
        .into_iter()
        .find_map(|job| match job {
            mailcraft_engine::model::Job::Ai { work: mailcraft_engine::model::AiWork::Browser { id, .. } } => Some(id),
            _ => None,
        })
        .unwrap();
    assert!(app.session.take_browser_reveal(&chat));
    frame(&ctx, &mut app, vec![]);
    assert!(has(&texts(&ctx, &mut app), "View browser"));
    click_named(&ctx, &mut app, "View browser");
    assert!(has(&texts(&ctx, &mut app), "Take control"));
    click_named(&ctx, &mut app, "Take control");
    assert!(app.session.assistant_browser_pane(&chat).unwrap().manual);
    assert!(has(&texts(&ctx, &mut app), "Waiting for the browser action to finish."));

    app.session.apply(MailEvent::Ai { done: AiDone::BrowserHandoff { id: request } });
    assert!(has(&texts(&ctx, &mut app), "The script is waiting for you to finish on this page."));
    assert!(has(&texts(&ctx, &mut app), "Resume script"));
    app.run("assistant.send", json!({"text":"Another foreground chat"}));
    click_named(&ctx, &mut app, "Browser · Waiting (1)");
    click_named(&ctx, &mut app, "Open the page · The script is waiting for you to finish on this page.");
    click_named(&ctx, &mut app, "Resume script");
    assert!(!has(&texts(&ctx, &mut app), "The script is waiting for you to finish on this page."));
    app.run("assistant.pane", json!({"on":false}));
    app.run("assistant.send", json!({"text":"Browse in another chat"}));
    let other = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &other, "", &[("open_sample", json!({}))]);
    assert!(app.session.assistant_browser_pane(&other).is_none());
}

#[test]
fn opening_the_chat_picker_loads_saved_chats_before_any_message_is_sent() {
    let (mut a, ctx) = ready("assistant-cold-history");
    let header = json!({"id":"c1","title":"Previous review","created":NOW,"updated":NOW,"waitsOnYou":true});
    a.session.store.as_ref().unwrap().save_doc("assistant.json", &vec![header]).unwrap();
    a.run("assistant.pane", json!({"on":true}));
    click_named(&ctx, &mut a, "Chats");
    let shown = texts(&ctx, &mut a);
    assert!(has(&shown, "Previous review") && has(&shown, "Needs your approval"));
}

#[test]
fn mcp_browser_choice_names_the_server_and_hides_the_private_page_tab() {
    let (mut app, ctx) = ready("mcp-browser-ui");
    app.run("mcpServer.save", json!({"name":"devtools","command":"fixture-devtools","on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Inspect a fixture","browserRoute":"mcp:devtools"}));
    frame(&ctx, &mut app, vec![]);
    let nodes = named(&ctx, &mut app, windows::layout::SIZE.with(std::cell::Cell::get));
    // The chat's browser picker says the MCP server it uses, as its value.
    assert!(nodes.iter().any(|n| n.label.as_deref() == Some("Browser for this chat") && n.value.as_deref() == Some("MCP tools · devtools")));
    assert!(!nodes.iter().any(|n| n.role == egui::accesskit::Role::Tab && n.name() == Some("Browser")));
}

/// The narrow picker stays accessible with a keyboard and retains the selected page.
#[test]
fn narrow_history_search_page_open_and_return_in_light_dark_and_german() {
    use egui::accesskit::{Action as AxAction, ActionRequest, Live, Role, TreeId};

    let size = egui::vec2(960., 740.);
    for (language, dark) in [("en", false), ("en", true), ("de", false), ("de", true)] {
        let _dressed = windows::layout::Dressed::new(size, language);
        let (mut app, ctx) = ready(&format!("history-journey-{language}-{dark}"));
        app.ui.dark = Some(dark);
        app.run("view.folderPane", json!({"minimized":true}));
        app.run("view.readingPane", json!({"value":"off"}));
        app.run("assistant.pane", json!({"on":true,"width":300}));
        for n in 0..14 {
            app.run("assistant.send", json!({"text":format!("Fixture {n:02} with a session title long enough to wrap in the narrow chat picker")}));
            let id = app.ui.assistant.chat.clone().unwrap();
            answers(&mut app, &id, "Fixture answer", &[]);
        }
        let tree = |a: &mut MailApp| sized_frame(&ctx, a, size, vec![]).platform_output.accesskit_update.unwrap();
        let keystroke = |a: &mut MailApp, k, modifiers| {
            let down = key(k, modifiers);
            let mut up = down.clone();
            if let egui::Event::Key { pressed, .. } = &mut up {
                *pressed = false;
            }
            frame(&ctx, a, vec![down, up]);
        };
        let press = |a: &mut MailApp, k| keystroke(a, k, egui::Modifiers::NONE);
        let tab_to = |a: &mut MailApp, label: &str, backwards: bool| {
            for _ in 0..110 {
                let t = sized_frame(&ctx, a, size, vec![]).platform_output.accesskit_update.unwrap();
                if t.nodes.iter().any(|(id, n)| *id == t.focus && n.label() == Some(label)) {
                    return;
                }
                keystroke(a, egui::Key::Tab, if backwards { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE });
            }
            panic!("keyboard did not reach {label}");
        };
        let t = tree(&mut app);
        let chats = tl!("Chats");
        let id = t.nodes.iter().find(|(_, n)| n.label() == Some(chats)).unwrap().0;
        frame(
            &ctx,
            &mut app,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: AxAction::Focus,
                target_node: id,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
        frame(&ctx, &mut app, vec![]);
        press(&mut app, egui::Key::Enter);
        tab_to(&mut app, tl!("Search"), true);
        frame(&ctx, &mut app, vec![egui::Event::Text("qxyz".into())]);
        let empty = tree(&mut app);
        assert!(
            empty
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Status && n.live() == Some(Live::Polite) && n.label() == Some(tl!("No results. Try fewer words.")))
        );
        for _ in 0..4 {
            press(&mut app, egui::Key::Backspace);
        }
        frame(&ctx, &mut app, vec![egui::Event::Text("Fixture".into())]);
        tab_to(&mut app, tl!("Next"), false);
        press(&mut app, egui::Key::Enter);
        let page = tree(&mut app);
        assert!(page.nodes.iter().any(|(_, n)| n.role() == Role::Status && n.label() == Some(&tf!("Page {n}", n = 2))));
        let title = page
            .nodes
            .iter()
            .filter(|(_, n)| n.toggled().is_some())
            .filter_map(|(_, n)| n.label())
            .find(|s| s.starts_with("Fixture 01 "))
            .unwrap()
            .to_string();
        assert!(title.chars().count() > 48);
        tab_to(&mut app, &title, true);
        press(&mut app, egui::Key::Enter);
        let t = tree(&mut app);
        assert!(t.nodes.iter().any(|(id, n)| *id == t.focus && n.label() == Some(chats)));
        press(&mut app, egui::Key::Enter);
        let t = tree(&mut app);
        assert!(
            t.nodes.iter().any(|(id, n)| *id == t.focus && n.label() == Some(title.as_str())),
            "focus {:?} selected {:?} tree {:?}",
            t.nodes.iter().find(|(id, _)| *id == t.focus).map(|(_, n)| n.label()),
            app.ui.assistant.chat,
            t.nodes.iter().filter_map(|(_, n)| n.label()).filter(|n| n.starts_with("Fixture") || n.contains("Page")).collect::<Vec<_>>()
        );
        assert!(t.nodes.iter().any(|(_, n)| n.label() == Some(&tf!("Page {n}", n = 2))));
        press(&mut app, egui::Key::Escape);
        let t = tree(&mut app);
        assert!(t.nodes.iter().any(|(id, n)| *id == t.focus && n.label() == Some(chats)));
    }
}

#[test]
fn a_browser_quote_previews_only_in_its_original_composer() {
    use mailcraft_engine::model::{AiWork, Job, job::BrowserResult};
    let (mut app, ctx) = ready("browser-quote-composers");
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Review document"}));
    let first = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &first, "Ready", &[]);
    app.ui.assistant.draft = "My note".into();
    let webpage = "https://source.example/final";
    use egui::accesskit::{Action as AxAction, ActionRequest, Role, TreeId};
    use mailcraft_engine::model::job::{BrowserAction, BrowserPaneAction};
    let jobs = crate::tests::Jobs::default();
    app.backend = Box::new(jobs.clone());
    let settle = |app: &mut MailApp| {
        for job in jobs.take() {
            if let Job::Ai { work: AiWork::Browser { id, action: BrowserAction::Pane { input }, .. } } = job {
                if matches!(input, BrowserPaneAction::Quote { .. }) {
                    return Some(id);
                }
                app.session
                    .apply(MailEvent::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(json!({"url":webpage,"image":"aGVsbG8="}))) } });
            }
        }
        None
    };
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let controls = named(&ctx, &mut app, size);
    let tab = controls.iter().find(|n| n.role == Role::Tab && n.name() == Some("Browser")).unwrap();
    click(&ctx, &mut app, tab.centre().unwrap());
    let mut requested = None;
    for _ in 0..4 {
        settle(&mut app);
        frame(&ctx, &mut app, vec![]);
    }
    let tree = sized_frame(&ctx, &mut app, size, vec![]).platform_output.accesskit_update.unwrap();
    let button = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Quote selection")).unwrap().0;
    frame(
        &ctx,
        &mut app,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: AxAction::Focus,
            target_node: button,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    settle(&mut app);
    frame(&ctx, &mut app, vec![]);
    frame(&ctx, &mut app, vec![crate::tests::key(egui::Key::Space, egui::Modifiers::NONE)]);
    for _ in 0..5 {
        if let Some(id) = settle(&mut app) {
            requested = Some(id);
            break;
        }
        frame(&ctx, &mut app, vec![]);
    }
    let requested = requested.expect("Space on Quote selection requests the current page's passage");
    app.run("assistant.send", json!({"text":"Unrelated chat"}));
    let second = app.ui.assistant.chat.clone().unwrap();
    app.ui.assistant.draft = "Other draft".into();
    app.session.apply(MailEvent::Ai {
        done: AiDone::Browser { id: requested, result: BrowserResult(Ok(json!({"text":"Page passage","title":"Page title","url":webpage}))) },
    });
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.ui.assistant.draft, "Other draft");
    app.act(crate::Action::OpenChat(first.clone()));
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.ui.assistant.draft, format!("My note\n\n> Page passage\n\nPage title\n{webpage}"));
    assert!(app.session.ai.assistant.asking(&first).is_none());
    app.act(crate::Action::OpenChat(second));
    assert_eq!(app.ui.assistant.draft, "Other draft");
}

#[test]
fn switching_chats_restores_each_selected_browser_tab_until_its_page_closes() {
    use egui::accesskit::Role;
    let (mut app, ctx) = ready("assistant-browser-tab-restore");
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef","alternate":"agent-browser"}));
    app.run("assistant.pane", json!({"on":true}));
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let press_tab = |app: &mut MailApp, name: &str| {
        let node = named(&ctx, app, size).into_iter().find(|n| n.role == Role::Tab && n.name() == Some(name)).unwrap();
        click(&ctx, app, node.centre().unwrap());
    };
    let browser_visible = |app: &mut MailApp| named(&ctx, app, size).iter().any(|n| n.role == Role::Button && n.name() == Some("Refresh"));
    app.run("assistant.send", json!({"text":"CEF chat"}));
    let cef = app.ui.assistant.chat.clone().unwrap();
    press_tab(&mut app, "Browser");
    assert!(browser_visible(&mut app));
    app.run("assistant.send", json!({"text":"Agent-browser chat","alternateBrowser":true}));
    let agent = app.ui.assistant.chat.clone().unwrap();
    assert!(!browser_visible(&mut app));
    press_tab(&mut app, "Browser");
    assert!(browser_visible(&mut app));
    app.act(crate::Action::OpenChat(cef.clone()));
    assert!(browser_visible(&mut app), "returning to CEF should restore its Browser tab");
    press_tab(&mut app, "Chat");
    app.act(crate::Action::OpenChat(agent.clone()));
    assert!(browser_visible(&mut app), "choosing Chat in CEF must leave the other selection alone");
    app.act(crate::Action::OpenChat(cef.clone()));
    assert!(!browser_visible(&mut app));
    // Closing and reopening offscreen can happen between two frames. A new page must
    // not inherit the selection for the closed one.
    app.run("assistant.browserPane", json!({"chat":agent,"action":"close"}));
    app.run("assistant.browserPane", json!({"chat":agent,"action":"open"}));
    app.act(crate::Action::OpenChat(agent.clone()));
    assert!(!browser_visible(&mut app));
    press_tab(&mut app, "Browser");
    assert!(browser_visible(&mut app));
    app.run("assistant.browserPane", json!({"chat":agent,"action":"close"}));
    assert!(!browser_visible(&mut app));
    assert!(app.session.assistant_browser_pane(&agent).is_none());
    assert!(app.session.assistant_browser_pane(&cef).is_some());
}

#[test]
fn browser_tab_can_send_to_its_chat_without_closing_the_page() {
    use egui::accesskit::Role;
    for (provider, other, width, split) in
        [("cef", "agent-browser", 300, false), ("agent-browser", "cef", 720, false), ("cef", "agent-browser", 720, true)]
    {
        let _dressed = windows::layout::Dressed::new(egui::vec2(1800., 940.), "en");
        let (mut app, ctx) = ready(&format!("browser-composer-{provider}"));
        app.run("ai.scriptWeb", json!({"on":true}));
        app.run("ai.scriptBrowser", json!({"on":true,"endpoint":provider,"alternate":other}));
        app.run("assistant.pane", json!({"on":true,"width":width}));
        app.run("assistant.send", json!({"text":"Open the page"}));
        let chat = app.ui.assistant.chat.clone().unwrap();
        answers(&mut app, &chat, "Ready", &[]);
        let size = windows::layout::SIZE.with(std::cell::Cell::get);
        let tab = named(&ctx, &mut app, size).into_iter().find(|n| n.role == Role::Tab && n.name() == Some("Browser")).unwrap();
        click(&ctx, &mut app, tab.centre().unwrap());
        if width == 720 {
            let split_control = named(&ctx, &mut app, size).into_iter().find(|n| n.name() == Some("Show beside chat")).unwrap();
            if split {
                click(&ctx, &mut app, split_control.centre().unwrap());
            }
        }
        let run = app.session.assistant_browser_pane(&chat).unwrap().run_id();
        app.ui.assistant.draft = "Describe this page".into();
        let nodes = named(&ctx, &mut app, size);
        if !split {
            assert!(nodes.iter().any(|n| n.role == Role::Link && n.name() == Some("Open in Chat · Ready")), "the latest reply opens its chat");
        }
        assert_eq!(nodes.iter().filter(|n| n.name() == Some("Model")).count(), 1);
        assert_eq!(nodes.iter().filter(|n| n.role == Role::Button && n.name() == Some("Send")).count(), 1);
        click_named(&ctx, &mut app, "Send");
        assert!(app.ui.assistant.draft.is_empty());
        assert!(app.session.ai.assistant.asking(&chat).is_some());
        assert_eq!(app.ui.assistant.chat.as_ref(), Some(&chat));
        assert_eq!(app.session.assistant_browser_pane(&chat).unwrap().run_id(), run);
        assert!(named(&ctx, &mut app, size).iter().any(|n| n.name() == Some("Refresh")));
        answers(&mut app, &chat, "Page reviewed", &[("add_task", json!({"title":"Review this page"}))]);
        if !split {
            click_named(&ctx, &mut app, "Open in Chat · Needs your approval");
        }
        assert!(has(&texts(&ctx, &mut app), "Approve"));
        assert_eq!(app.session.assistant_browser_pane(&chat).unwrap().run_id(), run);
    }
}

#[test]
fn the_conversation_switcher_preserves_drafts_and_shows_background_status() {
    let (mut app, ctx) = ready("assistant-conversation-switcher");
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"First session"}));
    let first = app.ui.assistant.chat.clone().unwrap();
    app.ui.assistant.draft = "Draft one".into();
    app.run("assistant.send", json!({"text":"Second session"}));
    let second = app.ui.assistant.chat.clone().unwrap();
    app.ui.assistant.draft = "Draft two".into();
    answers(&mut app, &first, "", &[("add_task", json!({"title":"Check figures"}))]);
    click_named(&ctx, &mut app, "Conversations");
    assert!(has(&texts(&ctx, &mut app), "Second session · Still going"));
    click_named(&ctx, &mut app, "First session · Needs your approval");
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&first));
    assert_eq!(app.ui.assistant.draft, "Draft one");
    assert!(has(&texts(&ctx, &mut app), "Approve"));
    answers(&mut app, &second, "Verified", &[]);
    click_named(&ctx, &mut app, "Conversations");
    click_named(&ctx, &mut app, "Second session · Completed");
    assert_eq!(app.ui.assistant.draft, "Draft two");
}

#[test]
fn the_conversation_switcher_identifies_a_scheduled_run_and_its_failure() {
    let (mut app, ctx) = ready("assistant-conversation-switcher-schedule");
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Foreground session"}));
    let foreground = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &foreground, "Ready", &[]);
    let day = NOW.div_euclid(86_400) * 86_400;
    app.session.set_clock(day + 7 * 3600, 0);
    app.session.run("automation.save", &json!({"name":"Morning check","job":"Review tasks","when":{"kind":"daily","at":"08:00"}})).unwrap();
    app.session.set_clock(day + 8 * 3600, 0);
    app.session.tick();
    let scheduled = app.session.ai.assistant.heads().find(|head| head.title == "Morning check").unwrap().id.clone();
    click_named(&ctx, &mut app, "Conversations");
    assert!(has(&texts(&ctx, &mut app), "Morning check · Schedule · Still going"));
    let id = app.session.ai.assistant.asking(&scheduled).unwrap();
    app.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: None, error: Some("Model unavailable".into()) } });
    click_named(&ctx, &mut app, "Morning check · Schedule · Failed");
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&scheduled));
}

#[test]
fn keyboard_can_page_the_conversation_switcher_and_return_to_the_composer() {
    let size = egui::vec2(1000., 760.);
    let _dressed = windows::layout::Dressed::new(size, "en");
    let (mut app, ctx) = ready("assistant-conversation-switcher-keyboard");
    app.run("view.folderPane", json!({"minimized":true}));
    app.run("assistant.pane", json!({"on":true,"width":300}));
    for i in 0..6 {
        app.run("assistant.send", json!({"text":format!("Session {i}")}));
        let chat = app.ui.assistant.chat.clone().unwrap();
        answers(&mut app, &chat, "Ready", &[]);
    }
    let press = |app: &mut MailApp, k| {
        let down = key(k, egui::Modifiers::NONE);
        let mut up = down.clone();
        if let egui::Event::Key { pressed, .. } = &mut up {
            *pressed = false;
        }
        frame(&ctx, app, vec![down, up]);
    };
    let activate = |app: &mut MailApp, label: &str| {
        for _ in 0..150 {
            let tree = sized_frame(&ctx, app, size, vec![]).platform_output.accesskit_update.unwrap();
            if tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.label() == Some(label)) {
                press(app, egui::Key::Enter);
                return;
            }
            press(app, egui::Key::Tab);
        }
        panic!("keyboard did not reach {label}");
    };
    activate(&mut app, "Conversations");
    activate(&mut app, "Next");
    activate(&mut app, "Session 0 · Completed");
    frame(&ctx, &mut app, vec![egui::Event::Text("Restored".into())]);
    assert_eq!(app.ui.assistant.draft, "Restored");
    assert_eq!(app.session.ai.assistant.chat(app.ui.assistant.chat.as_ref().unwrap()).unwrap().title, "Session 0");
}

/// The Browser tab, pressed while scripts may not use the internet, says what to turn on rather
/// than doing nothing; with it on, the chat's browser opens.
#[test]
fn the_browser_tab_says_what_to_turn_on_when_pages_cant_open() {
    let (mut app, ctx) = ready("browser-tab-web-off");
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef","alternate":"agent-browser"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Open the sample page"}));
    let chat = app.ui.assistant.chat.clone().unwrap();
    frame(&ctx, &mut app, vec![]);
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let browser_tab = |ctx: &egui::Context, app: &mut MailApp| {
        named(ctx, app, size)
            .into_iter()
            .find(|n| n.role == egui::accesskit::Role::Tab && n.name() == Some("Browser"))
            .and_then(|n| n.centre())
            .unwrap()
    };
    let at = browser_tab(&ctx, &mut app);
    click(&ctx, &mut app, at);
    frame(&ctx, &mut app, vec![]);
    assert!(app.session.assistant_browser_pane(&chat).is_none());
    let said = app.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert!(said.contains("Allow scripts to use the internet"), "{said}");
    app.run("ai.scriptWeb", json!({"on":true}));
    let at = browser_tab(&ctx, &mut app);
    click(&ctx, &mut app, at);
    frame(&ctx, &mut app, vec![]);
    assert!(app.session.assistant_browser_pane(&chat).is_some());
}
