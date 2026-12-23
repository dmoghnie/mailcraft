//! A form an MCP server asks the person to fill in while its tool runs for a chat: the window
//! opens it as it waits, in light, dark and German; Send says what doesn't fit under each field
//! and sends nothing until all fit; Decline and closing answer at once; and it closes itself once
//! the server stops waiting.

use super::*;
use crate::dialogs::{Dialog, ElicitTyped};
use mailcraft_engine::model::{Job, McpAction, McpAnswer, McpAsk, McpDone, McpField, McpFieldKind, McpTool, McpWork};

/// A chat whose model called the tracker server's `log_time`, waiting on it: the app, the
/// context, the server's id and the call's.
fn calling(name: &str) -> (MailApp, egui::Context, String, u64) {
    let (mut a, ctx) = ready(name);
    a.run("mcpServer.save", json!({"name": "tracker", "command": "tracker-mcp", "on": true}));
    let server = a.session.prefs.ai.mcp.first().expect("saved").id.clone();
    let tool = McpTool { name: "log_time".into(), read_only: true, schema: json!({"type": "object"}), ..McpTool::default() };
    a.session.apply(MailEvent::Mcp { done: McpDone::Listed { server: server.clone(), tools: vec![tool], error: None } });
    // The person always allows that tool: it's called at once (a server's word isn't enough).
    a.run("assistant.allow", json!({"action": {"kind": "mcpTool", "server": "tracker", "tool": "log_time"}, "accounts": "all"}));
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Log my time on the shot list"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    a.session.take_jobs();
    answers(&mut a, &chat, "", &[("call_mcp_tool", json!({"server": "tracker", "tool": "log_time", "args": {}}))]);
    let call = a
        .session
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Mcp { work: McpWork::Call { id, .. } } => Some(id),
            _ => None,
        })
        .expect("the tool called");
    (a, ctx, server, call)
}

/// The tracker asks which project, and how many hours.
fn ask(a: &mut MailApp, server: &str, call: u64, ask: u64) {
    let choice = McpFieldKind::Choice { options: vec!["lantern".into(), "harbour".into()], names: vec!["Lantern".into(), "Harbour".into()] };
    let hours = McpFieldKind::Number { integer: true, min: Some(0.into()), max: Some(80.into()) };
    let fields = vec![
        McpField { name: "project".into(), title: "Project".into(), kind: choice, required: true, ..McpField::default() },
        McpField { name: "hours".into(), title: "Hours".into(), about: "This week".into(), kind: hours, ..McpField::default() },
    ];
    let question = McpAsk::Elicit { message: "Which project is this time for?".into(), fields };
    a.session.apply(MailEvent::Mcp { done: McpDone::Asked { id: call, server: server.into(), ask, question } });
}

/// The answers sent to the server since last looked at.
fn answers_sent(a: &mut MailApp, jobs: &crate::tests::Jobs) -> Vec<(u64, McpAnswer)> {
    jobs.take()
        .into_iter()
        .chain(a.session.take_jobs())
        .filter_map(|j| match j {
            Job::Mcp { work: McpWork::Answer { ask, answer } } => Some((ask, answer)),
            _ => None,
        })
        .collect()
}

/// The form open, to type into.
fn form(a: &mut MailApp) -> &mut crate::dialogs::ElicitForm {
    match a.ui.dialog.as_mut() {
        Some(Dialog::Elicit(f)) => f,
        other => panic!("the form isn't open: {other:?}"),
    }
}

