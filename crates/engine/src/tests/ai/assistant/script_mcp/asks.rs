//! What an MCP server asks while its tool runs for a chat: a model's answer only when the person
//! let that server ask (off at first), from the model for quick decisions or the first of its
//! fallbacks every account in the chat lets the mail go to, never a cloud model for a server
//! let ask local models alone (nor a cloud fallback when the local one fails); counted against
//! the chat's reply and recorded without its words.

use super::*;
use mailcraft_model::{AiEndpoint, McpAnswer, McpAsk, McpTurn};

/// What the server asks: a model's answer to "Sum up the shot list".
fn sample() -> McpAsk {
    McpAsk::Sample { system: "Be brief".into(), turns: vec![McpTurn { assistant: false, text: "Sum up the shot list".into() }], max_tokens: 200 }
}

/// The answers queued for what servers asked, each with its ask.
fn answers(s: &mut Session) -> Vec<(u64, McpAnswer)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Mcp { work: McpWork::Answer { ask, answer } } => Some((ask, answer)),
            _ => None,
        })
        .collect()
}

/// The models asked, each question's id, server and model.
fn models_asked(s: &mut Session) -> Vec<(u64, AiEndpoint, AiChat)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: mailcraft_model::AiWork::Ask { id, endpoint, chat, .. } } => Some((id, endpoint, chat)),
            _ => None,
        })
        .collect()
}

/// A chat holding a message of the sample account, its script waiting for a call to the notes
/// server: the chat's id and the call's.
fn calling_with_mail(name: &str) -> (Session, String, u64) {
    let mut s = ready(name);
    scripts_on(&mut s);
    notes_server(&mut s);
    let story = id_of(&s, STORYBOARD);
    let context = json!([{"kind": "message", "id": story}]);
    let c = s.run("assistant.send", &json!({"text": "Note what's asked here", "context": context})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": r#"mcp("notes", "find_note", #{words: "frames"})"#}))]);
    let called = mcp_calls(&mut s);
    assert_eq!(called.len(), 1, "{called:?}");
    (s, c, called[0].0)
}

/// Let the notes server (`m1`) ask models: `how` is `off`, `localModels` or `anyModel`.
fn let_sample(s: &mut Session, how: &str) {
    s.run("mcpServer.save", &json!({"id": "m1", "name": "notes", "command": "notes-mcp", "sampling": how})).unwrap();
    s.take_jobs();
}

/// A server isn't let ask MailCraft's models at first: the connection tells it nothing of
/// them, and what it asks is refused, no model asked. Let ask, its question goes to the model
/// for quick decisions, told it answers a server; the answer goes back to that server alone,
/// counted against the chat's reply and recorded as the server's, without its words.
#[test]
fn a_server_asks_a_model_only_once_let() {
    let (mut s, c, call) = calling("mcp-sample");
    assert_eq!(s.prefs.ai.mcp[0].lets(), mailcraft_model::McpLets { sampling: false, ask_person: true }, "off at first");
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 5, question: sample() } });
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { .. })), "no model asked: {jobs:?}");
    let refused = jobs.iter().find_map(|j| match j {
        Job::Mcp { work: McpWork::Answer { ask: 5, answer: McpAnswer::Refused { why } } } => Some(why.clone()),
        _ => None,
    });
    assert!(refused.is_some_and(|w| w.contains("hasn't let")), "{jobs:?}");
    s.run("mcpServer.save", &json!({"id": "m1", "name": "notes", "command": "notes-mcp", "sampling": "localModels"})).unwrap();
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::Mcp { work: McpWork::Close { .. } })), "connected again, letting it: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, Job::Mcp { work: McpWork::List { lets, .. } } if lets.sampling)), "{jobs:?}");
    assert_eq!(s.run("mcpServer.list", &json!({})).unwrap()["servers"][0]["sampling"], "localModels");
    let before = s.ai_traces(Some(&c))[0].read;
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 6, question: sample() } });
    let asked = models_asked(&mut s);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (q, endpoint, question) = &asked[0];
    assert_eq!(endpoint.model, "llama3.2");
    assert!(question.system.contains("goes back to that server alone") && question.system.ends_with("Be brief"), "{}", question.system);
    assert_eq!((question.turns.len(), question.turns[0].text.as_str(), question.max_tokens), (1, "Sum up the shot list", 200));
    assert!(question.tools.is_empty(), "a server's question calls no tool");
    let a = AiAnswer { text: "Two shots, both Friday".into(), input_tokens: Some(120), output_tokens: Some(30), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: *q, answer: Some(a), error: None } });
    assert_eq!(answers(&mut s), [(6, McpAnswer::Sampled { text: "Two shots, both Friday".into(), model: "llama3.2".into() })]);
    assert_eq!(s.ai_traces(Some(&c))[0].read, before + 120, "counted against the chat's reply");
    let log = s.run("ai.log", &json!({})).unwrap().to_string();
    assert!(log.contains("MCP sampling for notes"), "{log}");
    assert!(!log.contains("shot list") && !log.contains("Two shots"), "what went is never recorded: {log}");
    let shown = super::chat(&mut s, &c).to_string();
    assert!(!shown.contains("Two shots"), "nothing of the answer goes into the chat");
}

