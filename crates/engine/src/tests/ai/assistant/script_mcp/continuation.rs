//! A saved Rhai script waits for the actual result of each approved MCP call.
use super::*;

const NAME: &str = "note_steps";
const ONE_NOTE: &str = r#"mcp("notes", "add_note", #{}).title"#;

fn setup(case: &str, source: &str) -> Session {
    let mut s = ready(case);
    scripts_on(&mut s);
    notes_server(&mut s);
    s.run("script.save", &json!({"name":NAME,"about":"Work with a note","code":source})).unwrap();
    s
}

fn start(s: &mut Session) -> String {
    let id = send(s, None, "Run the saved note script");
    let (q, _) = question(s);
    calls(s, q, "", &[(NAME, json!({}))]);
    assert_eq!(run_of(s, &id, NAME)["state"], "waiting");
    assert_eq!(run_of(s, &id, "mcp")["state"], "proposed");
    let (work, asked) = queued(s);
    assert!(work.is_empty() && asked.is_empty());
    id
}

fn approve(s: &mut Session, chat: &str) -> (u64, String, Value) {
    s.run("assistant.decide", &json!({"chat":chat,"approve":true})).unwrap();
    let (work, asked) = queued(s);
    assert!(asked.is_empty());
    assert_eq!(work.len(), 1, "{work:?}");
    work.into_iter().next().unwrap()
}

fn reply(s: &mut Session, job: u64, result: Value) {
    s.apply(Event::Mcp { done: McpDone::Called { id: job, result: Some(result), error: None } });
}

#[test]
fn each_mutation_waits_for_approval_and_replays_its_actual_value_once() {
    let source = r#"let first = mcp("notes","add_note",#{stamp:now()}); mcp("notes","add_note",#{id:first.id}).title"#;
    let mut s = setup("saved-mcp-each", source);
    let chat = start(&mut s);
    let began = s.clock.now;
    s.clock.now += 170;
    let (first, tool, args) = approve(&mut s, &chat);
    assert_eq!((tool.as_str(), args), ("add_note", json!({"stamp":began})));
    assert!(s.run("assistant.decide", &json!({"chat":chat,"approve":true})).is_err());
    reply(&mut s, first, json!({"id":17}));
    reply(&mut s, first, json!({"id":999}));
    let (work, asks) = queued(&mut s);
    assert!(work.is_empty() && asks.is_empty());
    assert_eq!(run_of(&mut s, &chat, "mcp")["state"], "done");
    let (second, _, args) = approve(&mut s, &chat);
    assert_ne!(first, second);
    assert_eq!(args, json!({"id":17}));
    reply(&mut s, second, json!({"title":"finished"}));
    let (work, asks) = queued(&mut s);
    assert!(work.is_empty());
    assert_eq!(asks.len(), 1);
    let result = &results(&asks[0].1)[0];
    assert!(!result.error && result.content.contains("It came to: finished"), "{}", result.content);
}

