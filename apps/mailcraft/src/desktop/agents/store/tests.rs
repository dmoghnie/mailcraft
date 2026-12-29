use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{MailApp, NullBackend, NullServices};
use serde_json::json;

#[test]
fn failed_store_start_replies_to_queued_and_later_directory_calls() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-unavailable-{}", std::process::id()));
    let data = root.join("agent-store");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("PG_VERSION"), "unsupported").unwrap();
    let store = Events::start(&root, egui::Context::default()).unwrap();
    for _ in 0..2 {
        let (req, answer) = ControlRequest::new("agents.sessions", json!({"credentials":["synthetic-sensitive-argument"],"limit":5}));
        store.request(req);
        let response = answer.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(response, json!({"ok":false,"error":STORE_UNAVAILABLE}));
    }
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_saved_by_a_newer_version_is_named_as_such_and_left_untouched() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-newer-{}", std::process::id()));
    let cluster = root.join("agent-store");
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&cluster).await.unwrap();
        db.exec("UPDATE agent_store_version SET version=99").await.unwrap();
        db.close().await.unwrap();
    });
    let store = Events::start(&root, egui::Context::default()).unwrap();
    // Each request retries the store, and the window is told once.
    for _ in 0..2 {
        let (req, answer) = ControlRequest::new("agents.sessions", json!({"limit":5}));
        store.request(req);
        assert_eq!(answer.recv_timeout(Duration::from_secs(60)).unwrap(), json!({"ok":false,"error":STORE_UNAVAILABLE}));
    }
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    store.follow(&mut app);
    let said = app.session.notices.iter().map(|notice| notice.text.as_str()).collect::<Vec<_>>();
    assert_eq!(said, ["Agent storage is off: it was saved by a newer version of MailCraft. Update MailCraft to use it. Nothing in it was changed."]);
    drop(store);
    pollster::block_on(async {
        let error = mailcraft_agent_store::open(&cluster).await.err().unwrap();
        assert_eq!(mailcraft_agent_store::refusal(&error), Some(mailcraft_agent_store::Refusal::Newer));
    });
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replay_request_checks_credentials_and_returns_only_session_events() {
    let root = std::env::temp_dir().join(format!("mailcraft-replay-{}", std::process::id()));
    // Initialize the empty cluster before timing requests. First startup runs initdb.
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let create = || {
        let store = Events::start(&root, egui::Context::default()).unwrap();
        let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
        app.session.prefs.agents = true;
        app.session.prefs.agents_run = true;
        let mut channel = super::super::Channel::new(None);
        let mut ask = || {
            let (req, reply) = ControlRequest::new("agents.sessionCreate", json!({}));
            let mailcraft_ui_egui::AgentAnswer::Asking(ticket) = app.agent_request(&req.method, &req.params) else {
                panic!("session creation requires approval");
            };
            channel.asking.push((ticket, req, std::time::Instant::now()));
            (ticket, reply)
        };
        let (approved, reply) = ask();
        let (denied, refusal) = ask();
        app.agent_decide(denied, false, false);
        app.agent_decide(approved, true, false);
        channel.answer_decided(&mut app, Some(&store));
        let rejected = refusal.recv_timeout(std::time::Duration::from_secs(1)).unwrap();
        assert_eq!(rejected["ok"], false);
        assert!(rejected.get("result").is_none());
        let answer = reply.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        assert_eq!(answer["ok"], true);
        (answer["result"]["session"].as_i64().unwrap(), answer["result"]["credential"].as_str().unwrap().to_owned())
    };
    let (session, credential) = create();
    let (other_session, other_credential) = create();
    assert_ne!(session, other_session);
    assert_ne!(credential, other_credential);
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let (req, answer) = ControlRequest::new("agents.sessions", json!({"credentials":[credential], "limit":10}));
    store.request(req);
    let reply = answer.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    assert_eq!(reply["ok"], true);
    let runs = reply["result"]["sessions"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["session"], session);
    let row = runs[0].as_object().unwrap();
    assert_eq!(
        row.keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(),
        ["agent", "lastActivity", "run", "session", "started"].into_iter().collect()
    );
    assert!(!reply.to_string().contains(&credential));
    assert!(!reply.to_string().contains(&other_credential));
    let request = |params| {
        let (req, reply) = ControlRequest::new("agents.events", params);
        store.request(req);
        reply.recv_timeout(std::time::Duration::from_secs(30)).unwrap()
    };
    assert_eq!(request(json!({"session": session, "credential": other_credential, "after": 0, "limit": 10}))["ok"], false);
    assert_eq!(request(json!({"session": session}))["ok"], false);
    assert_eq!(request(json!({"session": session, "credential": "0".repeat(36), "after": 0, "limit": 10}))["ok"], false);
    assert_eq!(request(json!({"session": session, "credential": credential, "after": 0, "limit": 0}))["ok"], false);
    let reply = request(json!({"session": session, "credential": credential, "after": 0, "limit": 10}));
    assert_eq!(reply["result"]["events"][0]["kind"], "session.started");
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn approved_sessions_exchange_and_resume_direct_and_group_conversations() {
    let root = std::env::temp_dir().join(format!("mailcraft-mailbox-roundtrip-{}", std::process::id()));
    // Set up the cluster before timing the control requests. A cold initdb can exceed
    // the RPC deadline on a busy build volume.
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = super::super::Channel::new(None);
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let mut approved = |method: &str, params| {
        let (req, response) = ControlRequest::new(method, params);
        let mailcraft_ui_egui::AgentAnswer::Asking(ticket) = app.agent_request(method, &req.params) else { panic!("approval required") };
        channel.asking.push((ticket, req, std::time::Instant::now()));
        app.agent_decide(ticket, true, false);
        channel.answer_decided(&mut app, Some(&store));
        let answer = response.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        assert_eq!(answer["ok"], true, "{}", answer["error"]);
        answer["result"].clone()
    };
    let a = approved("agents.sessionCreate", json!({}));
    let b = approved("agents.sessionCreate", json!({}));
    let addressed = |session: &serde_json::Value, mut fields: serde_json::Value| {
        fields["session"] = session["session"].clone();
        fields["credential"] = session["credential"].clone();
        fields
    };
    let conversation = approved("agents.conversationCreate", addressed(&a, json!({"recipients":[b["session"]]})))["conversation"].clone();
    let question = addressed(&a, json!({"conversation":conversation,"body":"Ready?","requestId":"q"}));
    let first = approved("agents.messageSend", question.clone())["message"].clone();
    assert_eq!(approved("agents.messageSend", question)["message"], first);
    let read = |store: &Events, who, conversation: &serde_json::Value| {
        let (req, response) = ControlRequest::new("agents.messages", addressed(who, json!({"conversation":conversation,"limit":8})));
        store.request(req);
        let answer = response.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        assert_eq!(answer["ok"], true);
        answer["result"]["messages"].clone()
    };
    assert_eq!(read(&store, &b, &conversation)[0]["body"], "Ready?");
    let ack = approved("agents.messageAcknowledge", addressed(&b, json!({"conversation":conversation,"message":first})));
    assert_eq!(ack["acknowledged"], first);
    let second = approved("agents.messageSend", addressed(&b, json!({"conversation":conversation,"body":"Ready.","replyTo":first,"requestId":"r"})))
        ["message"]
        .clone();
    let third = approved("agents.sessionCreate", json!({}));
    let outsider = approved("agents.sessionCreate", json!({}));
    let group = approved("agents.conversationCreate", addressed(&a, json!({"recipients":[b["session"],third["session"]]})))["conversation"].clone();
    let mut reply_to = None;
    for (member, body) in [(&a, "Question"), (&b, "First response"), (&third, "Second response")] {
        let mut fields = json!({"conversation":group,"body":body,"requestId":"first-post"});
        if let Some(parent) = reply_to {
            fields["replyTo"] = parent;
        }
        reply_to = Some(approved("agents.messageSend", addressed(member, fields))["message"].clone());
    }
    let (req, response) = ControlRequest::new("agents.messages", addressed(&outsider, json!({"conversation":group,"limit":8})));
    store.request(req);
    let refused = response.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    assert_eq!(refused["ok"], false);
    assert!(refused.get("result").is_none());
    let membership = |active| addressed(&a, json!({"conversation":group,"member":outsider["session"],"active":active}));
    assert_eq!(approved("agents.memberSet", membership(true))["active"], true);
    assert_eq!(read(&store, &outsider, &group).as_array().unwrap().len(), 3);
    assert_eq!(approved("agents.memberSet", membership(false))["active"], false);
    let (req, response) = ControlRequest::new("agents.messages", addressed(&outsider, json!({"conversation":group,"limit":8})));
    store.request(req);
    assert_eq!(response.recv_timeout(std::time::Duration::from_secs(30)).unwrap()["ok"], false);
    store.follow(&mut app);
    let received = app.agents_log().filter(|line| line.what.starts_with("agent.message.")).count();
    assert_eq!(received, 5, "one notification per committed direct or group message");
    let (waiting, pending) = ControlRequest::new(
        "agents.messages",
        addressed(
            &b,
            json!({
                "conversation":conversation, "after":second, "limit":1, "waitMs":3000
            }),
        ),
    );
    store.request(waiting);
    // A later request completes while the previous read is parked.
    assert_eq!(read(&store, &a, &conversation).as_array().unwrap().len(), 2);
    drop(store);
    assert_eq!(pending.recv_timeout(Duration::from_secs(1)).unwrap(), json!({"ok":false,"error":"agent store stopped"}));
    assert!(!root.join("agent-store/postmaster.pid").exists(), "the worker closed its own cluster");
    let reopened = Events::start(&root, egui::Context::default()).unwrap();
    let transcript = read(&reopened, &a, &conversation);
    assert_eq!(transcript.as_array().unwrap().len(), 2);
    assert_eq!(transcript[1]["replyTo"], first);
    assert_eq!(transcript[1]["sender"], b["session"]);
    let resumed = read(&reopened, &b, &conversation);
    assert_eq!(resumed.as_array().unwrap().len(), 1);
    assert_eq!(resumed[0]["id"], second);
    for member in [&a, &b, &third] {
        let group_messages = read(&reopened, member, &group);
        let messages = group_messages.as_array().unwrap();
        assert_eq!(messages.len(), 3);
        for (message, sender) in messages.iter().zip([&a, &b, &third]) {
            assert_eq!(message["sender"], sender["session"]);
        }
        assert_eq!(messages[1]["replyTo"], messages[0]["id"]);
        assert_eq!(messages[2]["replyTo"], messages[1]["id"]);
    }
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_event_reaches_the_windows_agent_activity_list() {
    let (send, rows) = sync_channel(2);
    let events = Events {
        notices: Some(rows),
        requests: None,
        meanings: Arc::new(Mutex::new(None)),
        worker: None,
        stopping: Arc::new(AtomicBool::new(false)),
        socket: Arc::new(Mutex::new(None)),
    };
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));

    send.send(Notice::Event(17)).unwrap();
    events.follow(&mut app);
    events.follow(&mut app);
    assert_eq!(app.agents_log().map(|line| line.what.as_str()).collect::<Vec<_>>(), ["agent.event.17"]);
}

