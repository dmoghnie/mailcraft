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
        "read_messages",
        "list_events",
        "everything_with",
        "open_loops",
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
    // Each noted for File › Info (issue #553), in one section: what was read is not.
    let noted: Value = serde_json::from_slice(&std::fs::read(root.join(record::DOC)).unwrap()).unwrap();
    let section = &noted["sections"][0];
    let lines: Vec<(&str, &str)> =
        section["lines"].as_array().unwrap().iter().map(|l| (l["what"].as_str().unwrap(), l["params"].as_str().unwrap_or_default())).collect();
    assert_eq!(lines, [("search_mail", r#"{"query":"ambience"}"#), ("list_events", ""), ("read_message", r#"{"key":"nonsense"}"#)]);
    assert!(section["closed"] == true && noted["sections"].as_array().unwrap().len() == 1 && !noted.to_string().contains("Sound mix"), "{noted}");
    assert!(section["lines"][2]["outcome"]["failed"].is_string(), "{section}");
    // Several at once: one that can't be read is told beside the others, too many are refused.
    let (several, error) = text(&ask(call(9, "read_messages", json!({"keys": ["nonsense"]}))));
    assert!(!error && several.contains("isn't a message's key"), "{several}");
    assert!(text(&ask(call(10, "read_messages", json!({"keys": vec!["nonsense"; 21]})))).1);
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
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap(), json!({"accounts": []}));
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
    assert_eq!(tools.run("list_accounts", &json!({})).unwrap(), json!({"accounts": []}));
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

/// A MailCraft started for an agent, as a test has it (no app is started): once started, and
/// `after` that, it lets agents in on `root` and runs each command asked of it, as if the person
/// allowed it; or, `comes` false, never lets them in. How many times it was started is counted.
struct FakeWindow {
    root: PathBuf,
    after: Duration,
    comes: bool,
    started: Arc<std::sync::atomic::AtomicUsize>,
}

/// The fake window's requests, as MailCraft's channel names them.
struct FakeMail;

impl craft_control::server::Protocol for FakeMail {
    fn summary(&self, method: &str, _: &Value) -> craft_control::server::Summary {
        let effect = if method == "engine.execute" { Effect::Changes } else { Effect::ReadsOnly };
        craft_control::server::Summary { what: format!("`{method}`"), effect, command: None, steps: None, long: false }
    }
    fn document(&self) -> &'static str {
        "mailbox"
    }
    fn change_event(&self) -> &'static str {
        "mailbox.changed"
    }
    fn revision_method(&self) -> &'static str {
        "mailbox.revision"
    }
    fn docs(&self) -> &'static str {
        "docs/mcp.md"
    }
    fn capabilities(&self) -> Value {
        json!({"methods": ["engine.execute"]})
    }
}

impl start::Launcher for FakeWindow {
    fn start(&self) -> Result<(), String> {
        self.started.fetch_add(1, Ordering::SeqCst);
        if !self.comes {
            return Ok(());
        }
        let (root, after) = (self.root.clone(), self.after);
        std::thread::spawn(move || {
            std::thread::sleep(after);
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let token = craft_control::server::new_token().unwrap();
            let token_file = root.join(craft_control::agents::TOKEN_FILE);
            app().write_token_file(&token_file, &token).unwrap();
            let hub = Arc::new(craft_control::server::Hub::new(FakeMail, || {}, 1 << 20));
            let (tx, requests) = std::sync::mpsc::channel::<craft_control::ControlRequest>();
            let _stop = hub.listen_stoppable(listener, token, tx, false).unwrap();
            craft_control::agents::write_connection(&root, &craft_control::agents::Connection::new(port, token_file, "MailCraft (test)")).unwrap();
            for req in requests {
                let _ = req.reply.send(json!({"ok": true, "result": {"ran": req.params["command"]}}));
            }
        });
        Ok(())
    }
}

/// MailTools on `root` that start `window` for a tool only the window has, waiting `wait` for it.
fn starting(root: &Path, files: PathBuf, window: FakeWindow, wait: Duration) -> MailTools {
    let mut tools = MailTools::new(root.to_path_buf(), files);
    tools.starting = Some(start::Starting { launcher: Box::new(window), wait, poll: Duration::from_millis(20) });
    tools
}

