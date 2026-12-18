//! Design G: proposals through `mailcraft-cli mcp`, against a fake window that keeps one proposal
//! (no MailCraft is started): made at once, waited on by the CLI, and with MailCraft closed read
//! as gone without starting it.

use super::*;
use std::sync::Mutex;

/// The fake window's control methods, as MailCraft's channel names them.
struct FakeProposals;

impl craft_control::server::Protocol for FakeProposals {
    fn summary(&self, method: &str, _: &Value) -> craft_control::server::Summary {
        let effect = if matches!(method, "engine.propose" | "engine.withdraw") { Effect::Changes } else { Effect::ReadsOnly };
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
        json!({"methods": ["engine.propose", "engine.proposal", "engine.proposals", "engine.withdraw"]})
    }
}

/// A window on `root` keeping proposal `p5-1`: it answers waiting to the first `waiting` reads,
/// then ran. Each request it took is kept, with its params.
fn proposals_window(root: &Path, waiting: usize) -> Arc<Mutex<Vec<(String, Value)>>> {
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let kept = seen.clone();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let token = craft_control::server::new_token().unwrap();
    let token_file = root.join(craft_control::agents::TOKEN_FILE);
    app().write_token_file(&token_file, &token).unwrap();
    let hub = Arc::new(craft_control::server::Hub::new(FakeProposals, || {}, 1 << 20));
    let (tx, requests) = std::sync::mpsc::channel::<craft_control::ControlRequest>();
    let stop = hub.listen_stoppable(listener, token, tx, false).unwrap();
    craft_control::agents::write_connection(root, &craft_control::agents::Connection::new(port, token_file, "MailCraft (test)")).unwrap();
    std::thread::spawn(move || {
        let _stop = stop;
        let mut reads = 0;
        for req in requests {
            kept.lock().unwrap().push((req.method.clone(), req.params.clone()));
            let result = match req.method.as_str() {
                "engine.propose" => json!({"proposal": "p5-1", "command": req.params["command"], "state": "waiting"}),
                "engine.proposal" => {
                    reads += 1;
                    let state = if reads <= waiting { "waiting" } else { "ran" };
                    json!({"proposal": req.params["proposal"], "state": state})
                }
                _ => json!({"proposals": []}),
            };
            let _ = req.reply.send(json!({"ok": true, "result": result}));
        }
    });
    seen
}

#[test]
fn a_proposal_answers_at_once_and_get_proposal_waits_for_its_answer() {
    let (root, files) = sample("proposals");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let seen = proposals_window(&root, 2);
    let tools = MailTools::new(root.clone(), files);
    let mut server = Server::new(INFO, tools);
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "title": "Claude Code\u{7}"}}});
    assert!(server.handle_line(&init.to_string()).is_some());
    let mut tools = std::mem::replace(server.tools(), MailTools::new(PathBuf::new(), PathBuf::new()));
    assert_eq!(tools.client.as_deref(), Some("claude-code"), "a title with a control character isn't taken");
    let made = tools.run("propose_command", &json!({"command": "mail.flag", "params": {"keys": ["k"]}})).unwrap();
    assert_eq!((made["proposal"].as_str(), made["state"].as_str()), (Some("p5-1"), Some("waiting")), "{made}");
    let (method, sent) = seen.lock().unwrap()[0].clone();
    assert_eq!((method.as_str(), &sent["client"], &sent["params"]["keys"]), ("engine.propose", &json!("claude-code"), &json!(["k"])));
    // Read at once: waiting. Waited on: read again till it ran.
    assert_eq!(tools.run("get_proposal", &json!({"proposal": "p5-1"})).unwrap()["state"], "waiting");
    let t = std::time::Instant::now();
    let read = tools.run("get_proposal", &json!({"proposal": "p5-1", "waitMs": 20_000})).unwrap();
    assert_eq!(read["state"], "ran", "{read}");
    assert!(t.elapsed() >= Duration::from_millis(400) && t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    // A wait past the most is held to it, and a cancelled one stops.
    tools.cancelled.store(true, Ordering::Release);
    assert!(tools.run("get_proposal", &json!({"proposal": "p5-1", "waitMs": 999_999})).is_err(), "cancelled");
    let _ = std::fs::remove_dir_all(&root);
}

/// MailCraft closed while get_proposal waits: the proposal went with its window, so it reads
/// gone, not waiting as it last was.
#[test]
fn a_proposal_waited_on_reads_gone_once_mailcraft_closed() {
    let (root, files) = sample("proposals-gone");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let _seen = proposals_window(&root, usize::MAX);
    let mut tools = MailTools::new(root.clone(), files);
    let made = tools.run("propose_command", &json!({"command": "mail.flag"})).unwrap();
    assert_eq!(made["state"], "waiting", "{made}");
    let closing = root.clone();
    let closer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        craft_control::agents::remove_connection(&closing, std::process::id());
    });
    let read = tools.run("get_proposal", &json!({"proposal": "p5-1", "waitMs": 5000})).unwrap();
    closer.join().unwrap();
    assert_eq!(read["state"], "gone", "{read}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn with_mailcraft_closed_a_proposal_read_is_gone_and_starts_nothing() {
    let (root, files) = sample("proposals-closed");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let window = FakeWindow { root: root.clone(), after: Duration::ZERO, comes: true, started: started.clone() };
    let mut tools = starting(&root, files, window, Duration::from_secs(20));
    let gone = tools.run("get_proposal", &json!({"proposal": "p1-1", "waitMs": 5000})).unwrap();
    assert_eq!(gone["state"], "gone", "{gone}");
    assert_eq!(tools.run("withdraw_proposal", &json!({"proposal": "p1-1"})).unwrap()["state"], "gone");
    assert_eq!(tools.run("list_proposals", &json!({})).unwrap(), json!({"proposals": []}));
    assert_eq!(started.load(Ordering::SeqCst), 0, "nothing started to read");
    // A proposal starts MailCraft, as a command does.
    let made = tools.run("propose_command", &json!({"command": "mail.flag"})).unwrap();
    assert_eq!(made["ran"], "mail.flag", "{made}");
    assert_eq!(started.load(Ordering::SeqCst), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_proposal_tools_are_listed_and_ask_their_window_methods() {
    let (root, files) = sample("proposals-listed");
    let mut tools = MailTools::new(root.clone(), files);
    let listed = tools.list();
    for (name, method) in super::super::proposals::TOOLS {
        let tool = listed.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("{name} listed"));
        let read_only = tool["annotations"]["readOnlyHint"] == true;
        assert_eq!(read_only, reads_only(method), "{name}");
        assert_eq!(window_request(name, &json!({"proposal": "p1-1"})).0, method);
        assert!(MailTools::needs_window(name), "{name}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