// The cargo test harness owns main() when running the desktop unit tests.
#[test]
#[ignore = "entry point for the private test helper"]
fn private_database_helper() {
    let cluster = std::env::var_os("MAILCRAFT_TEST_STORE_DIR").unwrap();
    start_tests::as_the_test_says(std::path::Path::new(&cluster));
    let result = mailcraft_agent_store::unix_worker::serve(std::path::Path::new(&cluster), &std::env::current_exe().unwrap());
    // The parent owns stdout as a notification socket; the test harness must not write a summary into it.
    std::process::exit(i32::from(result.is_err()));
}

#[test]
fn parked_mailbox_reads_only_query_after_a_message_or_deadline() {
    let changed = Arc::new(AtomicBool::new(false));
    let mut bridge = Bridge {
        // Any attempted query fails immediately. A parked read must keep its reply pending.
        exe: PathBuf::new(),
        cluster: PathBuf::new(),
        mailbox_changed: changed.clone(),
        stop: Arc::new(AtomicBool::new(false)),
        socket: Arc::new(Mutex::new(None)),
        client: None,
        told_unavailable: false,
        told_why: false,
        told_behind: false,
        pace: Pace::default(),
        retry: None,
        offered: None,
        notices: sync_channel(1).0,
        ctx: egui::Context::default(),
    };
    let mut pending = Vec::new();
    let mut replies = Vec::new();
    for _ in 0..16 {
        let (req, receiver) = ControlRequest::new("agents.messages", json!({}));
        pending.push((req, Instant::now() + Duration::from_secs(30)));
        replies.push(receiver);
    }
    for _ in 0..32 {
        bridge.poll(&mut pending);
    }
    assert_eq!(pending.len(), 16);
    assert!(replies.iter().all(|r| r.try_recv().is_err()));
    pending[0].1 = Instant::now();
    bridge.poll(&mut pending);
    assert_eq!(pending.len(), 15);
    assert_eq!(replies[0].try_recv().unwrap()["ok"], false);
    changed.store(true, Ordering::Release);
    bridge.poll(&mut pending);
    assert!(pending.is_empty());
    assert!(replies[1..].iter().all(|r| r.try_recv().unwrap()["ok"] == false));
}

