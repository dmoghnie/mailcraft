//! UI tests: the agents' store in the open window. A session made, a conversation started, a
//! message sent and one acknowledged each wait for the person, a message shown without the
//! session's credential; File › Info lists the agents' runs and opens one's events, its
//! conversations and what was said in them, and says how much a run keeps there, a restore
//! asked about first. Its scratch tables, its task board and its named channels are in pieces
//! of their own.

use super::*;
use crate::AgentAnswer;

#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod agent_tables;
mod agent_tasks;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
mod channels;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn session_creation_requires_a_current_decision_for_each_ticket() {
    let (mut app, _) = app("session-create");
    let ask = |app: &mut MailApp| app.agent_request("agents.sessionCreate", &json!({}));
    app.run("options.agents", json!({"on": true}));
    assert!(matches!(ask(&mut app), AgentAnswer::Now(Err(_))));
    app.run("options.agentsRun", json!({"on": true}));
    let AgentAnswer::Asking(first) = ask(&mut app) else { panic!("expected approval request") };
    let AgentAnswer::Asking(second) = ask(&mut app) else { panic!("expected independent approval request") };
    app.agent_decide(second, false, false);
    app.agent_decide(first, true, false);
    let answers = app.agent_decisions();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0].0, second);
    assert!(answers[0].1.is_err());
    assert_eq!(answers[1], (first, Ok(serde_json::Value::Null)));
    let AgentAnswer::Asking(cancelled) = ask(&mut app) else { panic!("expected cancellable request") };
    assert!(app.agent_withdraw(cancelled));
    app.agent_decide(cancelled, true, false);
    assert!(app.agent_decisions().is_empty());
    let AgentAnswer::Asking(third) = ask(&mut app) else { panic!("expected another approval request") };
    app.run("options.agentsRun", json!({"on": false}));
    app.agent_decide(third, true, false);
    assert!(matches!(app.agent_decisions().as_slice(), [(id, Err(_))] if *id == third));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn conversation_creation_validates_participants_before_asking() {
    let (mut app, _) = app("conversation-create");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let ask = |app: &mut MailApp, recipients| {
        app.agent_request(
            "agents.conversationCreate",
            &json!({"session":1,"credential":"00000000-0000-0000-0000-000000000001","recipients":recipients}),
        )
    };
    for invalid in [json!([]), json!([{"credential":"private"}]), json!([0]), json!([1]), json!([2, 2]), json!(vec![1; 32])] {
        assert!(matches!(ask(&mut app, invalid), AgentAnswer::Now(Err(_))));
    }
    let AgentAnswer::Asking(ticket) = ask(&mut app, json!([2, 3])) else { panic!("expected approval") };
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))]);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn agent_message_approval_shows_destination_and_body_and_keeps_credentials_private() {
    let (mut app, _) = app("message-send");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let token = "00000000-0000-0000-0000-000000000001";
    let mut request = json!({"session":1,"credential":token,"conversation":7,"requestId":"retry-key","body":"sample reply","replyTo":2});
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.messageSend", &request) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.params, json!({"session":1,"conversation":7,"body":"sample reply","replyTo":2}));
    assert!(!ask.shown.contains(token));
    app.agent_decide(ticket, false, false);
    assert!(matches!(app.agent_decisions().as_slice(), [(id,Err(_))] if *id == ticket));
    request["replyTo"] = json!("invalid");
    assert!(matches!(app.agent_request("agents.messageSend", &request), AgentAnswer::Now(Err(_))));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn agent_acknowledgement_requires_a_decision_for_the_addressed_cursor() {
    let (mut app, _) = app("message-acknowledge");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let mut request = json!({"session":1,"credential":"00000000-0000-0000-0000-000000000001","conversation":2,"message":3});
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.messageAcknowledge", &request) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.params, json!({"session":1,"conversation":2,"message":3}));
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))]);
    request["message"] = json!(0);
    assert!(matches!(app.agent_request("agents.messageAcknowledge", &request), AgentAnswer::Now(Err(_))));
}

#[test]
fn opening_an_agent_directory_row_requests_only_that_runs_events() {
    let (mut a, _) = app("local-directory-open");
    assert!(a.take_local_directory_request().is_none());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent sessions");
    frame(&ctx, &mut a, vec![]);
    a.session.prefs.agents = true;
    assert!(a.agent_may_picture(&json!({})).is_err());
    let AgentAnswer::Now(Ok(inspect)) = a.agent_request("ui.inspect", &json!({})) else { panic!("inspect failed") };
    assert!(!inspect.to_string().contains("Planner"));
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Runs);
    request
        .reply
        .send(Ok(vec![crate::DirectoryRow::Run { id: 7, title: "Agenda".into(), agent: "Planner".into(), at: 200, started: 100, ended: None }]))
        .ok()
        .unwrap();
    for _ in 0..6 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "#7 Planner Agenda");
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Events(7));
    request.reply.send(Ok(vec![crate::DirectoryRow::Event { id: 11, title: "session.started".into(), at: 100 }])).ok().unwrap();
    assert!(drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0)).iter().any(|text| text == "session.started"));
    click_named(&ctx, &mut a, "Conversations");
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Conversations(7));
    request.reply.send(Ok(vec![crate::DirectoryRow::Conversation { id: 42, group: true, channel: None }])).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Group chat #42");
    let transcript = a.take_local_directory_request().unwrap();
    assert_eq!(transcript.view, crate::DirectoryView::Transcript { session: 7, conversation: 42 });
    let rows = (1..=21)
        .rev()
        .map(|id| crate::DirectoryRow::Message { id, sender: 7, agent: "Planner".into(), body: format!("Fixture message {id}"), reply_to: None })
        .collect();
    transcript.reply.send(Ok(rows)).ok().unwrap();
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 2400.0));
    assert!(drawn.iter().any(|text| text == "Fixture message 21"));
    assert!(!drawn.iter().any(|text| text == "Fixture message 1"));
    assert!(a.agent_may_picture(&json!({})).is_err());
}

#[test]
fn local_agent_storage_displays_usage_and_requires_restore_confirmation() {
    let (mut a, _) = app("local-agent-storage-controls");
    a.take_local_directory_request();
    a.ui.agents.directory.selected = Some((7, "Planner".into()));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent storage");
    frame(&ctx, &mut a, vec![]);
    let req = a.take_local_storage_request().unwrap();
    assert!(matches!(req.work, crate::StorageWork::Usage(7)));
    req.reply.send(Ok(Some(crate::StorageReply { run: 12, agent: 32, run_limit: 100, agent_limit: 300, tables: 0, kept: false }))).ok().unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let text = drawn_strings(&ctx, &mut a, egui::vec2(1280., 1200.));
    assert!(has(&text, "12 / 100 B") && has(&text, "32 / 300 B"), "{text:?}");
    a.ui.agents.directory.storage.confirm = Some("fixture.mailcraft-agents".into());
    frame(&ctx, &mut a, vec![]);
    assert!(a.take_local_storage_request().is_none());
    click_named(&ctx, &mut a, "Cancel");
    assert!(a.take_local_storage_request().is_none());
    a.ui.agents.directory.storage.confirm = Some("fixture.mailcraft-agents".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Restore");
    assert!(matches!(a.take_local_storage_request().unwrap().work, crate::StorageWork::Restore(_)));
}
