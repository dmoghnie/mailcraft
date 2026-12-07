//! Browser lookup recovery through the transcript controls.
use super::*;

#[test]
fn retrying_a_background_lookup_from_its_transcript_keeps_the_other_chat_intact() {
    use mailcraft_engine::model::{
        AiWork, Job,
        job::{BrowserAction, BrowserPaneAction, BrowserResult},
    };
    let (mut app, ctx) = ready("assistant-browser-recovery-transcript");
    let id = app.session.prefs.ai.profiles[0].id.clone();
    app.run("ai.saveProfile", json!({"id":id,"name":"Local","api":"openAi","url":"http://localhost:11434/v1","model":"small","scripts":true}));
    app.run("ai.allow", json!({"account":"sample","reach":"off"}));
    app.run(
        "script.save",
        json!({"name":"lookup_page","about":"Find the page","code":r#"browser(#{action:"navigate",url:"https://example.test/start"})"#}),
    );
    app.run("ai.scriptWeb", json!({"on":true}));
    app.run("ai.scriptBrowser", json!({"on":true,"endpoint":"cef"}));
    app.run("assistant.pane", json!({"on":true}));
    app.run("assistant.send", json!({"text":"Read the page"}));
    let first = app.ui.assistant.chat.clone().unwrap();
    app.run("assistant.send", json!({"text":"Another question"}));
    let other = app.ui.assistant.chat.clone().unwrap();
    answers(&mut app, &first, "", &[("lookup_page", json!({}))]);
    let id = app
        .session
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Browser { id, .. } } => Some(id),
            _ => None,
        })
        .unwrap();
    app.session.apply(MailEvent::Ai { done: AiDone::Browser { id, result: BrowserResult(Err("unavailable".into())) } });
    frame(&ctx, &mut app, vec![]);
    assert_eq!(app.ui.assistant.chat.as_ref(), Some(&other));
    app.act(crate::Action::OpenChat(first.clone()));
    let submitted = Jobs::default();
    app.backend = Box::new(submitted.clone());
    click_named(&ctx, &mut app, "Retry navigation");
    let id = submitted
        .take()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Browser { id, action: BrowserAction::Pane { input: BrowserPaneAction::Navigate { url } }, .. } }
                if url == "https://example.test/start" =>
            {
                Some(id)
            }
            _ => None,
        })
        .unwrap();
    app.session.apply(MailEvent::Ai {
        done: AiDone::Browser { id, result: BrowserResult(Ok(json!({"image":"","title":"Recovered page","url":"https://example.test/final"}))) },
    });
    let shown = texts(&ctx, &mut app);
    assert!(has(&shown, "Recovered page") && has(&shown, "https://example.test/final"));
    assert!(app.session.ai.assistant.asking(&other).is_some());
}
