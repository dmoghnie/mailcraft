//! A form an MCP server asks the person to fill in while its tool runs: kept for the window in a
//! chat the person is in, answered with `assistant.mcpAnswer` once what was typed fits the form,
//! the person's alone; put aside at once in an automation's run, one arriving mail started, for
//! a server the person stopped asking them, and with no window; gone with the call.

use super::*;
use mailcraft_model::{McpAction, McpAnswer, McpAsk, McpField, McpFieldKind, Summary};

/// A form of a required choice of project and a whole number of hours, from 0 to 80.
fn form() -> McpAsk {
    let choice = McpFieldKind::Choice { options: vec!["lantern".into(), "harbour".into()], names: vec!["Lantern".into(), "Harbour".into()] };
    let hours = McpFieldKind::Number { integer: true, min: Some(0.into()), max: Some(80.into()) };
    let fields = vec![
        McpField { name: "project".into(), title: "Project".into(), kind: choice, required: true, ..McpField::default() },
        McpField { name: "hours".into(), title: "Hours".into(), kind: hours, ..McpField::default() },
    ];
    McpAsk::Elicit { message: "Which project?".into(), fields }
}

/// The answers queued for what servers asked, each with its ask.
fn answered(s: &mut Session) -> Vec<(u64, McpAnswer)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Mcp { work: McpWork::Answer { ask, answer } } => Some((ask, answer)),
            _ => None,
        })
        .collect()
}

fn put_aside(ask: u64) -> (u64, McpAnswer) {
    (ask, McpAnswer::Elicited { action: McpAction::Cancel, content: Value::Null })
}

/// In a chat the person began, the form waits for the window, nothing answered yet; what's
/// typed is checked against it (a missing choice, a fraction of an hour, a field it hasn't are
/// refused) before the answer goes; declined, nothing typed goes; an answer for a form that's
/// gone is refused when it would send, quiet when it wouldn't.
#[test]
fn a_form_waits_for_the_person_and_their_answer_is_checked() {
    let (mut s, c, call) = calling("mcp-form");
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 3, question: form() } });
    assert!(answered(&mut s).is_empty(), "it waits for the person");
    let waiting: Vec<_> = s.mcp_forms().map(|f| (f.ask, f.chat.clone(), f.server.clone(), f.message.clone())).collect();
    assert_eq!(waiting, [(3, c.clone(), "notes".to_string(), "Which project?".to_string())]);
    let answer = |s: &mut Session, action: &str, content: Value| {
        s.run("assistant.mcpAnswer", &json!({"chat": c, "ask": 3, "action": action, "content": content})).map_err(|e| e.to_string())
    };
    for (content, why) in [
        (json!({"hours": 4}), "Project: fill this in"),
        (json!({"project": "elsewhere"}), "not one of the choices"),
        (json!({"project": "lantern", "hours": 2.5}), "not a whole number"),
        (json!({"project": "lantern", "hours": 99}), "too large"),
        (json!({"project": "lantern", "password": "x"}), "no field password"),
        (json!("lantern"), "an object"),
    ] {
        let e = answer(&mut s, "accept", content.clone()).unwrap_err();
        assert!(e.contains(why), "{content}: {e}");
    }
    assert!(answered(&mut s).is_empty(), "nothing goes until it fits");
    assert!(s.run("assistant.mcpAnswer", &json!({"chat": "c-other", "ask": 3, "action": "accept", "content": {"project": "lantern"}})).is_err());
    answer(&mut s, "accept", json!({"project": "harbour", "hours": 6})).unwrap();
    let sent = McpAnswer::Elicited { action: McpAction::Accept, content: json!({"project": "harbour", "hours": 6}) };
    assert_eq!(answered(&mut s), [(3, sent)]);
    assert_eq!(s.mcp_forms().count(), 0);
    assert!(answer(&mut s, "accept", json!({"project": "harbour"})).unwrap_err().contains("no longer waits"));
    assert_eq!(answer(&mut s, "cancel", Value::Null).unwrap()["gone"], true);
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 4, question: form() } });
    s.run("assistant.mcpAnswer", &json!({"chat": c, "ask": 4, "action": "decline", "content": {"project": "secret"}})).unwrap();
    assert_eq!(answered(&mut s), [(4, McpAnswer::Elicited { action: McpAction::Decline, content: Value::Null })], "nothing typed goes");
    // Gone with the call: it waited no longer.
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 5, question: form() } });
    s.apply(Event::Mcp { done: McpDone::Called { id: call, result: Some(json!("logged")), error: None } });
    assert_eq!(s.mcp_forms().count(), 0);
}

