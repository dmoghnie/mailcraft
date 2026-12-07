//! Keyboard switching, chat ownership and focus with two pages in each chat.
use super::*;
use mailcraft_engine::model::{AiWork, Job, job::BrowserResult};

fn title_page(app: &mut MailApp, ctx: &egui::Context, jobs: &crate::tests::Jobs, chat: &str, title: &str) -> u64 {
    frame(ctx, app, vec![]);
    let run = app.session.assistant_browser_pane(chat).unwrap_or_else(|| panic!("page missing for {chat}: {title}")).run_id();
    for _ in 0..5 {
        for job in jobs.take() {
            if let Job::Ai { work: AiWork::Browser { id, run: owner, .. } } = job
                && owner == run
            {
                let result = json!({"title":title,"url":"https://fixture.example/sample","image":""});
                app.session.apply(MailEvent::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(result)) } });
            }
        }
        frame(ctx, app, vec![]);
    }
    assert_eq!(app.session.assistant_browser_pane(chat).unwrap().page_title(), Some(title));
    run
}

#[test]
fn switching_two_chats_restores_named_pages_and_closing_returns_keyboard_focus() {
    for (window, pane) in [(1280., 300), (1800., 720)] {
        let size = egui::vec2(window, 900.);
        let _dressed = windows::layout::Dressed::new(size, "en");
        let (mut app, ctx) = ready(&format!("assistant-two-chat-pages-{pane}"));
        app.run("ai.scriptWeb", json!({"on":true}));
        app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef","alternate":"agent-browser"}));
        app.run("assistant.pane", json!({"on":true,"width":pane}));
        let jobs = crate::tests::Jobs::default();
        app.backend = Box::new(jobs.clone());
        let mut chats = Vec::new();
        for (task, draft, titles, alt) in [
            ("First task", "Remember pears", ["Orchard fruit inventory for Monday", "Orchard delivery schedule"], false),
            ("Second task", "Remember receipts", ["Invoices for the recent shipment", "Payment receipt"], true),
        ] {
            app.run("assistant.send", json!({"text":task,"alternateBrowser":alt}));
            let chat = app.ui.assistant.chat.clone().unwrap();
            answers(&mut app, &chat, "Ready", &[]);
            app.ui.assistant.draft = draft.into();
            let browser =
                named(&ctx, &mut app, size).into_iter().find(|n| n.role == egui::accesskit::Role::Tab && n.name() == Some("Browser")).unwrap();
            click(&ctx, &mut app, browser.centre().unwrap());
            let first = title_page(&mut app, &ctx, &jobs, &chat, titles[0]);
            click_named(&ctx, &mut app, "New tab");
            let second = title_page(&mut app, &ctx, &jobs, &chat, titles[1]);
            assert_ne!(first, second);
            chats.push((chat, draft, titles, first, second));
        }
        for (chat, draft, titles, first, second) in &chats {
            app.act(crate::Action::OpenChat(chat.clone()));
            frame(&ctx, &mut app, vec![]);
            assert_eq!(app.ui.assistant.draft, *draft);
            assert_eq!(app.session.assistant_browser_pane(chat).unwrap().run_id(), *second);
            let focused = |app: &mut MailApp, label: &str| {
                let tree = sized_frame(&ctx, app, size, vec![]).platform_output.accesskit_update.unwrap();
                assert!(tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.label() == Some(label)), "focus should be on {label}");
            };
            frame(&ctx, &mut app, vec![key(egui::Key::Tab, egui::Modifiers::CTRL)]);
            assert_eq!(app.session.assistant_browser_pane(chat).unwrap().run_id(), *first);
            focused(&mut app, &titles[0].chars().take(32).collect::<String>());
            click_named(&ctx, &mut app, "Close tab");
            assert_eq!(app.session.assistant_browser_pane(chat).unwrap().run_id(), *second);
            focused(&mut app, titles[1]);
            click_named(&ctx, &mut app, "Close tab");
            assert!(app.session.assistant_browser_pane(chat).is_none());
            focused(&mut app, "Chat");
            assert_eq!(app.ui.assistant.draft, *draft);
        }
    }
}
