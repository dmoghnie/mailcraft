//! UI tests: agents' named channels in the open window. Each change an agent asks for on a
//! channel waits for the person, shown without the session's credential; File › Info lists a
//! channel with the conversations and opens its messages.

use super::*;
use crate::AgentAnswer;
use serde_json::Value;

const TOKEN: &str = "00000000-0000-0000-0000-000000000001";

#[test]
fn channel_requests_are_checked_then_asked_without_the_credential() {
    let (mut app, _) = app("channel-requests");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let base = json!({"session":1,"credential":TOKEN,"channel":"tasks"});
    let with = |fields: Value| {
        let mut request = base.clone();
        for (key, value) in fields.as_object().into_iter().flatten() {
            request[key] = value.clone();
        }
        request
    };
    for (method, invalid) in [
        ("agents.channelCreate", with(json!({"channel":"Tasks"}))),
        ("agents.channelCreate", with(json!({"credential":"short"}))),
        ("agents.channelCreate", with(json!({"publishers":[1]}))),
        ("agents.channelCreate", with(json!({"subscribers":[2, 2]}))),
        ("agents.channelCreate", with(json!({"subscribers":"some"}))),
        // With the owner, 32 listed would be one more than a channel's subscribers.
        ("agents.channelCreate", with(json!({"subscribers":(2..34).collect::<Vec<i64>>()}))),
        ("agents.channelSubscribe", with(json!({"session":0}))),
        ("agents.channelPublish", with(json!({"requestId":"r","body":""}))),
        ("agents.channelPublish", with(json!({"body":"Task 7 is offered"}))),
        ("agents.channelAcknowledge", with(json!({"position":0}))),
    ] {
        assert!(matches!(app.agent_request(method, &invalid), AgentAnswer::Now(Err(_))), "{method}: {invalid}");
    }
    // Reading goes to the agents' store, never through the window.
    assert!(matches!(app.agent_request("agents.channelRead", &with(json!({"limit":8}))), AgentAnswer::Now(Err(_))));

    let create = with(json!({"publishers":"everyone","subscribers":[2, 3]}));
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.channelCreate", &create) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.label, "Create an agent channel");
    assert_eq!(ask.params, json!({"session":1,"channel":"tasks","publishers":"everyone","subscribers":[2, 3]}));
    assert!(!ask.shown.contains(TOKEN));
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(Value::Null))]);

    let publish = with(json!({"requestId":"offer-7","body":"Task 7 is offered"}));
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.channelPublish", &publish) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.params, json!({"session":1,"channel":"tasks","body":"Task 7 is offered"}));
    app.agent_decide(ticket, false, false);
    assert!(matches!(app.agent_decisions().as_slice(), [(id, Err(_))] if *id == ticket));

    for (method, fields) in
        [("agents.channelSubscribe", json!({})), ("agents.channelUnsubscribe", json!({})), ("agents.channelAcknowledge", json!({"position":3}))]
    {
        let AgentAnswer::Asking(ticket) = app.agent_request(method, &with(fields)) else { panic!("{method}: expected approval") };
        app.agent_decide(ticket, true, false);
        assert_eq!(app.agent_decisions(), vec![(ticket, Ok(Value::Null))], "{method}");
    }

    // Not let ask to run commands: refused at once.
    app.run("options.agentsRun", json!({"on": false}));
    assert!(matches!(app.agent_request("agents.channelSubscribe", &base), AgentAnswer::Now(Err(_))));
}

#[test]
fn a_channels_activity_is_noted_by_its_ids_alone() {
    let (mut app, _) = app("channel-activity");
    app.agent_channel_message(3, 17);
    assert!(app.agents_log().any(|line| line.what == "agent.channel.3.17"));
}

#[test]
fn a_channel_is_listed_with_the_conversations_and_opens_its_messages() {
    let (mut a, _) = app("channel-directory");
    a.take_local_directory_request();
    a.ui.agents.directory.selected = Some((7, "#7 Planner Agenda".into()));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent sessions");
    frame(&ctx, &mut a, vec![]);
    a.take_local_directory_request();
    click_named(&ctx, &mut a, "Conversations");
    let request = a.take_local_directory_request().unwrap();
    assert_eq!(request.view, crate::DirectoryView::Conversations(7));
    let rows = vec![
        crate::DirectoryRow::Conversation { id: 43, group: true, channel: Some("tasks".into()) },
        crate::DirectoryRow::Conversation { id: 42, group: true, channel: None },
    ];
    request.reply.send(Ok(rows)).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(has(&drawn, "Group chat #42"), "{drawn:?}");
    click_named(&ctx, &mut a, "Channel tasks");
    let transcript = a.take_local_directory_request().unwrap();
    assert_eq!(transcript.view, crate::DirectoryView::Transcript { session: 7, conversation: 43 });
    let rows = vec![crate::DirectoryRow::Message { id: 90, sender: 8, agent: "Reviewer".into(), body: "Task 7 is offered".into(), reply_to: None }];
    transcript.reply.send(Ok(rows)).ok().unwrap();
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(drawn.iter().any(|text| text == "Task 7 is offered"), "{drawn:?}");
}
