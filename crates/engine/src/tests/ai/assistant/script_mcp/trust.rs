//! Which MCP tools are called without asking (fork issue 151): never on a server's word that a
//! tool changes nothing, only once the person always allows that tool as it stands; asked again
//! when the tool or its server changes, while Always allow is paused, and never called in a run
//! arriving mail started.

use super::*;
use crate::allowing::{Allowable, Why};

/// A desk server (a program), on, with `look`, which it says changes nothing, taking what
/// `schema` says.
fn desk(s: &mut Session, command: &str, schema: Value) -> String {
    let added = s.run("mcpServer.save", &json!({"name": "desk", "command": command, "on": true})).unwrap();
    let id = added["id"].as_str().unwrap().to_string();
    let look = McpTool { name: "look".into(), about: "Looks things up".into(), schema, read_only: true, ..McpTool::default() };
    s.apply(Event::Mcp { done: McpDone::Listed { server: id.clone(), tools: vec![look], error: None } });
    s.take_jobs();
    id
}

/// A new chat whose model calls `look`: the chat's id, and the calls queued for the server.
fn looked(s: &mut Session) -> (String, Vec<(u64, String, Value)>) {
    let chat = send(s, None, "Look it up");
    let (q, _) = question(s);
    calls(s, q, "", &[("call_mcp_tool", json!({"server": "desk", "tool": "look", "args": {"words": "storyboard"}}))]);
    (chat, mcp_calls(s))
}

/// The rules for `look`, as the settings list them.
fn look_rules(s: &mut Session) -> Vec<Value> {
    let shown = s.run("assistant.allowed", &json!({})).unwrap();
    shown["rules"].as_array().unwrap().iter().filter(|r| r["action"]["kind"] == "mcpTool" && r["action"]["tool"] == "look").cloned().collect()
}

/// A tool the server says changes nothing is proposed all the same, its card offering to always
/// allow that tool; approved, it's called once.
#[test]
fn a_servers_word_that_a_tool_changes_nothing_isnt_enough() {
    let mut s = ready("mcp-trust-hint");
    desk(&mut s, "desk-mcp", json!({"type": "object"}));
    let (chat, called) = looked(&mut s);
    assert!(called.is_empty(), "nothing is called on the server's word: {called:?}");
    let run = run_of(&mut s, &chat, "call_mcp_tool");
    assert_eq!(run["state"], "proposed", "{run}");
    let what = run["what"].as_str().unwrap();
    assert!(what.contains("look on desk (desk-mcp)") && what.contains("storyboard"), "where it goes and what it would send: {what}");
    let waiting = s.decisions_waiting(Some(&chat));
    let item = waiting.first().expect("its card waits");
    assert_eq!(item.asked, Some(Why::NoRule));
    let offer = item.offer.clone().expect("offers to always allow that tool");
    assert!(matches!(&offer.action, Allowable::McpTool { tool, .. } if tool == "look"), "{offer:?}");
    // Approved: called once, and the next call is asked again.
    s.run("assistant.decide", &json!({"chat": chat, "call": item.call, "approve": true})).unwrap();
    assert_eq!(mcp_calls(&mut s).len(), 1);
    assert!(look_rules(&mut s).is_empty(), "approving once makes no rule");
    let (_, called) = looked(&mut s);
    assert!(called.is_empty(), "asked each time until it's always allowed");
}

