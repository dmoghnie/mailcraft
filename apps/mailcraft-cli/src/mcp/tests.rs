//! Issue #255: `mailcraft-cli mcp`, MailCraft's MCP server, on the sample mailbox with no MailCraft
//! open: the MCP lifecycle, the tools listed, the mail read, and what only the open window does
//! refused with what to do.

use super::*;

/// The sample mailbox in a data folder of its own, and its files' folder.
fn sample(name: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("mailcraft-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let files = root.join(mailcraft_engine::store::location::FILES_FOLDER);
    let store = crate::open_store(&root, &files).unwrap();
    let c = crate::clock();
    mailcraft_engine::sample::seed_if_empty_at(&store, c.now, i64::from(c.offset)).unwrap();
    (root, files)
}

fn call(id: u64, name: &str, args: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string()
}

/// The text a tool's result holds, and whether it's an error.
fn text(reply: &Value) -> (String, bool) {
    let r = &reply["result"];
    (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
}

#[test]
fn the_mcp_server_reads_the_data_folder_without_mailcraft_open() {
    let (root, files) = sample("read");
    settings(&root, json!({"agents": true}));
    let mut server = Server::new(INFO, MailTools::new(root.clone(), files));
    let mut ask = |line: String| -> Value { serde_json::from_str(&server.handle_line(&line).unwrap_or_default()).unwrap_or(Value::Null) };
    let init = ask(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}).to_string());
    assert_eq!(init["result"]["serverInfo"]["name"], "mailcraft", "{init}");
    let listed = ask(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string());
    let tools: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for name in [
        "list_accounts",
        "search_mail",
        "read_message",
        "list_events",
        "everything_with",
        "execute_command",
        "list_commands",
        "inspect",
        "screenshot",
    ] {
        assert!(tools.contains(&name), "{name}: {tools:?}");
    }
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    {
        assert!(tools.contains(&"create_agent_session"));
        let (said, error) = text(&ask(call(10, "create_agent_session", json!({}))));
        assert!(error && said.contains("needs MailCraft's window"), "{said}");
        for (tool, mut args) in [
            ("create_agent_conversation", json!({"recipients":[2]})),
            ("send_agent_message", json!({"conversation":1,"requestId":"sample","body":"hello"})),
            ("set_agent_conversation_member", json!({"conversation":1,"member":2,"active":true})),
            ("acknowledge_agent_message", json!({"conversation":1,"message":1})),
            ("list_agent_conversations", json!({"limit":1})),
            ("read_agent_messages", json!({"conversation":1,"limit":1})),
            ("create_agent_channel", json!({"channel":"tasks","publishers":"everyone","subscribers":[2, 3]})),
            ("subscribe_agent_channel", json!({"channel":"tasks"})),
            ("unsubscribe_agent_channel", json!({"channel":"tasks"})),
            ("publish_agent_channel", json!({"channel":"tasks","requestId":"sample","body":"hello"})),
            ("read_agent_channel", json!({"channel":"tasks","limit":1,"waitMs":10})),
            ("acknowledge_agent_channel", json!({"channel":"tasks","position":1})),
            ("offer_agent_task", json!({"title":"Summarise"})),
            ("list_agent_tasks", json!({"limit":1})),
            ("read_agent_task", json!({"task":1})),
            ("claim_agent_task", json!({"task":1})),
            ("renew_agent_task", json!({"task":1})),
            ("release_agent_task", json!({"task":1})),
            ("finish_agent_task", json!({"task":1,"outcome":"done"})),
            ("reply_agent_task", json!({"task":1,"body":"Advice"})),
            ("withdraw_agent_task", json!({"task":1})),
        ] {
            assert!(tools.contains(&tool), "{tool} missing from tools/list");
            args["session"] = json!(1);
            args["credential"] = json!("0".repeat(36));
            let (said, error) = text(&ask(call(11, tool, args)));
            assert!(error && said.contains("needs MailCraft's window"), "{tool}: {said}");
        }
        assert!(tools.contains(&"list_agent_sessions"));
        let (said, error) = text(&ask(call(12, "list_agent_sessions", json!({"credentials":["0".repeat(36)],"limit":10}))));
        assert!(error && said.contains("needs MailCraft's window"), "{said}");
        assert!(tools.contains(&"list_session_events"));
        let args = json!({"session": 1, "credential": "0".repeat(36), "after": 0, "limit": 10});
        let (said, error) = text(&ask(call(9, "list_session_events", args)));
        assert!(error && said.contains("needs MailCraft's window"), "{said}");
    }
    let (found, error) = text(&ask(call(3, "search_mail", json!({"query": "ambience"}))));
    assert!(!error && found.contains("Sound mix, version 3"), "{found}");
    assert!(!text(&ask(call(4, "list_events", json!({})))).1);
    // Only the open window runs a command, once the user allows it: said what to do.
    let (said, error) = text(&ask(call(5, "execute_command", json!({"command": "mail.flag"}))));
    assert!(error && said.contains("File › Options › AI agents"), "{said}");
    let (said, error) = text(&ask(call(6, "screenshot", json!({}))));
    assert!(error && said.contains("AI agents"), "{said}");
    assert!(text(&ask(call(7, "read_message", json!({"key": "nonsense"})))).1);
    // Arguments a tool doesn't have: refused before anything runs.
    let wrong = ask(call(8, "search_mail", json!({"query": "x", "nonsense": 1})));
    assert!(wrong.get("error").is_some() || text(&wrong).1, "{wrong}");
    let _ = std::fs::remove_dir_all(&root);
}