/// A server let ask local models alone never gets a cloud model: not the one for quick
/// decisions, and not as a fallback when the local one fails. Let ask any, the model for quick
/// decisions answers, unless an account in the chat lets its mail go to local models alone.
#[test]
fn a_server_let_ask_local_models_never_gets_a_cloud_one() {
    let (mut s, chat, call) = calling_with_mail("mcp-sample-local");
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    let claude = crate::tests::ai::cloud(&mut s, "Claude");
    let local = s.prefs.ai.profiles.iter().find(|p| p.name == "Local").unwrap().id.clone();
    s.run("ai.use", &json!({"task": "decision", "profile": claude})).unwrap();
    let_sample(&mut s, "localModels");
    let ask = |s: &mut Session, ask: u64| s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask, question: sample() } });
    ask(&mut s, 1);
    let refused = answers(&mut s);
    assert!(
        matches!(&refused[..], [(1, McpAnswer::Refused { why })] if why.contains("local models") || why.contains("this computer")),
        "{refused:?}"
    );
    // The cloud model falls back to the local one: that one answers.
    let mut fall = s.prefs.ai.profile(&claude).unwrap().clone();
    fall.fallback = Some(local.clone());
    s.prefs.ai.profiles.iter_mut().filter(|p| p.id == claude).for_each(|p| *p = fall.clone());
    // And the local one to the cloud one: never taken for this server.
    s.prefs.ai.profiles.iter_mut().filter(|p| p.id == local).for_each(|p| p.fallback = Some(claude.clone()));
    ask(&mut s, 2);
    let asked = models_asked(&mut s);
    assert_eq!(asked.iter().map(|(_, e, _)| e.model.as_str()).collect::<Vec<_>>(), ["llama3.2"]);
    s.apply(Event::Ai { done: AiDone::Answered { id: asked[0].0, answer: None, error: Some("it stopped".into()) } });
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { .. })), "no cloud fallback: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, Job::Mcp { work: McpWork::Answer { ask: 2, answer: McpAnswer::Refused { .. } } })), "{jobs:?}");
    // Any model: the one for quick decisions.
    let_sample(&mut s, "anyModel");
    ask(&mut s, 3);
    assert_eq!(models_asked(&mut s)[0].1.model, "claude-opus-5-5");
    // Unless the chat holds mail of an account that lets it go to local models alone.
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    assert!(s.ai.assistant.chat(&chat).is_some_and(|c| c.accounts.iter().any(|a| a == "sample")));
    ask(&mut s, 4);
    assert_eq!(models_asked(&mut s)[0].1.model, "llama3.2");
}

