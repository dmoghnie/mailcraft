//! The MCP servers' tools as the chat's own (`find_tools`, `call_mcp_tool`), for a model that
//! may not run scripts: found by BM25 over their names and descriptions; one that changes
//! nothing called at once and its answer waited for; one that may change something proposed and
//! called once approved, never under a skill that only reads; and only a server the chat's mail
//! may go to.

use super::*;

/// A server on this computer listing a few tools, on: one that changes something.
fn tools_server(s: &mut Session) {
    let id = s.run("mcpServer.save", &json!({"name": "desk", "command": "desk-mcp", "on": true})).unwrap()["id"].as_str().unwrap().to_string();
    let tool = |name: &str, about: &str, read_only: bool| McpTool {
        name: name.into(),
        about: about.into(),
        schema: json!({"type": "object"}),
        read_only,
        ..McpTool::default()
    };
    let tools = vec![
        tool("find_note", "Finds notes by their words", true),
        tool("weather", "Today's weather where you are", true),
        tool("web_search", "Searches the web for pages about a query", true),
        tool("add_note", "Adds a note", false),
    ];
    s.apply(Event::Mcp { done: McpDone::Listed { server: id, tools, error: None } });
    s.take_jobs();
    // The person always allows the one that finds notes; the others, whatever the server says
    // of them, are asked.
    always_allowed(s, "desk", "find_note");
}

/// A model that may not run scripts finds the tools by its words, the best first, and calls one
/// the person always allows: the chat waits for the server, then goes on with what it answered.
#[test]
fn a_model_without_scripts_finds_and_calls_an_mcp_tool() {
    let mut s = ready("mcp-direct");
    tools_server(&mut s);
    let c = send(&mut s, None, "What do my notes say about the storyboard?");
    let (q, asked) = question(&mut s);
    let names: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"find_tools") && names.contains(&"call_mcp_tool") && !names.contains(&"run_script"), "{names:?}");
    calls(&mut s, q, "", &[("find_tools", json!({"query": "search the web"}))]);
    let (q, asked) = question(&mut s);
    let found = &results(&asked)[0].content;
    assert!(found.starts_with("- server desk, tool web_search (proposed first: the person approves it)"), "ranked first: {found}");
    assert!(found.contains("tool find_note (the person always allows it: called at once)"), "said of the one allowed: {found}");
    assert!(!found.contains("tool weather"), "nothing of its words: {found}");
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "desk", "tool": "find_note", "args": {"words": "storyboard"}}))]);
    let called = mcp_calls(&mut s);
    assert_eq!(called.len(), 1, "{called:?}");
    assert_eq!((called[0].1.as_str(), &called[0].2), ("find_note", &json!({"words": "storyboard"})));
    assert!(questions(&mut s).is_empty(), "it waits for the server");
    assert_eq!(run_of(&mut s, &c, "call_mcp_tool")["state"], "waiting");
    s.apply(Event::Mcp { done: McpDone::Called { id: called[0].0, result: Some(json!("Shot list due Friday")), error: None } });
    let (_, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(!r.error && r.content == "Shot list due Friday", "{}", r.content);
    assert_eq!(run_of(&mut s, &c, "call_mcp_tool")["state"], "ran");
    let log = s.run("ai.log", &json!({})).unwrap().to_string();
    assert!(log.contains("MCP tool") && log.contains("find_note") && !log.contains("storyboard"), "{log}");
}

/// A tool that may change something is proposed: called once approved, its answer what the
/// model hears; declined, never called. Under a skill that only reads, it isn't even proposed.
#[test]
fn an_mcp_tool_that_may_change_something_waits_for_the_person() {
    let mut s = ready("mcp-direct-change");
    tools_server(&mut s);
    let c = send(&mut s, None, "Note that the review moved");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "desk", "tool": "add_note", "args": {"text": "Review moved"}}))]);
    assert!(mcp_calls(&mut s).is_empty(), "not called before it's approved");
    assert_eq!(chat(&mut s, &c)["waitsOnYou"], true);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let called = mcp_calls(&mut s);
    assert_eq!(called.len(), 1, "{called:?}");
    s.apply(Event::Mcp { done: McpDone::Called { id: called[0].0, result: Some(json!("Added")), error: None } });
    let (q, asked) = question(&mut s);
    assert_eq!(results(&asked)[0].content, "Approved. Added");
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "desk", "tool": "add_note", "args": {"text": "Again"}}))]);
    s.run("assistant.decide", &json!({"chat": c, "approve": false})).unwrap();
    assert!(mcp_calls(&mut s).is_empty(), "declined: never called");

    let c = s.run("assistant.send", &json!({"skill": "Catch up", "text": ""})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, asked) = question(&mut s);
    assert!(asked.tools.iter().any(|t| t.name == "call_mcp_tool"), "kept: its reads may be called");
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "desk", "tool": "add_note", "args": {}}))]);
    let (_, asked) = question(&mut s);
    let r = &results(&asked)[0];
    assert!(r.error && r.content.contains("this chat's skill only reads"), "{}", r.content);
    assert_eq!(chat(&mut s, &c)["waitsOnYou"], false);
}