/// No one is asked where no one may be: an automation's run, a run arriving mail started, a
/// server the person stopped asking them, MailCraft with no window. Each form is put aside at
/// once.
#[test]
fn a_form_no_one_may_be_asked_is_put_aside() {
    // A server the person stopped asking them.
    let (mut s, _, call) = calling("mcp-form-off");
    s.run("mcpServer.save", &json!({"id": "m1", "name": "notes", "command": "notes-mcp", "askPerson": false})).unwrap();
    assert!(!s.prefs.ai.mcp[0].lets().ask_person, "the server isn't told it may ask");
    s.take_jobs();
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 1, question: form() } });
    assert_eq!(answered(&mut s), [put_aside(1)]);
    // No window: what waits, and what comes.
    let (mut s, _, call) = calling("mcp-form-unattended");
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 1, question: form() } });
    s.assistant_unattended();
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 2, question: form() } });
    assert_eq!(answered(&mut s), [put_aside(1), put_aside(2)]);
    assert_eq!(s.mcp_forms().count(), 0);
    // An automation's run, and one arriving mail started.
    for (name, by_mail) in [("mcp-form-automation", false), ("mcp-form-mail", true)] {
        let mut s = ready(name);
        notes_server(&mut s);
        let when = if by_mail { json!({"kind": "arrives"}) } else { json!({"kind": "daily", "days": [0]}) };
        s.run("automation.save", &json!({"name": "Notes", "job": "Look in my notes", "when": when})).unwrap();
        // Always allowed in that automation, as it is in chats.
        let tool = json!({"kind": "mcpTool", "server": "notes", "tool": "find_note"});
        s.run("assistant.allow", &json!({"action": tool, "accounts": "all", "source": {"kind": "automation", "name": "Notes"}})).unwrap();
        s.take_jobs();
        let chat = if by_mail {
            arrives(&mut s, 901, "Shot list");
            s.ai.assistant.heads().next().map(|h| h.id.clone()).unwrap()
        } else {
            s.run("automation.run", &json!({"name": "Notes"})).unwrap()["chat"].as_str().unwrap().to_string()
        };
        assert_eq!(s.ai.assistant.chat(&chat).map(|c| c.started_by_mail), Some(by_mail));
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "notes", "tool": "find_note", "args": {}}))]);
        if by_mail {
            // No rule is used there and nobody is asked: no tool is called, so no form comes.
            assert!(mcp_calls(&mut s).is_empty(), "nothing is called in a run arriving mail started");
            continue;
        }
        let call = mcp_calls(&mut s).first().map(|c| c.0).expect("called");
        s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 7, question: form() } });
        assert_eq!(answered(&mut s), [put_aside(7)], "{name}");
        assert_eq!(s.mcp_forms().count(), 0, "{name}");
    }
}

/// Filling in a form is the person's alone: an AI agent can't, even let ask to run commands,
/// nor MailCraft's own AI through its commands.
#[test]
fn an_agent_never_fills_in_a_form() {
    let (mut s, c, _) = calling("mcp-form-agent");
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    let params = json!({"chat": c, "ask": 1, "action": "accept", "content": {}});
    let refused = s.agent_may_run("assistant.mcpAnswer", &params).unwrap_err();
    assert!(refused.contains("Only the person using MailCraft fills in a form"), "{refused}");
    assert!(s.agent_command("assistant.mcpAnswer").is_err(), "not one MailCraft's AI may propose");
}

/// A message arriving in the sample Inbox, unread, as uid `uid`, with `subject`.
fn arrives(s: &mut Session, uid: u32, subject: &str) {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    m.key.uid = uid;
    m.subject = subject.into();
    m.from = mailcraft_model::EmailAddress::new("Print Shop", "billing@print.example");
    m.message_id = format!("<arrived-{uid}@print.example>");
    (m.flags.seen, m.flags.answered, m.bulk, m.date) = (false, false, false, s.clock.now);
    file_in(s, m, None);
}

/// A chat stopped, or deleted, takes its forms with it: each is put aside, the server told so,
/// so the window doesn't go on asking the person for a chat they stopped.
#[test]
fn a_chat_stopped_or_deleted_puts_its_forms_aside() {
    for (name, command) in [("mcp-form-stop", "assistant.stop"), ("mcp-form-delete", "assistant.delete")] {
        let (mut s, c, call) = calling(name);
        s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 3, question: form() } });
        assert_eq!(s.mcp_forms().count(), 1, "{name}");
        s.take_jobs();
        s.run(command, &json!({"chat": c})).unwrap();
        assert_eq!(answered(&mut s), [put_aside(3)], "{name}");
        assert_eq!(s.mcp_forms().count(), 0, "{name}");
    }
}
