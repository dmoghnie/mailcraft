//! A kept script against the real agents' store, through the window (fork issue 136): it publishes
//! on a channel and offers, claims and finishes a task, each change (its session's making too)
//! asked about and allowed in the window; what it read comes back to the model. While agents may
//! not run commands, a script that only reads makes no session. With an independently authenticated MCP client,
//! that client receives what the script published and reads the task it finished.
// The test driver's helpers treat a failed step or a malformed answer as a failed assertion.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::mailbox_clients::Client;
use super::*;
use mailcraft_engine::model::{AiAnswer, AiDone, AiToolCall, AiWork, Event, Job};
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};

/// The kept script: it makes a channel the given readers may subscribe to (its maker is
/// subscribed), publishes on it, reads it back, and offers, claims and finishes a task, then reads the task.
const BOARD: &str = r#"agents("channelCreate", #{channel: "news", subscribers: params.readers});
let sent = agents("channelPublish", #{channel: "news", requestId: "tidied-1", body: "Inbox tidied"});
let page = agents("channelRead", #{channel: "news", limit: 8});
let offered = agents("taskOffer", #{title: "Tidy the inbox", body: "Archive what was answered"});
let claim = agents("taskClaim", #{task: offered.task});
let finished = agents("taskFinish", #{task: offered.task, outcome: "done", result: "Tidied"});
let task = agents("task", #{task: offered.task});
#{message: sent.message, read: page.messages.len(), task: offered.task, claimed: claim.claimed, state: finished.state, history: task.history.map(|h| h.kind)}"#;

/// The changes the script asks for, in order, once its session is made.
const ASKED: [&str; 5] = ["agents.channelCreate", "agents.channelPublish", "agents.taskOffer", "agents.taskClaim", "agents.taskFinish"];
/// What its first run asks for: its session made, then its changes.
const ASKED_FIRST: [&str; 6] =
    ["agents.sessionCreate", "agents.channelCreate", "agents.channelPublish", "agents.taskOffer", "agents.taskClaim", "agents.taskFinish"];

/// A window on the sample mailbox under `root` whose model may run scripts, with `board` kept,
/// letting agents ask to run commands.
fn window(root: &Path) -> MailApp {
    let store = mailcraft_engine::store::Store::open(root.join("mail")).unwrap();
    mailcraft_engine::sample::seed_if_empty(&store, 1_700_000_000).unwrap();
    let mut session = Session::open(Some(store), Clock::new(1_700_000_000, 0));
    session.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let profile = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2", "scripts": true});
    session.run("ai.saveProfile", &profile).unwrap();
    let about = "Tells the team the inbox is tidied and tidies it";
    let saved = json!({"name": "board", "about": about, "params": [{"name": "readers", "about": "sessions"}], "code": BOARD});
    session.run("script.save", &saved).unwrap();
    session.take_jobs();
    let mut app = MailApp::new(session, Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    app
}

/// The question the model is asked next, if one is queued: its id, and what the last tool gave.
fn asked(app: &mut MailApp) -> Option<(u64, String)> {
    app.session.take_jobs().into_iter().find_map(|j| match j {
        Job::Ai { work: AiWork::Ask { id, chat, .. } } => {
            let said = chat.turns.last().and_then(|t| t.results.first()).map(|r| r.content.clone()).unwrap_or_default();
            Some((id, said))
        }
        _ => None,
    })
}

/// The model calls the kept script `name` with `input`; each change it asks for is answered in
/// the window as it comes, allowed when `allow` says so. The methods asked about, and what the
/// model is told the script came to.
fn run_kept(
    app: &mut MailApp,
    channel: &mut Channel,
    (store, ctx): (&store::Events, &egui::Context),
    (name, input): (&str, Value),
    allow: impl Fn(&str) -> bool,
) -> (Vec<String>, String) {
    // The window says, each frame, that it answers the scripts' calls to the store.
    channel.follow(app, ctx, Some(store));
    app.session.run("assistant.send", &json!({"text": "Tell the team and tidy up"})).unwrap();
    let (q, _) = asked(app).expect("the model is asked");
    let call = AiToolCall { id: "call_0".into(), name: name.into(), input };
    let answer = AiAnswer { calls: vec![call], ..AiAnswer::default() };
    app.session.apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(answer), error: None } });
    let (mut decided, start) = (Vec::new(), Instant::now());
    loop {
        assert!(start.elapsed() < Duration::from_secs(60), "the script timed out after {decided:?}");
        channel.follow(app, ctx, Some(store));
        for (ticket, req, _) in &channel.asking {
            if !decided.iter().any(|(t, _)| t == ticket) {
                app.agent_decide(*ticket, allow(&req.method), false);
                decided.push((*ticket, req.method.clone()));
            }
        }
        store.follow(app);
        if let Some((_, said)) = asked(app) {
            return (decided.into_iter().map(|(_, m)| m).collect(), said);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The model calls `board` with `readers`; each change it asks for is allowed in the window as
/// it comes. The methods allowed, and what the model is told the script came to.
fn run_board(app: &mut MailApp, channel: &mut Channel, store: &store::Events, ctx: &egui::Context, readers: Value) -> (Vec<String>, String) {
    run_kept(app, channel, (store, ctx), ("board", json!({"readers": readers})), |_| true)
}

/// How many agent sessions the store under `root` holds, read once its helper has stopped.
fn sessions_in(root: &Path) -> i64 {
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        let rows = db.query("SELECT count(*) FROM agent_sessions", &[]).await.unwrap();
        let count = rows.first().unwrap().get::<i64>(0).unwrap();
        db.close().await.unwrap();
        count
    })
}

/// The store under `root`, made before the window's helper opens it.
fn store_at(root: &Path) -> store::Events {
    let _ = std::fs::remove_dir_all(root);
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    store::Events::start(root, egui::Context::default()).unwrap()
}

/// The script's whole story against the real store: its session's making and each of its five
/// changes asked about and allowed, its reads not, and what it found given back to the model.
#[test]
fn a_kept_script_publishes_and_finishes_a_task_each_change_allowed() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-{}", std::process::id()));
    let store = store_at(&root);
    let mut app = window(&root);
    let mut channel = Channel::new(None);
    let ctx = egui::Context::default();
    let (allowed, said) = run_board(&mut app, &mut channel, &store, &ctx, json!([]));
    assert_eq!(allowed, ASKED_FIRST, "its session and each change asked about once, no read");
    assert!(said.contains(r#""claimed":true"#) && said.contains(r#""state":"done""#) && said.contains(r#""read":1"#), "{said}");
    assert!(said.contains(r#""history":["offered","claimed","done"]"#), "{said}");
    assert!(!said.contains("credential"), "{said}");
    // Run again, the script is the same session, not asked for again: its channel is its own,
    // so making it changes nothing.
    let (again, said) = run_board(&mut app, &mut channel, &store, &ctx, json!([]));
    assert_eq!(again, ASKED);
    assert!(said.contains(r#""read":1"#), "the publish's request ID was the same: {said}");
    drop(store);
    assert_eq!(sessions_in(&root), 1, "one session for the script");
    let _ = std::fs::remove_dir_all(root);
}

/// While agents may not ask to run commands, a kept script that only reads isn't given a session
/// unasked: its call fails plainly, nothing is asked, and the store holds no new session.
#[test]
fn a_reading_script_makes_no_session_while_agents_may_not_run_commands() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-reads-{}", std::process::id()));
    let store = store_at(&root);
    let mut app = window(&root);
    let saved = json!({"name": "look", "about": "Reads the task board", "params": [], "code": r#"agents("tasks", #{limit: 5})"#});
    app.session.run("script.save", &saved).unwrap();
    app.session.take_jobs();
    app.session.prefs.agents_run = false;
    let mut channel = Channel::new(None);
    let ctx = egui::Context::default();
    let (asked, said) = run_kept(&mut app, &mut channel, (&store, &ctx), ("look", json!({})), |_| true);
    assert!(asked.is_empty(), "{asked:?}");
    assert!(said.contains("need permission to ask to run commands"), "{said}");
    drop(store);
    assert_eq!(sessions_in(&root), 0, "no session made");
    let _ = std::fs::remove_dir_all(root);
}

/// A change the person denies fails the script's call, and nothing is stored (its session, allowed,
/// is made).
#[test]
fn a_denied_change_fails_the_scripts_call() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-denied-{}", std::process::id()));
    let store = store_at(&root);
    let mut app = window(&root);
    let mut channel = Channel::new(None);
    let ctx = egui::Context::default();
    channel.follow(&mut app, &ctx, Some(&store));
    app.session.run("assistant.send", &json!({"text": "Tell the team"})).unwrap();
    let (q, _) = asked(&mut app).expect("the model is asked");
    let call = AiToolCall { id: "call_0".into(), name: "board".into(), input: json!({"readers": []}) };
    app.session
        .apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(AiAnswer { calls: vec![call], ..AiAnswer::default() }), error: None } });
    let start = Instant::now();
    let said = loop {
        assert!(start.elapsed() < Duration::from_secs(60), "the script timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        let asks: Vec<(u64, bool)> = channel.asking.iter().map(|(t, req, _)| (*t, req.method == "agents.sessionCreate")).collect();
        for (ticket, session) in asks {
            app.agent_decide(ticket, session, false);
        }
        store.follow(&mut app);
        if let Some((_, said)) = asked(&mut app) {
            break said;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(said.contains("the user didn't allow `agents.channelCreate`"), "{said}");
    drop(store);
    let _ = std::fs::remove_dir_all(root);
}

/// With an independently authenticated MCP client: the script makes the channel for it, and the
/// client receives what the script published, from the script's session, and reads the task the
/// script finished.
#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn an_mcp_client_receives_what_a_kept_script_published() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap_or_default());
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-client-{}", std::process::id()));
    let store = store_at(&root);
    let mut app = window(&root);
    let ctx = egui::Context::default();
    let mut channel = Channel::new(Some(root.clone()));
    channel.follow(&mut app, &ctx, Some(&store));
    // The client makes its own session, allowed in the window.
    let path = root.clone();
    let opened = std::thread::spawn(move || {
        let mut reader = Client::open(&cli, &path, "reader");
        let session = reader.call("create_agent_session", json!({"agent":"Reader","run":"News"}));
        (reader, session)
    });
    let start = Instant::now();
    while !opened.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(60), "the client timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, ..) in &channel.asking {
            app.agent_decide(*ticket, true, false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (mut reader, session) = opened.join().unwrap_or_else(|_| panic!("the client failed"));
    let (allowed, said) = run_board(&mut app, &mut channel, &store, &ctx, json!([session["session"]]));
    assert_eq!(allowed, ASKED_FIRST);
    let found =
        |key: &str| said.split(&format!("\"{key}\":")).nth(1).and_then(|rest| rest.split([',', '}']).next()).and_then(|n| n.parse::<i64>().ok());
    let (message, task) = (found("message"), found("task"));
    assert!(message.is_some() && task.is_some(), "{said}");
    let own = session.clone();
    let with = move |mut fields: Value| {
        fields["session"] = own["session"].clone();
        fields["credential"] = own["credential"].clone();
        fields
    };
    let read = std::thread::spawn(move || {
        let subscribed = reader.call("subscribe_agent_channel", with(json!({"channel":"news"})));
        let page = reader.call("read_agent_channel", with(json!({"channel":"news","after":0,"limit":8})));
        let task = reader.call("read_agent_task", with(json!({"task":task})));
        (subscribed, page, task)
    });
    let start = Instant::now();
    while !read.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(60), "the client timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, ..) in &channel.asking {
            app.agent_decide(*ticket, true, false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (subscribed, page, task) = read.join().unwrap_or_else(|_| panic!("the client failed"));
    assert_eq!(subscribed["subscribed"], true);
    let messages = page["messages"].as_array().cloned().unwrap_or_default();
    assert_eq!(messages.len(), 1, "{page}");
    assert_eq!((messages[0]["id"].as_i64(), &messages[0]["body"]), (message, &json!("Inbox tidied")));
    let script_session = messages[0]["sender"].as_i64();
    assert!(script_session.is_some() && script_session != session["session"].as_i64(), "from the script's own session");
    // Done; its result is the offerer's and the claimer's alone, as for any session's task.
    assert_eq!((&task["task"]["state"], &task["task"]["result"]), (&json!("done"), &Value::Null));
    assert_eq!((task["task"]["offerer"].as_i64(), task["task"]["claimer"].as_i64()), (script_session, script_session));
    channel.stop();
    drop(store);
    let _ = std::fs::remove_dir_all(root);
}