/// A server on the web this chat's mail can't go to (its account's mail goes to local models
/// alone) is neither offered, found nor called; with no server it may call, the tools aren't
/// given at all.
#[test]
fn only_a_server_the_chats_mail_may_go_to_is_called() {
    let mut s = ready("mcp-direct-privacy");
    let web =
        s.run("mcpServer.save", &json!({"name": "web", "url": "https://mcp.example/mcp", "on": true})).unwrap()["id"].as_str().unwrap().to_string();
    let look = McpTool { name: "look".into(), about: "Looks things up".into(), read_only: true, ..McpTool::default() };
    s.apply(Event::Mcp { done: McpDone::Listed { server: web, tools: vec![look], error: None } });
    s.take_jobs();
    send(&mut s, None, "Look it up");
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == "find_tools" || t.name == "call_mcp_tool"), "no server it may call");
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "web", "tool": "look", "args": {}})), ("find_tools", json!({}))]);
    let (_, asked) = question(&mut s);
    let r = results(&asked);
    assert!(r[0].error && r[0].content.contains("doesn't go to web"), "{}", r[0].content);
    assert!(r[1].error && r[1].content.contains("no MCP server is on for this chat's mail"), "{}", r[1].content);
    assert!(mcp_calls(&mut s).is_empty());
    // Its mail may go anywhere: the server is offered, found and called.
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    send(&mut s, None, "Look it up now");
    let (q, asked) = question(&mut s);
    let find = asked.tools.iter().find(|t| t.name == "find_tools").unwrap();
    assert!(find.description.contains("(web)"), "{}", find.description);
    always_allowed(&mut s, "web", "look");
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "web", "tool": "look", "args": {}}))]);
    assert_eq!(mcp_calls(&mut s).len(), 1);
}

/// A chat stopped while its call waits for the server lets the answer go as it comes.
#[test]
fn a_call_waiting_when_the_chat_stops_is_let_go() {
    let mut s = ready("mcp-direct-stopped");
    tools_server(&mut s);
    let c = send(&mut s, None, "What do my notes say?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("call_mcp_tool", json!({"server": "desk", "tool": "find_note", "args": {}}))]);
    let called = mcp_calls(&mut s);
    s.run("assistant.stop", &json!({"chat": c})).unwrap();
    assert_eq!(run_of(&mut s, &c, "call_mcp_tool")["result"], "stopped before the server answered");
    s.apply(Event::Mcp { done: McpDone::Called { id: called[0].0, result: Some(json!("late")), error: None } });
    assert!(questions(&mut s).is_empty(), "nothing asked once stopped");
    assert_eq!(run_of(&mut s, &c, "call_mcp_tool")["state"], "failed");
}

/// More tools found than are given: the model is told how many more, and to say what it needs
/// to find them, rather than thinking the rest aren't there.
#[test]
fn find_tools_says_how_many_more_it_found() {
    let mut s = ready("mcp-direct-more");
    let id = s.run("mcpServer.save", &json!({"name": "desk", "command": "desk-mcp", "on": true})).unwrap()["id"].as_str().unwrap().to_string();
    let tools = (0..13).map(|n| McpTool { name: format!("tool_{n}"), about: "Does a thing".into(), read_only: true, ..McpTool::default() }).collect();
    s.apply(Event::Mcp { done: McpDone::Listed { server: id, tools, error: None } });
    s.take_jobs();
    send(&mut s, None, "What can the desk do?");
    let (q, asked) = question(&mut s);
    let find = asked.tools.iter().find(|t| t.name == "find_tools").unwrap();
    assert!(find.description.contains("at most 10"), "{}", find.description);
    calls(&mut s, q, "", &[("find_tools", json!({}))]);
    let (_, asked) = question(&mut s);
    let found = &results(&asked)[0].content;
    assert_eq!(found.lines().filter(|l| l.starts_with("- server desk")).count(), 10, "{found}");
    assert!(found.ends_with("3 more found: these are the best 10. Say more of what you need to find the others."), "{found}");
}
