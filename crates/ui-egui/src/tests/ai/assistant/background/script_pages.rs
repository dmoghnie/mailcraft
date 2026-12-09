//! A script's page closed by the person while its step is pending: the chat's card for the
//! script says the page was closed.
use super::*;
use mailcraft_engine::model::{AiWork, Job, job::BrowserResult};

#[test]
fn closing_a_script_page_while_its_step_is_pending_shows_the_closed_outcome_on_its_card() {
    let (mut app, ctx) = ready("assistant-script-page-closed");
    let id = app.session.prefs.ai.profiles[0].id.clone();
    app.run("ai.saveProfile", json!({"id":id,"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small","scripts":true}));
    app.run("ai.allow", json!({"account":"sample","reach":"off"}));
    app.run(
        "script.save",
        json!({"name":"read_sources","about":"Read the sources page","code":r#"browser(#{action:"read_title",session:"chat",page:"sources"})"#}),
    );
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Read the sources"}));
    let chat = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &chat, "", &[("read_sources", json!({}))]);
    let (request, page) = app
        .session
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Browser { id, run, .. } } => Some((id, run)),
            _ => None,
        })
        .unwrap();
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.session.assistant_browser_pane(&chat).map(|p| p.run_id()), Some(page));
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let browser = named(&ctx, &mut app, size).into_iter().find(|n| n.role == egui::accesskit::Role::Tab && n.name() == Some("Browser")).unwrap();
    click(&ctx, &mut app, browser.centre().unwrap());
    click_named(&ctx, &mut app, "Close tab");
    assert!(app.session.assistant_browser_pane(&chat).is_none());
    // The worker's late answer for the closed page changes nothing.
    app.session.apply(MailEvent::Ai { done: AiDone::Browser { id: request, result: BrowserResult(Ok(json!("late title"))) } });
    frame(&ctx, &mut app, vec![]);
    let shown = texts(&ctx, &mut app);
    assert!(has(&shown, "Couldn't be done") && has(&shown, "The browser page was closed."), "{shown:?}");
    assert!(!has(&shown, "late title"), "{shown:?}");
}
