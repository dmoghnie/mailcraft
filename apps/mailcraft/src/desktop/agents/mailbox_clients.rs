//! Exercise two persistent stdio MCP clients through the desktop control listener.
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

pub(super) struct Client {
    process: Child,
    output: BufReader<ChildStdout>,
    next: u64,
}

// This test driver treats a closed pipe or malformed response as a failed assertion.
#[allow(clippy::unwrap_used)]
impl Client {
    pub(super) fn open(cli: &Path, root: &Path, name: &str) -> Self {
        let mut process = Command::new(cli).arg("--data").arg(root).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let mut c = Self { process, output, next: 0 };
        c.request("initialize", json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":name,"version":"1"}}));
        c.write(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        c
    }

    fn write(&mut self, v: Value) {
        let input = self.process.stdin.as_mut().unwrap();
        writeln!(input, "{v}").unwrap();
        input.flush().unwrap();
    }

    pub(super) fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        self.write(json!({"jsonrpc":"2.0","id":self.next,"method":method,"params":params}));
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "MCP client closed");
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == self.next {
                assert!(reply.get("error").is_none(), "MCP request failed");
                return reply["result"].clone();
            }
        }
    }

    pub(super) fn call(&mut self, tool: &str, args: Value) -> Value {
        let result = self.request("tools/call", json!({"name":tool,"arguments":args}));
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_ne!(result["isError"], true, "{tool}: {text}");
        serde_json::from_str(text).unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.process.stdin.take();
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn separate_mcp_processes_exchange_a_request_and_reply() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-mailbox-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let ctx = egui::Context::default();
    let store = store::Events::start(&root, ctx.clone()).unwrap();
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = Channel::new(Some(root.clone()));
    channel.follow(&mut app, &ctx, Some(&store));
    let path = root.clone();
    let clients = std::thread::spawn(move || {
        let mut a = Client::open(&cli, &path, "one");
        let mut b = Client::open(&cli, &path, "two");
        let a_session = a.call("create_agent_session", json!({"agent":"Planner","run":"Review agenda"}));
        let b_session = b.call("create_agent_session", json!({}));
        assert_ne!(a_session["session"], b_session["session"]);
        let with = |session: &Value, mut fields: Value| {
            fields["session"] = session["session"].clone();
            fields["credential"] = session["credential"].clone();
            fields
        };
        let id = a.call("create_agent_conversation", with(&a_session, json!({"recipients":[b_session["session"]]})))["conversation"].clone();
        let read = json!({"conversation":id,"limit":8});
        let mut wait = read.clone();
        wait["waitMs"] = json!(100);
        let started = Instant::now();
        let empty = b.call("read_agent_messages", with(&b_session, wait.clone()));
        assert!(empty["messages"].as_array().unwrap().is_empty());
        assert!(started.elapsed() >= Duration::from_millis(100));
        wait["waitMs"] = json!(3000);
        let (first, inbox) = std::thread::scope(|threads| {
            let listener = threads.spawn(|| b.call("read_agent_messages", with(&b_session, wait)));
            std::thread::sleep(Duration::from_millis(200));
            assert!(!listener.is_finished());
            let first = a.call("send_agent_message", with(&a_session, json!({"conversation":id,"requestId":"q","body":"Ready?"})))["message"].clone();
            let sent = Instant::now();
            let inbox = listener.join().unwrap();
            assert!(sent.elapsed() < Duration::from_secs(2), "notification woke the pending request before its deadline");
            (first, inbox)
        });
        assert_eq!(inbox["messages"][0]["body"], "Ready?");
        b.call("send_agent_message", with(&b_session, json!({"conversation":id,"requestId":"r","body":"Ready.","replyTo":first})));
        let reply = a.call("read_agent_messages", with(&a_session, read));
        assert_eq!(reply["messages"][1]["body"], "Ready.");
        assert_eq!(reply["messages"][1]["replyTo"], first);
        let mut c = Client::open(&cli, &path, "three");
        let c_session = c.call("create_agent_session", json!({}));
        let group =
            a.call("create_agent_conversation", with(&a_session, json!({"recipients":[b_session["session"],c_session["session"]]})))["conversation"]
                .clone();
        let page = json!({"conversation":group,"limit":8});
        let mut outsider = Client::open(&cli, &path, "outsider");
        let outsider_session = outsider.call("create_agent_session", json!({}));
        let denied = outsider.request("tools/call", json!({"name":"read_agent_messages","arguments":with(&outsider_session,page.clone())}));
        assert_eq!(denied["isError"], true);
        let send = |client: &mut Client, session: &Value, body: &str, reply: Option<&Value>| {
            let mut message = json!({"conversation":group,"requestId":body,"body":body});
            if let Some(parent) = reply {
                message["replyTo"] = parent.clone();
            }
            client.call("send_agent_message", with(session, message))["message"].clone()
        };
        let opening = send(&mut a, &a_session, "Review?", None);
        let seen = c.call("read_agent_messages", with(&c_session, page.clone()));
        assert_eq!(seen["messages"][0]["id"], opening);
        c.call("acknowledge_agent_message", with(&c_session, json!({"conversation":group,"message":opening})));
        drop(c);
        let response = send(&mut b, &b_session, "Reviewed.", Some(&opening));
        let mut c = Client::open(&cli, &path, "three-reconnected");
        let caught_up = c.call("read_agent_messages", with(&c_session, page.clone()));
        let unread = caught_up["messages"].as_array().unwrap();
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0]["id"], response);
        assert_eq!(unread[0]["replyTo"], opening);
        let last = send(&mut c, &c_session, "Confirmed.", Some(&response));
        let transcript = a.call("read_agent_messages", with(&a_session, page));
        let messages = transcript["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[2]["id"], last);
        assert_eq!(messages[2]["sender"], c_session["session"]);
    });
    let start = Instant::now();
    while !clients.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(60), "clients timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, _, _) in &channel.asking {
            app.agent_decide(*ticket, true, false);
        }
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    clients.join().unwrap();
    store.follow(&mut app);
    assert_eq!(app.agents_log().filter(|r| r.what.starts_with("agent.message.")).count(), 5);
    channel.stop();
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// One agent writes a script draft and shares it, a second reviews and runs it, and the person
/// keeps it in the window: a kept script with both agents' names. A second draft the person
/// doesn't keep is marked rejected and kept nowhere.
#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn agents_write_and_review_a_script_the_person_keeps_with_both_names() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-scripts-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let ctx = egui::Context::default();
    let store = store::Events::start(&root, ctx.clone()).unwrap();
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = Channel::new(Some(root.clone()));
    channel.follow(&mut app, &ctx, Some(&store));
    let path = root.clone();
    let clients = std::thread::spawn(move || {
        let mut a = Client::open(&cli, &path, "writer");
        let mut b = Client::open(&cli, &path, "reviewer");
        let a_session = a.call("create_agent_session", json!({"agent":"Writer","run":"Draft a script"}));
        let b_session = b.call("create_agent_session", json!({"agent":"Reviewer","run":"Check it"}));
        let with = |session: &Value, mut fields: Value| {
            fields["session"] = session["session"].clone();
            fields["credential"] = session["credential"].clone();
            fields
        };
        let write = |client: &mut Client, name: &str| {
            let fields = json!({"name":name,"about":"Adds one","source":"let n = 41;\nn + 1","fromMail":false});
            client.call("write_agent_script", with(&a_session, fields))["draft"].clone()
        };
        let draft = write(&mut a, "add_one");
        let refused =
            |client: &mut Client, tool: &str, args: Value| client.request("tools/call", json!({"name":tool,"arguments":args}))["isError"] == true;
        // Not shared yet, the reviewer can't read it; and nobody reviews their own draft.
        assert!(refused(&mut b, "read_agent_script", with(&b_session, json!({"draft":draft}))));
        a.call("share_agent_script", with(&a_session, json!({"draft":draft,"withSession":b_session["session"]})));
        assert!(refused(&mut a, "review_agent_script", with(&a_session, json!({"draft":draft,"verdict":"keep"}))));
        b.call("review_agent_script", with(&b_session, json!({"draft":draft,"verdict":"keep","notes":"It only reads"})));
        assert_eq!(b.call("run_agent_script", with(&b_session, json!({"draft":draft})))["value"], 42);
        // Only its author puts it to the person.
        assert!(refused(&mut b, "propose_agent_script", with(&b_session, json!({"draft":draft}))));
        assert_eq!(a.call("propose_agent_script", with(&a_session, json!({"draft":draft})))["kept"], "add_one");
        let unwanted = write(&mut a, "unwanted");
        assert!(refused(&mut a, "propose_agent_script", with(&a_session, json!({"draft":unwanted}))));
        // The window's answers reach the store a moment after they are given.
        let state =
            |client: &mut Client, id: &Value| client.call("read_agent_script", with(&a_session, json!({"draft":id})))["draft"]["state"].clone();
        let since = Instant::now();
        while state(&mut a, &draft) != "kept" || state(&mut a, &unwanted) != "rejected" {
            assert!(since.elapsed() < Duration::from_secs(10), "the answers weren't recorded");
            std::thread::sleep(Duration::from_millis(20));
        }
        let read = b.call("read_agent_script", with(&b_session, json!({"draft":draft})));
        assert_eq!(read["draft"]["reviews"][0]["reviewer"]["agent"], "Reviewer");
    });
    let mut decided = std::collections::BTreeSet::new();
    let mut proposals = 0;
    let start = Instant::now();
    while !clients.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(60), "clients timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, req, _) in &channel.asking {
            if !decided.insert(*ticket) {
                continue;
            }
            // The person keeps the first script put to them and not the second.
            let keep = if req.method == "agents.scriptPropose" {
                proposals += 1;
                proposals == 1
            } else {
                true
            };
            app.agent_decide(*ticket, keep, false);
        }
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    clients.join().unwrap();
    let kept = app.session.ai.assistant.kept_scripts();
    let script = kept.iter().find(|k| k.name == "add_one").expect("kept");
    let by = script.authorship.as_ref().expect("authorship");
    assert_eq!((by.author.agent.as_str(), by.reviews[0].reviewer.agent.as_str(), by.reviews[0].verdict.as_str()), ("Writer", "Reviewer", "keep"));
    assert!(!kept.iter().any(|k| k.name == "unwanted"));
    channel.stop();
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// Hold both approvals in the desktop while the stdio owner cancels, closes stdin or is killed.
/// Even an Allow click before the next desktop poll cannot run the abandoned command.
#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn a_client_that_cancels_closes_or_is_killed_only_withdraws_its_own_approval() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-cancel-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let ctx = egui::Context::default();
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = Channel::new(Some(root.clone()));
    channel.follow(&mut app, &ctx, None);
    for leaves in ["cancel", "eof", "killed"] {
        let mut origin = Client::open(&cli, &root, "origin");
        let mut other = Client::open(&cli, &root, "other");
        let request =
            json!({"jsonrpc":"2.0","id":"same-id","method":"tools/call","params":{"name":"execute_command","arguments":{"command":"view.calendar"}}});
        origin.write(request.clone());
        let wait = |n, app: &mut MailApp, channel: &mut Channel| {
            let since = Instant::now();
            while channel.asking.len() != n {
                assert!(since.elapsed() < Duration::from_secs(10), "waiting for {n} approvals");
                channel.follow(app, &ctx, None);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(1, &mut app, &mut channel);
        other.write(request);
        wait(2, &mut app, &mut channel);
        if leaves == "killed" {
            origin.process.kill().unwrap();
            origin.process.wait().unwrap();
        } else if leaves == "eof" {
            drop(origin.process.stdin.take());
        } else {
            origin.write(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"same-id"}}));
        }
        let since = Instant::now();
        while !channel.asking[0].1.ticket.is_cancelled() {
            assert!(since.elapsed() < Duration::from_secs(5), "{leaves}: the approval was not withdrawn from the originating control connection");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!channel.asking[1].1.ticket.is_cancelled());
        app.agent_decide(channel.asking[0].0, true, true);
        assert_eq!(app.session.module, mailcraft_engine::Module::Mail);
        app.agent_decide(channel.asking[1].0, true, false);
        assert_eq!(app.session.module, mailcraft_engine::Module::Calendar);
        channel.follow(&mut app, &ctx, None);
        app.session.run("view.mail", &json!({})).unwrap();
        assert_eq!(app.session.module, mailcraft_engine::Module::Mail);
    }
    channel.stop();
    let _ = std::fs::remove_dir_all(root);
}