/// A request the person allows in the window, through the agents' store: its result.
#[allow(clippy::unwrap_used, clippy::panic)]
fn allowed(app: &mut MailApp, channel: &mut super::super::Channel, store: &Events, method: &str, params: serde_json::Value) -> serde_json::Value {
    let (req, response) = ControlRequest::new(method, params);
    let mailcraft_ui_egui::AgentAnswer::Asking(ticket) = app.agent_request(method, &req.params) else { panic!("approval required") };
    channel.asking.push((ticket, req, Instant::now()));
    app.agent_decide(ticket, true, false);
    channel.answer_decided(app, Some(store));
    let answer = response.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(answer["ok"], true, "{}", answer["error"]);
    answer["result"].clone()
}

/// The issue's whole story: one session writes a draft, a second reviews it, the person keeps it
/// in the window, and it is a kept script with both names on it, marked kept in the store.
#[test]
fn a_draft_one_session_writes_and_another_reviews_is_kept_with_both_names_once_allowed() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-script-kept-{}", std::process::id()));
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = super::super::Channel::new(None);
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let a = allowed(&mut app, &mut channel, &store, "agents.sessionCreate", json!({"agent":"Writer","run":"Draft a script"}));
    let b = allowed(&mut app, &mut channel, &store, "agents.sessionCreate", json!({"agent":"Reviewer","run":"Check it"}));
    let addressed = |session: &serde_json::Value, mut fields: serde_json::Value| {
        fields["session"] = session["session"].clone();
        fields["credential"] = session["credential"].clone();
        fields
    };
    let write = addressed(&a, json!({"name":"waiting_long","about":"Mail waiting long","source":"let n = 41;\nn + 1","fromMail":false}));
    let draft = allowed(&mut app, &mut channel, &store, "agents.scriptWrite", write)["draft"].clone();
    allowed(&mut app, &mut channel, &store, "agents.scriptShare", addressed(&a, json!({"draft":draft,"withSession":b["session"]})));
    allowed(&mut app, &mut channel, &store, "agents.scriptReview", addressed(&b, json!({"draft":draft,"verdict":"keep","notes":"Fine"})));

    // Proposed, the window asks about the draft as the store gives it; nothing is kept before.
    let (req, response) = ControlRequest::new("agents.scriptPropose", addressed(&a, json!({"draft":draft})));
    channel.fetch_draft(&app, req, Some(&store));
    let deadline = Instant::now() + Duration::from_secs(30);
    while channel.asking.is_empty() && Instant::now() < deadline {
        channel.take_fetched(&mut app);
        std::thread::sleep(Duration::from_millis(20));
    }
    let ticket = channel.asking.first().map(|(ticket, ..)| *ticket).expect("the person is asked");
    assert!(app.session.kept_script_revision("waiting_long").is_none());
    app.agent_decide(ticket, true, false);
    channel.answer_decided(&mut app, Some(&store));
    let answer = response.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!((&answer["ok"], &answer["result"]["kept"]), (&json!(true), &json!("waiting_long")), "{answer}");
    let listed = app.session.run("script.list", &json!({})).unwrap();
    let kept = listed["scripts"].as_array().unwrap().iter().find(|k| k["name"] == "waiting_long").cloned().expect("kept");
    assert_eq!((&kept["creator"], &kept["authorship"]["draft"]), (&json!("agent"), &draft));
    assert_eq!(kept["authorship"]["author"]["agent"], "Writer");
    assert_eq!(kept["authorship"]["reviews"][0]["reviewer"]["agent"], "Reviewer");

    // The store records the person's answer.
    store.follow(&mut app);
    let state = || {
        let (req, response) = ControlRequest::new("agents.script", addressed(&b, json!({"draft":draft})));
        store.request(req);
        response.recv_timeout(Duration::from_secs(30)).unwrap()["result"]["draft"]["state"].clone()
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while state() != "kept" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(state(), "kept");

    // A draft that changes a kept script carries the revision the window recorded, never the agent's.
    let changes =
        addressed(&a, json!({"name":"tidy","about":"Tidies","source":"1","baseScript":"tidy","baseRevision":"f".repeat(64),"fromMail":false}));
    let tidy = allowed(&mut app, &mut channel, &store, "agents.scriptWrite", changes)["draft"].clone();
    let (req, response) = ControlRequest::new("agents.script", addressed(&a, json!({"draft":tidy})));
    store.request(req);
    let read = response.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(read["result"]["draft"]["baseRevision"], json!(app.session.kept_script_revision("tidy").unwrap()));
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// A claim's renewal and release go to the store without waiting for the person: a renewal that
/// waited could outlast the lease it renews, and the task would go to another session while its
/// claimer still worked on it. With agents let run no commands, neither is stored.
#[test]
fn a_claims_renewal_is_not_asked_about_so_it_outlasts_the_first_lease() {
    let root = std::env::temp_dir().join(format!("mailcraft-task-renewal-{}", std::process::id()));
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = super::super::Channel::new(None);
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let mut approved = |app: &mut MailApp, method: &str, params| {
        let (req, response) = ControlRequest::new(method, params);
        let mailcraft_ui_egui::AgentAnswer::Asking(ticket) = app.agent_request(method, &req.params) else { panic!("{method}: approval required") };
        channel.asking.push((ticket, req, Instant::now()));
        app.agent_decide(ticket, true, false);
        channel.answer_decided(app, Some(&store));
        let answer = response.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(answer["ok"], true, "{method}: {}", answer["error"]);
        answer["result"].clone()
    };
    let unasked = |app: &MailApp, method: &str, params| {
        let (req, response) = ControlRequest::new(method, params);
        assert!(super::super::to_store(app, req, Some(&store)).is_none(), "{method} was left for the window");
        assert!(!app.agents_waiting(), "{method} was asked about");
        response.recv_timeout(Duration::from_secs(30)).unwrap()
    };
    let addressed = |session: &Value, mut fields: Value| {
        fields["session"] = session["session"].clone();
        fields["credential"] = session["credential"].clone();
        fields
    };
    let offerer = approved(&mut app, "agents.sessionCreate", json!({}));
    let worker = approved(&mut app, "agents.sessionCreate", json!({}));
    let other = approved(&mut app, "agents.sessionCreate", json!({}));
    let task = approved(&mut app, "agents.taskOffer", addressed(&offerer, json!({"title":"Draft the agenda"})))["task"].clone();
    let claim = approved(&mut app, "agents.taskClaim", addressed(&worker, json!({"task":task,"leaseSeconds":5})));
    let first_lease = claim["leaseUntil"].as_i64().unwrap();
    let renewed = unasked(&app, "agents.taskRenew", addressed(&worker, json!({"task":task,"leaseSeconds":60})));
    assert!(renewed["result"]["leaseUntil"].as_i64().unwrap() >= first_lease + 50, "{renewed}");
    // Past the first lease, the task is still the worker's.
    let past = std::time::UNIX_EPOCH + Duration::from_secs(u64::try_from(first_lease + 1).unwrap());
    while std::time::SystemTime::now() < past {
        std::thread::sleep(Duration::from_millis(100));
    }
    let taken = approved(&mut app, "agents.taskClaim", addressed(&other, json!({"task":task})));
    assert_eq!((taken["claimed"].as_bool(), &taken["claimer"]), (Some(false), &worker["session"]));
    // Agents let run no commands: neither a renewal nor a release is stored.
    app.session.prefs.agents_run = false;
    for method in ["agents.taskRenew", "agents.taskRelease"] {
        let refused = unasked(&app, method, addressed(&worker, json!({"task":task})));
        assert_eq!(refused, json!({"ok":false,"error":super::super::STORE_CHANGES_OFF}));
    }
    app.session.prefs.agents_run = true;
    assert_eq!(unasked(&app, "agents.taskRelease", addressed(&worker, json!({"task":task})))["result"]["state"], "offered");
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_statement_running_holds_up_no_other_request() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-statement-{}", std::process::id()));
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let send = |method: &str, params: Value| {
        let (req, answer) = ControlRequest::new(method, params);
        store.request(req);
        answer
    };
    let ask = |method: &str, params: Value| send(method, params).recv_timeout(Duration::from_secs(60)).unwrap();
    let with = |session: &Value, mut fields: Value| {
        fields["session"] = session["result"]["session"].clone();
        fields["credential"] = session["result"]["credential"].clone();
        fields
    };
    let sleeper = ask("agents.sessionCreate", json!({"agent":"Sleeper"}));
    let other = ask("agents.sessionCreate", json!({"agent":"Other"}));
    assert_eq!(ask("agents.sqlQuery", with(&sleeper, json!({"sql":"SELECT 1"})))["result"]["rows"], json!([["1"]]));
    let slow = send("agents.sqlQuery", with(&sleeper, json!({"sql":"SELECT pg_sleep(4)"})));
    std::thread::sleep(Duration::from_millis(300));
    // While it runs, the store answers the other requests: the agents' and the window's.
    let started = Instant::now();
    let noted = ask("agents.scratchWrite", with(&other, json!({"key":"k","value":"v"})));
    assert_eq!(noted["ok"], true, "{noted}");
    let (reply, usage) = std::sync::mpsc::channel();
    let session = sleeper["result"]["session"].as_i64().unwrap();
    let work = mailcraft_ui_egui::StorageRequest { work: mailcraft_ui_egui::StorageWork::Usage(session), reply };
    store.requests.as_ref().unwrap().send(Work::Storage(work)).unwrap();
    assert!(usage.recv_timeout(Duration::from_secs(10)).unwrap().is_ok());
    assert!(started.elapsed() < Duration::from_secs(2), "held up for {:?}", started.elapsed());
    // A session's next statement doesn't wait behind its last: it is refused, saying why.
    let again = ask("agents.sqlQuery", with(&sleeper, json!({"sql":"SELECT 1"})));
    assert!(again["error"].as_str().unwrap().contains("previous statement"), "{again}");
    // Another session's statement waits only for the one running.
    assert_eq!(ask("agents.sqlQuery", with(&other, json!({"sql":"SELECT 2"})))["result"]["rows"], json!([["2"]]));
    let answer = slow.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(ask("agents.sqlQuery", with(&sleeper, json!({"sql":"SELECT 3"})))["result"]["rows"], json!([["3"]]));
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// When a test's backup was made (Unix seconds): long before the test runs.
const BACKUP_MADE: i64 = 1_700_000_000;

/// Issue 128: a store whose backup can't be brought up to date says so in the window, once.
#[test]
fn a_backup_that_falls_behind_is_said() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-behind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (_, credential) = pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        let made = mailcraft_agent_store::external::create_named(&db, "planner", "monday").await.unwrap();
        db.close().await.unwrap();
        made
    });
    let listed = json!({"credentials":[credential],"limit":5});
    // A folder where the backup goes: it can't be written.
    std::fs::create_dir_all(root.join(mailcraft_agent_store::backup::current::CURRENT)).unwrap();
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    let behind = |app: &MailApp| app.session.notices.iter().filter(|n| n.text.starts_with("Agent storage's backup")).count();
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while behind(&app) == 0 && std::time::Instant::now() < until {
        let (req, answer) = ControlRequest::new("agents.sessions", listed.clone());
        store.request(req);
        assert_eq!(answer.recv_timeout(Duration::from_secs(60)).unwrap()["ok"], true);
        store.follow(&mut app);
    }
    assert_eq!(behind(&app), 1, "said");
    let (req, answer) = ControlRequest::new("agents.sessions", listed);
    store.request(req);
    answer.recv_timeout(Duration::from_secs(60)).unwrap();
    store.follow(&mut app);
    assert_eq!(behind(&app), 1, "said once");
    drop(store);
    assert!(root.join(mailcraft_agent_store::backup::current::BEHIND).is_file(), "noted beside it");
    std::fs::remove_dir_all(root).unwrap();
}