#[test]
fn a_servers_form_is_asked_in_the_window_and_checked_before_it_goes() {
    let (mut a, ctx, server, call) = calling("assistant-mcp-form");
    let jobs = crate::tests::Jobs::default();
    a.backend = Box::new(jobs.clone());
    ask(&mut a, &server, call, 3);
    frame(&ctx, &mut a, vec![]);
    let t = texts(&ctx, &mut a);
    for said in ["tracker asks you", "Which project is this time for?", "Project *", "Hours", "This week", "Never type a password here", "Decline"] {
        assert!(has(&t, said), "{said}: {t:?}");
    }
    click_named(&ctx, &mut a, "Send");
    assert!(has(&texts(&ctx, &mut a), "Fill this in"), "the choice is required");
    assert!(answers_sent(&mut a, &jobs).is_empty(), "nothing goes until it fits");
    form(&mut a).typed = vec![ElicitTyped::Choice(Some(1)), ElicitTyped::Text("six".into())];
    click_named(&ctx, &mut a, "Send");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Not a number") && !has(&t, "Fill this in"), "{t:?}");
    form(&mut a).typed[1] = ElicitTyped::Text("6".into());
    click_named(&ctx, &mut a, "Send");
    let sent = McpAnswer::Elicited { action: McpAction::Accept, content: json!({"project": "harbour", "hours": 6}) };
    assert_eq!(answers_sent(&mut a, &jobs), [(3, sent)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "answered, it closed: {:?}", a.ui.dialog);
    // Declined: nothing typed goes.
    ask(&mut a, &server, call, 4);
    frame(&ctx, &mut a, vec![]);
    form(&mut a).typed[0] = ElicitTyped::Choice(Some(0));
    click_named(&ctx, &mut a, "Decline");
    assert_eq!(answers_sent(&mut a, &jobs), [(4, McpAnswer::Elicited { action: McpAction::Decline, content: serde_json::Value::Null })]);
    // Closed with Escape: put aside.
    ask(&mut a, &server, call, 5);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::Elicit(_))));
    frame(&ctx, &mut a, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(answers_sent(&mut a, &jobs), [(5, McpAnswer::Elicited { action: McpAction::Cancel, content: serde_json::Value::Null })]);
    assert!(a.ui.dialog.is_none(), "{:?}", a.ui.dialog);
    // The server stopped waiting: it closes itself, nothing sent.
    ask(&mut a, &server, call, 6);
    frame(&ctx, &mut a, vec![]);
    a.session.apply(MailEvent::Mcp { done: McpDone::Called { id: call, result: Some(json!("logged")), error: None } });
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none() && answers_sent(&mut a, &jobs).is_empty(), "{:?}", a.ui.dialog);
}

/// Drawn in light and dark, and in German, without trouble; its date boxes say how a day is
/// written in the window's language, as every date box does (it said `YYYY-MM-DD` in German).
#[test]
fn a_servers_form_is_drawn_light_dark_and_in_german() {
    let (mut a, ctx, server, call) = calling("assistant-mcp-form-looks");
    let date = |format: &str| McpFieldKind::Text { min: None, max: None, format: Some(format.into()) };
    let fields = vec![
        McpField { name: "due".into(), title: "Due".into(), kind: date("date"), ..McpField::default() },
        McpField { name: "starts".into(), title: "Starts".into(), kind: date("date-time"), ..McpField::default() },
    ];
    let question = McpAsk::Elicit { message: "When is it due?".into(), fields };
    a.session.apply(MailEvent::Mcp { done: McpDone::Asked { id: call, server: server.clone(), ask: 3, question } });
    for dark in [Some(false), Some(true)] {
        a.ui.dark = dark;
        frame(&ctx, &mut a, vec![]);
        assert!(has(&texts(&ctx, &mut a), "tracker asks you"), "dark: {dark:?}");
    }
    a.ui.language = "de".into();
    frame(&ctx, &mut a, vec![]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "tracker fragt Sie") && has(&t, "Geben Sie hier niemals ein Kennwort ein"), "{t:?}");
    assert!(t.iter().any(|w| w == "JJJJ-MM-TT") && t.iter().any(|w| w == "JJJJ-MM-TTTHH:MM"), "{t:?}");
    assert!(!t.iter().any(|w| w.contains("YYYY")), "{t:?}");
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