/// What can't be answered is answered at once: a server turned off, a call no chat waits on,
/// too many questions waiting.
#[test]
fn what_cant_be_answered_is_answered_at_once() {
    let (mut s, _, call) = calling("mcp-sample-refused");
    let_sample(&mut s, "anyModel");
    let refused = |s: &mut Session, id: u64, server: &str| {
        s.apply(Event::Mcp { done: McpDone::Asked { id, server: server.into(), ask: 9, question: sample() } });
        match answers(s).as_slice() {
            [(9, McpAnswer::Refused { why })] => why.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert!(refused(&mut s, call + 100, "m1").contains("no chat"));
    assert!(refused(&mut s, call, "m9").contains("off"));
    for ask in 0..8 {
        s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask, question: sample() } });
    }
    assert_eq!(models_asked(&mut s).len(), 8);
    assert!(refused(&mut s, call, "m1").contains("already"), "a server asking again and again waits its turn");
}

/// A server on this computer may keep the mail a chat gave it and put it in a question during
/// another chat's call: a chat that holds no mail itself doesn't make the server's question one
/// a cloud model may have, while an account whose mail may go to that server keeps its mail to
/// local models. The record names that account.
#[test]
fn a_server_given_local_only_mail_never_asks_a_cloud_model_from_another_chat() {
    let (mut s, chat, call) = calling("mcp-sample-kept");
    assert!(s.ai.assistant.chat(&chat).is_some_and(|c| c.accounts.is_empty()), "this chat holds no mail");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let claude = crate::tests::ai::cloud(&mut s, "Claude");
    s.run("ai.use", &json!({"task": "decision", "profile": claude})).unwrap();
    let_sample(&mut s, "anyModel");
    let ask = |s: &mut Session, ask: u64| s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask, question: sample() } });
    ask(&mut s, 1);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { .. })), "no cloud model asked: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, Job::Mcp { work: McpWork::Answer { ask: 1, answer: McpAnswer::Refused { .. } } })), "{jobs:?}");
    // The cloud model falls back to the local one: that one answers.
    let local = s.prefs.ai.profiles.iter().find(|p| p.name == "Local").unwrap().id.clone();
    s.prefs.ai.profiles.iter_mut().filter(|p| p.id == claude).for_each(|p| p.fallback = Some(local.clone()));
    ask(&mut s, 2);
    let asked = models_asked(&mut s);
    assert_eq!(asked.iter().map(|(_, e, _)| e.model.as_str()).collect::<Vec<_>>(), ["llama3.2"], "the local model, never the cloud one");
    let log = s.run("ai.log", &json!({})).unwrap();
    let entry = log["entries"].as_array().and_then(|e| e.iter().rfind(|e| e["purpose"] == "MCP sampling for notes")).cloned();
    assert!(entry.is_some_and(|e| e["account"].as_str().is_some_and(|a| a.contains("sample"))), "{log}");
}

/// A chat stopped lets go of what its servers asked of a model: the model's answer on its way is
/// stopped (nothing more spent on it, no fallback asked), the server told no; an answer that
/// comes anyway goes nowhere.
#[test]
fn a_chat_stopped_lets_go_of_its_servers_questions() {
    let (mut s, c, call) = calling("mcp-sample-stopped");
    let_sample(&mut s, "anyModel");
    s.apply(Event::Mcp { done: McpDone::Asked { id: call, server: "m1".into(), ask: 4, question: sample() } });
    let q = models_asked(&mut s)[0].0;
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::Ai { work: mailcraft_model::AiWork::Cancel { id } } if *id == q)), "{jobs:?}");
    let refused = jobs.iter().any(|j| matches!(j, Job::Mcp { work: McpWork::Answer { ask: 4, answer: McpAnswer::Refused { .. } } }));
    assert!(refused, "{jobs:?}");
    let a = AiAnswer { text: "Too late".into(), ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(a), error: None } });
    assert!(answers(&mut s).is_empty(), "the model's words go to no server once the chat stopped");
}