/// How long the store may take to answer as it starts, or as it carries on from its backup:
/// twice what making the store and its backup took on this computer just now (`made`), and at
/// least a minute. Carrying on makes the database again from the backup, work of the kind making
/// it was, so it's as slow as that on a busy computer. Alone, it answered in about 5 s after 50 s
/// of making; with four test runs at once a fixed minute ran out.
fn as_long_as_making_it(made: Duration) -> Duration {
    made.saturating_mul(2).max(Duration::from_secs(60))
}

/// Issue 128: a data folder from a computer with another kind of processor. The store is refused
/// and the window offers its backup; carried on from it, the agents' sessions are there again,
/// their credentials still good, and the refused folder is kept beside it.
#[test]
fn a_refused_store_carries_on_from_its_backup_when_the_person_chooses_to() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-carry-on-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cluster = root.join("agent-store");
    let began = Instant::now();
    let (session, credential) = pollster::block_on(async {
        let db = mailcraft_agent_store::open(&cluster).await.unwrap();
        let made = mailcraft_agent_store::external::create_named(&db, "planner", "monday").await.unwrap();
        mailcraft_agent_store::backup::current::Keeper::new(&cluster).keep(&db).await.unwrap();
        db.exec("UPDATE agent_store_version SET architecture='fixture-other-cpu'").await.unwrap();
        db.close().await.unwrap();
        made
    });
    // The backup was made a while before the folder was copied.
    let backup = root.join(mailcraft_agent_store::backup::current::CURRENT);
    let mut said: serde_json::Value = serde_json::from_slice(&std::fs::read(&backup).unwrap()).unwrap();
    said["made"] = BACKUP_MADE.into();
    std::fs::write(&backup, serde_json::to_vec(&said).unwrap()).unwrap();
    let within = as_long_as_making_it(began.elapsed());
    let listed = json!({"credentials":[credential],"limit":5});
    let store = Events::start(&root, egui::Context::default()).unwrap();
    let (req, answer) = ControlRequest::new("agents.sessions", listed.clone());
    store.request(req);
    assert_eq!(answer.recv_timeout(within).unwrap(), json!({"ok":false,"error":STORE_UNAVAILABLE}));
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    store.follow(&mut app);
    let ctx = egui::Context::default();
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| app.ui(ui)).textures_delta.clear();
    }
    assert!(matches!(app.ui.dialog, Some(mailcraft_ui_egui::Dialog::AgentStoreBackup { .. })), "the backup is offered");
    // The person chose Restore from backup.
    app.ui.dialog = None;
    app.carry_on_agent_store();
    store.follow(&mut app);
    let (req, answer) = ControlRequest::new("agents.sessions", listed);
    store.request(req);
    let reply = answer.recv_timeout(within).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["sessions"][0]["session"], session);
    assert_eq!(reply["result"]["sessions"][0]["agent"], "planner");
    store.follow(&mut app);
    // When the backup it carried on from was made, not when it opened (the backup is kept again
    // as it opens).
    let when = mailcraft_engine::model::dates::when_text(BACKUP_MADE, &app.session.clock);
    let said = app.session.notices.iter().find(|n| n.text.starts_with("Agent storage carried on from its backup")).map(|n| n.text.clone());
    assert!(said.as_deref().is_some_and(|text| text.contains(&format!("of {when}."))), "{said:?} doesn't say {when}");
    drop(store);
    assert!(root.join("agent-store-set-aside-1").join("PG_VERSION").is_file(), "the refused folder is kept");
    std::fs::remove_dir_all(root).unwrap();
}

mod meanings;

/// Work in the background stops the agents' store within the window's wait: a worker slow to
/// end (its helper's PostgreSQL shutting down) is waited for only so long, and goes on by itself;
/// one that ends is waited for, and the store's own stop says it ended.
#[test]
fn a_store_slow_to_stop_is_waited_for_only_so_long() {
    let (go, slow) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let _ = slow.recv_timeout(Duration::from_secs(30));
    });
    let began = Instant::now();
    assert!(!join_within(worker, Duration::from_millis(200)), "not ended");
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    drop(go);
    assert!(join_within(std::thread::spawn(|| {}), Duration::from_secs(10)), "ended");

    let root = std::env::temp_dir().join(format!("mailcraft-agent-stop-within-{}", std::process::id()));
    let data = root.join("agent-store");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("PG_VERSION"), "unsupported").unwrap();
    let store = Events::start(&root, egui::Context::default()).unwrap();
    assert!(store.stop_within(Duration::from_secs(30)), "a store that couldn't open stops at once");
    std::fs::remove_dir_all(root).unwrap();
}