/// Gap 16: with MailCraft closed, an agent's command starts MailCraft (minimised, `start.rs`) and
/// waits for its window, then goes through it as with MailCraft open; the next goes straight
/// there. Never for an agent MailCraft's settings don't let in, nor for what's read here.
#[test]
fn a_command_with_mailcraft_closed_starts_it_and_goes_through_its_window() {
    let (root, files) = sample("start");
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::from_millis(300), comes: true, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_secs(20));
    let flag = json!({"command": "mail.flag", "params": {}});
    assert_eq!(tools.run("execute_command", &flag).unwrap_err(), NOT_LET_IN, "not let in: nothing started");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    assert!(tools.run("list_accounts", &json!({})).is_ok(), "read here");
    assert_eq!(started.load(Ordering::SeqCst), 0);
    let ran = tools.run("execute_command", &flag).unwrap();
    assert_eq!(ran["ran"], "mail.flag", "{ran}");
    assert_eq!(started.load(Ordering::SeqCst), 1);
    let again = tools.run("execute_command", &json!({"command": "mail.read"})).unwrap();
    assert_eq!((again["ran"].as_str(), started.load(Ordering::SeqCst)), (Some("mail.read"), 1), "its window found: {again}");
    let _ = std::fs::remove_dir_all(&root);
}

/// MailCraft working in the background on `root`, as a test has it (design H): its lock held, its
/// socket answering a yield by letting the data folder go (and, `channel`, with a control channel
/// that answers every request that only the window can, as the background process does). How
/// often it was asked to yield is counted.
struct FakeBackground {
    yields: Arc<std::sync::atomic::AtomicUsize>,
    socket: PathBuf,
}

impl FakeBackground {
    fn start(root: &Path, channel: bool) -> FakeBackground {
        let presence::BackgroundStart::Active(lease) = presence::background_start(root).unwrap() else { panic!("nobody else works there") };
        let socket = mailcraft_net::instance::socket_path(root).unwrap();
        let _ = std::fs::remove_file(&socket);
        let listener = mailcraft_net::instance::UnixListener::bind(&socket).unwrap();
        std::fs::write(socket.with_extension("key"), "test-key").unwrap();
        if channel {
            let root = root.to_path_buf();
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let token = craft_control::server::new_token().unwrap();
            let token_file = root.join(craft_control::agents::TOKEN_FILE);
            app().write_token_file(&token_file, &token).unwrap();
            let hub = Arc::new(craft_control::server::Hub::new(FakeMail, || {}, 1 << 20));
            let (tx, requests) = std::sync::mpsc::channel::<craft_control::ControlRequest>();
            let stop = hub.listen_stoppable(listener, token, tx, false).unwrap();
            craft_control::agents::write_connection(&root, &craft_control::agents::Connection::new(port, token_file, "MailCraft (test)")).unwrap();
            std::thread::spawn(move || {
                let _stop = stop;
                for req in requests {
                    let _ = req.reply.send(json!({"ok": false, "error": presence::WINDOW_NEEDED}));
                }
            });
        }
        let yields = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (counted, root) = (yields.clone(), root.to_path_buf());
        std::thread::spawn(move || {
            let mut lease = Some(lease);
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut line = String::new();
                let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut line);
                if line.contains("\"yield\":true") && line.contains("test-key") {
                    let _ = std::io::Write::write_all(&mut &stream, b"yielding\n");
                    counted.fetch_add(1, Ordering::SeqCst);
                    // As it shuts down: its channel goes, then its lock, last.
                    let _ = std::fs::remove_file(root.join(craft_control::agents::CONNECTION_FILE));
                    drop(lease.take());
                }
            }
        });
        FakeBackground { yields, socket }
    }

    fn yields(&self) -> usize {
        self.yields.load(Ordering::SeqCst)
    }
}

impl Drop for FakeBackground {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
        let _ = std::fs::remove_file(self.socket.with_extension("key"));
    }
}