#[test]
fn declining_stops_the_saved_script_even_if_it_tries_to_catch_the_denial() {
    let mut s = setup("saved-mcp-decline", r#"try { mcp("notes","add_note",#{}); } catch (e) {} mcp("notes","add_note",#{})"#);
    let chat = start(&mut s);
    s.run("assistant.decide", &json!({"chat":chat,"approve":false})).unwrap();
    let (work, asks) = queued(&mut s);
    assert!(work.is_empty());
    assert_eq!(asks.len(), 1);
    assert_eq!(run_of(&mut s, &chat, "mcp")["state"], "declined");
    let result = &results(&asks[0].1)[0];
    assert!(result.error && result.content.contains("declined"), "{}", result.content);
}

#[test]
fn stopping_before_or_after_approval_retires_the_continuation() {
    for dispatch in [false, true] {
        let mut s = setup(&format!("saved-mcp-stop-{dispatch}"), ONE_NOTE);
        let chat = start(&mut s);
        let job = dispatch.then(|| approve(&mut s, &chat).0);
        s.run("assistant.stop", &json!({"chat":chat})).unwrap();
        if let Some(id) = job {
            reply(&mut s, id, json!({"title":"late"}));
        }
        assert!(s.run("assistant.decide", &json!({"chat":chat,"approve":true})).is_err());
        let (work, asks) = queued(&mut s);
        assert!(work.is_empty() && asks.is_empty());
    }
}

#[test]
fn approval_after_restart_or_a_changed_server_never_dispatches() {
    for change in ["restart", "server", "script", "off"] {
        let mut s = setup(&format!("saved-mcp-revalidate-{change}"), ONE_NOTE);
        let chat = start(&mut s);
        let server = s.prefs.ai.mcp[0].id.clone();
        match change {
            "restart" => s = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(s.clock.now, 0)),
            "script" => {
                s.run("script.turn", &json!({"name":NAME,"on":false})).unwrap();
            }
            "off" => {
                s.run("mcpServer.turn", &json!({"id":server,"on":false})).unwrap();
            }
            _ => {
                s.run("mcpServer.save", &json!({"id":server,"name":"notes","command":"different-server","on":true})).unwrap();
                s.apply(Event::Mcp {
                    done: McpDone::Listed { server, tools: vec![McpTool { name: "add_note".into(), ..Default::default() }], error: None },
                });
            }
        }
        let decision = s.run("assistant.decide", &json!({"chat":chat,"approve":true}));
        assert_eq!(decision.is_err(), change == "restart", "{change}: {decision:?}");
        let (work, _) = queued(&mut s);
        assert!(work.is_empty(), "{change}: {work:?}");
        assert_eq!(run_of(&mut s, &chat, NAME)["state"], "failed", "{change}");
        assert_eq!(run_of(&mut s, &chat, "mcp")["state"], "failed", "{change}");
    }
}

#[test]
fn simultaneous_chats_with_identical_call_ids_resume_only_their_own_script() {
    let mut s = setup("saved-mcp-parallel", ONE_NOTE);
    let a = start(&mut s);
    let b = start(&mut s);
    assert_ne!(a, b);
    assert_eq!(run_of(&mut s, &a, "mcp")["call"], run_of(&mut s, &b, "mcp")["call"]);
    let job_a = approve(&mut s, &a).0;
    let job_b = approve(&mut s, &b).0;
    reply(&mut s, job_b, json!({"title":"second"}));
    let (_, answer) = question(&mut s);
    assert!(results(&answer)[0].content.contains("It came to: second"));
    assert_eq!(run_of(&mut s, &a, NAME)["state"], "waiting");
    reply(&mut s, job_a, json!({"title":"first"}));
    let (_, answer) = question(&mut s);
    assert!(results(&answer)[0].content.contains("It came to: first"));
}

#[test]
fn the_script_can_inspect_an_approved_servers_failure() {
    let mut s = setup("saved-mcp-error", r#"let answer="ok"; try { mcp("notes","add_note",#{}); } catch (e) { answer = `handled ${e}`; } answer"#);
    let chat = start(&mut s);
    let job = approve(&mut s, &chat).0;
    s.apply(Event::Mcp { done: McpDone::Called { id: job, result: None, error: Some("unavailable".into()) } });
    let (_, answer) = question(&mut s);
    let result = &results(&answer)[0];
    assert!(!result.error && result.content.contains("handled") && result.content.contains("unavailable"), "{}", result.content);
}

#[test]
fn removing_the_model_during_an_approved_call_settles_the_card_without_its_data() {
    let mut s = setup("saved-mcp-profile-gone", ONE_NOTE);
    let chat = start(&mut s);
    let job = approve(&mut s, &chat).0;
    let profile = s.prefs.ai.profiles[0].id.clone();
    s.run("ai.removeProfile", &json!({"id":profile})).unwrap();
    reply(&mut s, job, json!({"title":"result must not reach the model"}));
    assert_eq!(run_of(&mut s, &chat, NAME)["state"], "failed");
    let card = run_of(&mut s, &chat, "mcp");
    assert_eq!(card["state"], "done");
    assert!(!card["result"].as_str().unwrap().contains("result must not reach the model"));
    let (work, asks) = queued(&mut s);
    assert!(work.is_empty() && asks.is_empty());
}