/// MailCraft's settings, `ui.json` in the data folder as the app writes it.
fn settings(root: &Path, prefs: Value) {
    std::fs::write(root.join("ui.json"), json!({"prefs": prefs}).to_string()).unwrap();
}

#[test]
fn agents_are_let_in_as_mailcrafts_settings_say() {
    let (root, files) = sample("consent");
    let mut tools = MailTools::new(root.clone(), files);
    let refused = |tools: &mut MailTools| tools.run("list_accounts", &json!({})).unwrap_err();
    assert_eq!(refused(&mut tools), NOT_LET_IN, "no settings: nothing read");
    settings(&root, json!({"agents": false}));
    assert_eq!(refused(&mut tools), NOT_LET_IN);
    std::fs::write(root.join("ui.json"), "not json").unwrap();
    assert_eq!(refused(&mut tools), NOT_LET_IN, "unreadable: nothing read");
    settings(&root, json!({"agents": true}));
    assert!(tools.run("list_accounts", &json!({})).is_ok());
    // Which accounts are kept from agents can't be read: refused, not taken as none kept.
    settings(&root, json!({"agents": true, "agentsHidden": 5}));
    assert!(refused(&mut tools).contains("couldn't be read"));
    // Another setting this version can't read is no reason to refuse.
    settings(&root, json!({"agents": true, "density": {"from": "the future"}}));
    assert!(tools.run("list_accounts", &json!({})).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

/// With MailCraft closed, an account the user keeps from agents stays kept: the settings are read
/// before each call.
#[test]
fn an_account_kept_from_agents_stays_kept_with_mailcraft_closed() {
    let (root, files) = sample("kept");
    settings(&root, json!({"agents": true, "agentsHidden": ["sample"]}));
    let mut tools = MailTools::new(root.clone(), files);
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap(), json!([]));
    assert_eq!(tools.run("search_mail", &json!({"query": "from:ana"})).unwrap()["found"], 0);
    assert!(tools.run("list_messages", &json!({"account": "sample"})).is_err());
    settings(&root, json!({"agents": true}));
    assert!(tools.run("search_mail", &json!({"query": "from:ana"})).unwrap()["found"].as_u64().unwrap() > 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// An assistant stays connected all day: between its calls, the data folder is free for
/// MailCraft to open, as it does at its start.
#[test]
fn the_data_folder_is_let_go_after_each_call() {
    let (root, files) = sample("let-go");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files.clone());
    assert!(tools.run("search_mail", &json!({"query": "ambience"})).unwrap()["found"].as_u64().unwrap() > 0);
    // MailCraft's store, as it opens at its start, and the account's mail in it (a data file is
    // opened as it's first read). A data file being sealed as the call ended is let go of a
    // moment later, as after any `mailcraft-cli` command; never held until the next call.
    let opens = || {
        let app = Store::packed(&root, &files).unwrap();
        app.load_folders("sample").is_ok().then_some(app)
    };
    let mut app = opens();
    for _ in 0..100 {
        if app.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        app = opens();
    }
    let app = app.expect("MailCraft opens its mail after an agent's call");
    // And while MailCraft has it, a call says so, rather than reading under it.
    let said = tools.run("search_mail", &json!({"query": "ambience"})).unwrap_err();
    assert!(said.contains("MailCraft has its data folder open"), "{said}");
    drop(app);
    // Calls one after another, each opening the folder afresh.
    for _ in 0..5 {
        assert!(tools.run("list_messages", &json!({"limit": 1})).is_ok());
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// An organisation that turns AI agents off (issue #245) is followed with MailCraft closed too,
/// whatever the person's own setting says.
#[test]
fn an_organisation_turning_agents_off_is_followed_here() {
    let (root, files) = sample("org-off");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files);
    let locked = json!({"settings": {"agents": {"value": false, "locked": true}}});
    tools.organisation = mailcraft_engine::policy::Organisation::from_sources(vec![("test".into(), locked, true)]);
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap_err(), NOT_LET_IN);
    // A profile that leaves them on is read, and nothing of it written by a call that reads.
    let signature = json!({"signature": {"name": "Studio", "text": "{name}, Studio", "locked": true}});
    tools.organisation = mailcraft_engine::policy::Organisation::from_sources(vec![("test".into(), signature, true)]);
    let accounts = std::fs::read(root.join("accounts.json")).unwrap();
    assert!(tools.run("list_accounts", &json!({})).is_ok());
    assert_eq!(std::fs::read(root.join("accounts.json")).unwrap(), accounts, "the accounts' settings as they were");
    let _ = std::fs::remove_dir_all(&root);
}

/// Gap 16: an organisation that lets agents reach only its own domains' accounts keeps the others
/// from them with MailCraft closed too, as if the person had turned them off.
#[test]
fn an_organisations_agent_domains_are_followed_here() {
    let (root, files) = sample("org-domains");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files);
    let only = |d: &str| mailcraft_engine::policy::Organisation::from_sources(vec![("test".into(), json!({"agents": {"domains": [d]}}), true)]);
    tools.organisation = only("other.example");
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap(), json!([]));
    assert_eq!(tools.run("search_mail", &json!({"query": "from:ana"})).unwrap()["found"], 0);
    assert!(tools.run("list_messages", &json!({"account": "sample"})).is_err());
    // The sample's own domain: read as before.
    tools.organisation = only("studio.example");
    assert!(tools.run("search_mail", &json!({"query": "from:ana"})).unwrap()["found"].as_u64().unwrap() > 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// Each channel tool asks its window method, and only reading it is retried or left unasked.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
#[test]
fn channel_tools_name_their_window_methods() {
    let listed: Vec<String> = channels::list().iter().filter_map(|t| t["name"].as_str().map(str::to_owned)).collect();
    assert_eq!(listed.len(), 6);
    for name in &listed {
        let method = channel_tool(name).unwrap();
        assert!(method.starts_with("agents.channel"), "{name}: {method}");
        assert_eq!(channel_tool_changes(name), name != "read_agent_channel", "{name}");
    }
    assert_eq!(channel_tool("send_agent_message"), None);
    assert!(!channel_tool_changes("execute_command"));
    // With the owner, the sessions listed to subscribe fit in a channel's 32 subscribers.
    let tools = channels::list();
    let create = tools.iter().find(|t| t["name"] == "create_agent_channel").unwrap();
    for key in ["publishers", "subscribers"] {
        assert_eq!(create["inputSchema"]["properties"][key]["anyOf"][1]["maxItems"], 31, "{key}");
    }
}

/// Each scratch table tool asks its window method; only querying is retried or left unasked.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn table_tools_name_their_window_methods() {
    let listed: Vec<String> = tables::list().iter().filter_map(|t| t["name"].as_str().map(str::to_owned)).collect();
    assert_eq!(listed, ["query_agent_tables", "change_agent_tables", "share_agent_table", "unshare_agent_table"]);
    for name in &listed {
        let method = table_tool(name).unwrap();
        assert!(method.starts_with("agents.sql"), "{name}: {method}");
        assert_eq!(table_tool_changes(name), name != "query_agent_tables", "{name}");
    }
    assert_eq!(table_tool("read_agent_channel"), None);
    let tools = tables::list();
    let query = tools.iter().find(|t| t["name"] == "query_agent_tables").unwrap();
    assert_eq!(query["annotations"]["readOnlyHint"], true);
    assert_eq!(query["inputSchema"]["required"], json!(["session", "credential", "sql"]));
}

/// Each deal tool asks its window method and needs the window; only listing reads.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
#[test]
fn deal_tools_name_their_window_methods_and_need_the_window() {
    let listed = deals::list();
    assert_eq!(listed.len(), 3);
    for tool in &listed {
        let name = tool["name"].as_str().unwrap();
        let method = deals::method(name).unwrap();
        assert!(method.starts_with("agents.deal"), "{name}: {method}");
        assert!(WINDOW_TOOLS.contains(&name), "{name}");
        assert_eq!(tool["annotations"]["readOnlyHint"], name == "list_deals", "{name}");
        assert_eq!(mailcraft_engine::agents::DEAL_CHANGES.contains(&method), name != "list_deals", "{name}");
    }
}

/// Ending a session asks the window's method, waiting for the person, and needs the window.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
#[test]
fn ending_a_session_asks_its_window_method_and_needs_the_window() {
    let listed = sessions::list();
    let [tool] = listed.as_slice() else { panic!("one tool: {listed:?}") };
    assert_eq!((tool["name"].as_str(), sessions::END.1), (Some("end_agent_session"), "agents.sessionEnd"));
    assert!(WINDOW_TOOLS.contains(&"end_agent_session"));
    assert_eq!(tool["annotations"]["readOnlyHint"], false);
    assert_eq!(tool["annotations"]["destructiveHint"], true);
    assert_eq!(tool["inputSchema"]["required"], json!(["session", "credential"]));
    let (root, files) = sample("end-session");
    let mut tools = MailTools::new(root.clone(), files);
    assert!(tools.list().iter().any(|t| t["name"] == "end_agent_session"));
    // With no MailCraft open, it says the window is needed, and nothing is read here.
    let (said, error) = text(&json!({"result": tools.call("end_agent_session", &json!({"session":1,"credential":"x"}))}));
    assert!(error && said.contains("needs MailCraft's window"), "{said}");
    let _ = std::fs::remove_dir_all(&root);
}