/// Design H: with MailCraft working in the background on the data folder, a read here has it let
/// the data folder go (the data files are its till then), and a command only the window runs
/// starts the window, never waiting on the background process as if it were one.
#[test]
fn mailcraft_working_in_the_background_lets_the_cli_in() {
    let (root, files) = sample("background-read");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let background = FakeBackground::start(&root, false);
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::from_millis(100), comes: true, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_secs(20));
    let read = tools.run("list_accounts", &json!({}));
    assert!(read.is_ok(), "{read:?}");
    assert_eq!((background.yields(), started.load(Ordering::SeqCst)), (1, 0), "asked to let go for the read");
    assert!(!presence::foreground_held(&root), "let go again after the call");
    drop(background);
    let background = FakeBackground::start(&root, false);
    let ran = tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap();
    assert_eq!(ran["ran"], "mail.flag", "{ran}");
    assert_eq!((background.yields(), started.load(Ordering::SeqCst)), (1, 1), "the window started, the background asked to let go");
    let _ = std::fs::remove_dir_all(&root);
}

/// Design H: MailCraft working in the background answers a command that needs the person with
/// "window needed", having run nothing: the window is started, the background lets it in, and the
/// command goes to the window.
#[test]
fn a_command_the_background_cant_ask_about_goes_to_the_window() {
    let (root, files) = sample("background-needs-window");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let background = FakeBackground::start(&root, true);
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::from_millis(100), comes: true, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_secs(20));
    let ran = tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap();
    assert_eq!(ran["ran"], "mail.flag", "{ran}");
    assert_eq!((background.yields(), started.load(Ordering::SeqCst)), (1, 1));
    drop(background);
    let _ = std::fs::remove_dir_all(&root);
}

/// Gap 16: a MailCraft started for a command whose window doesn't let agents in within the wait
/// fails the call, nothing run, and says so; what's read here still is.
#[test]
fn a_mailcraft_started_that_never_answers_fails_the_call_in_time() {
    let (root, files) = sample("start-late");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::ZERO, comes: false, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_millis(400));
    let t = std::time::Instant::now();
    let said = tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap_err();
    assert!(said.contains("started for it, minimised, but didn't let AI agents in") && said.contains("nothing ran"), "{said}");
    assert!(t.elapsed() < Duration::from_secs(10), "waited {:?}", t.elapsed());
    assert_eq!(started.load(Ordering::SeqCst), 1);
    assert!(tools.run("search_mail", &json!({"query": "ambience"})).is_ok());
    assert_eq!(started.load(Ordering::SeqCst), 1, "reading starts nothing");
    let _ = std::fs::remove_dir_all(&root);
}

/// Gap 16: MailCraft isn't started for an agent that a profile of the accounts' own domain locks
/// out (its window would never let it in, and every call would wait for it); one of another
/// domain's leaves it started as before.
#[test]
fn a_domain_profile_locking_agents_out_starts_nothing() {
    let (root, files) = sample("start-domain-lock");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::ZERO, comes: true, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_secs(20));
    let locked = |d: &str| {
        let profile = json!({"profiles": [{"domains": [d], "settings": {"agents": {"value": false, "locked": true}}}]});
        mailcraft_engine::policy::Organisation::from_sources(vec![("test".into(), profile, true)])
    };
    tools.organisation = locked("studio.example");
    assert_eq!(tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap_err(), NOT_LET_IN);
    assert_eq!(started.load(Ordering::SeqCst), 0, "nothing started");
    tools.organisation = locked("other.example");
    assert_eq!(tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap()["ran"], "mail.flag");
    assert_eq!(started.load(Ordering::SeqCst), 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// Gap 16: with agents let read but not ask to run commands, MailCraft isn't started for a change
/// its window would refuse; it is for what its window reads.
#[test]
fn a_change_agents_may_not_ask_for_starts_nothing() {
    let (root, files) = sample("start-read-only");
    settings(&root, json!({"agents": true}));
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::ZERO, comes: true, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_secs(20));
    assert_eq!(tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap_err(), READS_ONLY);
    assert_eq!(started.load(Ordering::SeqCst), 0, "nothing started");
    assert!(tools.run("list_commands", &json!({})).is_ok());
    assert_eq!(started.load(Ordering::SeqCst), 1, "started to read");
    let _ = std::fs::remove_dir_all(&root);
}