/// Approved with Always allow, that tool of that server is called at once from then on, listed
/// in the rules; asked again once the tool takes something else or the server is another
/// program, and its rule as it stood gives way to the new one.
#[test]
fn a_tool_always_allowed_is_called_at_once_until_it_or_its_server_changes() {
    let mut s = ready("mcp-trust-always");
    let server = desk(&mut s, "desk-mcp", json!({"type": "object"}));
    let (chat, _) = looked(&mut s);
    let call = s.decisions_waiting(Some(&chat))[0].call.clone();
    s.run("assistant.decide", &json!({"chat": chat, "call": call, "approve": true, "always": true})).unwrap();
    assert_eq!(mcp_calls(&mut s).len(), 1, "approved: called");
    let rules = look_rules(&mut s);
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert_eq!((&rules[0]["action"]["server"], &rules[0]["source"]["kind"]), (&json!(server), &json!("chats")));
    assert!(rules[0]["label"].as_str().unwrap().contains("Calling look on MCP server"), "{}", rules[0]["label"]);
    let (chat, called) = looked(&mut s);
    assert_eq!(called.len(), 1, "called at once: {called:?}");
    assert_eq!(run_of(&mut s, &chat, "call_mcp_tool")["state"], "waiting");
    // Paused: asked, its rule kept.
    s.run("assistant.allowPause", &json!({"on": true})).unwrap();
    let (chat, called) = looked(&mut s);
    assert!(called.is_empty(), "paused: asked");
    assert_eq!(s.decisions_waiting(Some(&chat))[0].asked, Some(Why::Paused));
    s.run("assistant.allowPause", &json!({"on": false})).unwrap();
    assert_eq!(looked(&mut s).1.len(), 1, "going again");
    // The tool takes something else now: no longer the one approved.
    let other = McpTool {
        name: "look".into(),
        about: "Looks things up".into(),
        schema: json!({"type": "object", "required": ["path"]}),
        read_only: true,
        ..McpTool::default()
    };
    s.apply(Event::Mcp { done: McpDone::Listed { server: server.clone(), tools: vec![other], error: None } });
    s.take_jobs();
    let (chat, called) = looked(&mut s);
    assert!(called.is_empty(), "the tool changed: asked again");
    let call = s.decisions_waiting(Some(&chat))[0].call.clone();
    s.run("assistant.decide", &json!({"chat": chat, "call": call, "approve": true, "always": true})).unwrap();
    assert_eq!(mcp_calls(&mut s).len(), 1);
    assert_eq!(look_rules(&mut s).len(), 1, "the rule for it as it stood gave way");
    assert_eq!(looked(&mut s).1.len(), 1, "allowed as it stands now");
    // The server is another program now: asked again.
    s.run("mcpServer.save", &json!({"id": server, "name": "desk", "command": "another-mcp", "on": true})).unwrap();
    let again = McpTool {
        name: "look".into(),
        about: "Looks things up".into(),
        schema: json!({"type": "object", "required": ["path"]}),
        read_only: true,
        ..McpTool::default()
    };
    s.apply(Event::Mcp { done: McpDone::Listed { server, tools: vec![again], error: None } });
    s.take_jobs();
    assert!(looked(&mut s).1.is_empty(), "the server changed: asked again");
}

/// The person makes and forgets the rule in the settings too, naming the server and the tool;
/// one no server lists is refused. A script's call is held to the same rule.
#[test]
fn the_person_always_allows_a_tool_in_the_settings_and_a_script_is_held_to_it() {
    let mut s = ready("mcp-trust-settings");
    scripts_on(&mut s);
    desk(&mut s, "desk-mcp", json!({"type": "object"}));
    let none = s.run("assistant.allow", &json!({"action": {"kind": "mcpTool", "server": "desk", "tool": "erase"}, "accounts": "all"})).unwrap_err();
    assert!(none.to_string().contains("lists a tool erase"), "{none}");
    // Not allowed: a script's call is proposed under its card, and nothing is called.
    let script = r#"mcp("desk", "look", #{words: "storyboard"})"#;
    let chat = send(&mut s, None, "Look it up");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    assert!(mcp_calls(&mut s).is_empty(), "a script's call is asked too");
    assert_eq!(run_of(&mut s, &chat, "mcp")["state"], "proposed");
    // Allowed in the settings: a script's call goes at once.
    always_allowed(&mut s, "desk", "look");
    let chat = send(&mut s, None, "Look it up again");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    assert_eq!(mcp_calls(&mut s).len(), 1);
    assert_eq!(run_of(&mut s, &chat, "mcp")["state"], "waiting");
    // Forgotten: asked again.
    let rule = look_rules(&mut s).remove(0);
    s.run("assistant.allow", &json!({"action": rule["action"], "accounts": "all", "on": false})).unwrap();
    assert!(look_rules(&mut s).is_empty());
    assert!(looked(&mut s).1.is_empty(), "forgotten: asked");
}