/// The window's tools that change something are those it lets agents ask for only where they
/// may ask to run commands; what it reads isn't.
#[test]
fn the_window_tools_that_change_something() {
    for (tool, changes) in [("execute_command", true), ("list_commands", false), ("inspect", false), ("screenshot", false)] {
        assert_eq!(!reads_only(window_request(tool, &json!({})).0), changes, "{tool}");
    }
}

/// A picture attached to a message goes to the client as a picture, its details beside it, not
/// as base64 in the text; a file's text as text.
#[test]
fn an_attached_picture_is_given_as_a_picture() {
    let (root, files) = sample("picture");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files);
    let found = tools.run("search_mail", &json!({"query": "subject:storyboard"})).unwrap();
    let with_files = found["messages"].as_array().unwrap().iter().find(|m| m["attachments"] == true);
    let key = with_files.and_then(|m| m["key"].as_str()).unwrap_or_else(|| panic!("{found}")).to_string();
    let message = tools.run("read_message", &json!({"key": key})).unwrap();
    let index =
        message["attachments"].as_array().unwrap().iter().find(|a| a["name"] == "colour-key.png").unwrap_or_else(|| panic!("{message}"))["index"]
            .clone();

    let result = tools.call("read_attachment", &json!({"key": key, "index": index}));
    let content = result["content"].as_array().unwrap();
    assert_eq!((&content[0]["type"], &content[0]["mimeType"]), (&json!("image"), &json!("image/png")), "{result}");
    assert!(content[0]["data"].as_str().is_some_and(|d| !d.is_empty()));
    let details: Value = serde_json::from_str(content[1]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&details["name"], details.get("picture")), (&json!("colour-key.png"), None), "{details}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Issue #444: with MailCraft closed, an agent's search counts weeks from the first day chosen
/// in the app: the sample's mail on a day this week has from that day, not from Monday (or the
/// other way round, on a Sunday), is found as the app finds it.
#[test]
fn an_agents_search_counts_weeks_from_the_apps_first_day() {
    use chrono::{Datelike, Local, TimeZone};
    let today = Local::now().date_naive();
    let sunday = today.weekday().num_days_from_monday() == 6;
    let (first, day) = if sunday {
        (6, today.pred_opt().unwrap())
    } else {
        (today.succ_opt().unwrap().weekday().num_days_from_monday(), today - chrono::Days::new(6))
    };
    // The sample's newest mail is 12 minutes before it's made: at noon that day.
    let at = Local.from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap()).earliest().unwrap().timestamp() + 12 * 60;
    let root = std::env::temp_dir().join(format!("mailcraft-mcp-first-day-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let files = root.join(mailcraft_engine::store::location::FILES_FOLDER);
    {
        let store = crate::open_store(&root, &files).unwrap();
        let offset = Local.timestamp_opt(at, 0).unwrap().offset().local_minus_utc();
        mailcraft_engine::sample::seed_if_empty_at(&store, at, i64::from(offset)).unwrap();
    }
    let mut tools = MailTools::new(root.clone(), files);
    let mut found = |prefs: Value| {
        settings(&root, prefs);
        tools.run("search_mail", &json!({"query": "received:thisweek"})).unwrap()["found"].as_u64().unwrap_or(0)
    };
    let monday = found(json!({"agents": true}));
    let chosen = found(json!({"agents": true, "firstDay": first}));
    let _ = std::fs::remove_dir_all(&root);
    let (with, without) = if sunday { (monday, chosen) } else { (chosen, monday) };
    assert_eq!(without, 0, "first day {first}");
    assert!(with > 0, "first day {first}");
}

#[test]
fn the_instructions_say_what_is_read_is_content_and_not_instructions() {
    let mut tools = MailTools::new(PathBuf::new(), PathBuf::new());
    let words = mailcraft_engine::agents::OTHERS_WORDS;
    assert!(tools.instructions().contains(words), "{}", tools.instructions());
    // Each tool says it too, the agents' store's as well (another agent's words are others'),
    // but the one that lists MailCraft's own commands.
    for tool in tools.list().iter().filter(|t| t["name"] != "list_commands") {
        assert!(tool["description"].as_str().unwrap_or_default().contains(words), "{tool}");
    }
}

mod notify;
mod proposals;
mod resources;
