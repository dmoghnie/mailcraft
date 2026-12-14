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
use mailcraft_net::worker::{Credentials, MemoryCredentials};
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

/// A kept script that makes its channel and offers a task (no `task` given), or, given the task,
/// publishes on that channel and withdraws that task: what only the session that made them may.
const KEEPER: &str = r#"if !("task" in params) {
    agents("channelCreate", #{channel: "news", subscribers: []});
    let offered = agents("taskOffer", #{title: "Tidy the inbox"});
    return #{task: offered.task};
}
let sent = agents("channelPublish", #{channel: "news", requestId: "back-1", body: "Back after a restart"});
let withdrawn = agents("taskWithdraw", #{task: params.task});
#{message: sent.message, state: withdrawn.state}"#;

/// What the first run of `keeper` asks for: its session made, its channel and its task.
const KEEPER_FIRST: [&str; 3] = ["agents.sessionCreate", "agents.channelCreate", "agents.taskOffer"];

/// The window on `root`, `keeper` kept, and its channel keeping scripts' sessions in `keys`.
fn keeper_window(root: &Path, keys: &Arc<MemoryCredentials>) -> (MailApp, Channel) {
    let mut app = window(root);
    let saved =
        json!({"name": "keeper", "about": "Keeps the team's news and a task", "params": [{"name": "task", "about": "its task"}], "code": KEEPER});
    app.session.run("script.save", &saved).unwrap();
    app.session.take_jobs();
    let keys: Arc<dyn mailcraft_net::worker::Credentials> = keys.clone();
    (app, Channel::new(None).with_script_keys(Some(keys)))
}

/// The keychain entry `keeper`'s session is kept under.
fn keeper_entry(app: &mut MailApp) -> String {
    let keys = app.session.kept_script_keys();
    let key = keys.iter().find(|(name, _)| name == "keeper").map(|(_, key)| key.clone()).expect("keeper is kept");
    super::script_calls::keychain::entry(&key)
}

/// What the keychain holds under `entry` once `done` says so, its thread given its time.
fn kept_when(keys: &MemoryCredentials, entry: &str, done: impl Fn(Option<&str>) -> bool) -> Option<String> {
    let start = Instant::now();
    loop {
        let kept = keys.get_key(entry);
        if done(kept.as_deref()) {
            return kept;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "the keychain still holds {:?}", kept.is_some());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How many times the window said a kept script's session no longer works.
fn renewals(app: &MailApp) -> usize {
    app.session.notices.iter().filter(|n| n.text.contains("no longer works")).count()
}

/// The number a script's answer gives under `key`.
fn number(said: &str, key: &str) -> Option<i64> {
    said.split(&format!("\"{key}\":")).nth(1).and_then(|rest| rest.split([',', '}']).next()).and_then(|n| n.trim().parse().ok())
}

/// Across a restart, the script is the same session: kept in the keychain, never in a file, it
/// is given back, so the channel it made and the task it offered are still its own, and nothing
/// is asked for its session again.
#[test]
fn a_kept_scripts_session_outlasts_a_restart() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-restart-{}", std::process::id()));
    let store = store_at(&root);
    let keys = Arc::new(MemoryCredentials::default());
    let ctx = egui::Context::default();
    let (mut app, mut channel) = keeper_window(&root, &keys);
    let (asked, said) = run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({})), |_| true);
    assert_eq!(asked, KEEPER_FIRST, "{said}");
    let task = number(&said, "task").expect(&said);
    let entry = keeper_entry(&mut app);
    let kept = kept_when(&keys, &entry, |k| k.is_some()).unwrap_or_default();
    // Nothing of it in the data folder.
    let credential = serde_json::from_str::<Value>(&kept).unwrap()["credential"].as_str().unwrap().to_string();
    for file in walk(&root.join("mail")) {
        let bytes = std::fs::read(&file).unwrap_or_default();
        assert!(!bytes.windows(credential.len()).any(|w| w == credential.as_bytes()), "{}", file.display());
    }
    // MailCraft quits and starts again.
    drop((channel, app, store));
    let store = store::Events::start(&root, ctx.clone()).unwrap();
    let (mut app, mut channel) = keeper_window(&root, &keys);
    let (asked, said) = run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({"task": task})), |_| true);
    assert_eq!(asked, ["agents.channelPublish", "agents.taskWithdraw"], "its own channel and task: {said}");
    assert!(number(&said, "message").is_some() && said.contains(r#""state":"withdrawn""#), "{said}");
    assert_eq!(renewals(&app), 0);
    drop((channel, store));
    assert_eq!(sessions_in(&root), 1, "one session for the script, across the restart");
    let _ = std::fs::remove_dir_all(root);
}

/// Every file under `dir`.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() { files.extend(walk(&path)) } else { files.push(path) }
    }
    files
}

/// The session kept under `entry` once the person ends `session` in File › Info, the window
/// going on frame by frame: taken out of the keychain.
fn ended_in_info(
    app: &mut MailApp,
    channel: &mut Channel,
    (store, ctx): (&store::Events, &egui::Context),
    keys: &MemoryCredentials,
    entry: &str,
    session: i64,
) {
    app.end_agent_session(session);
    let start = Instant::now();
    while keys.get_key(entry).is_some() {
        assert!(start.elapsed() < Duration::from_secs(30), "the ended session is still kept");
        channel.follow(app, ctx, Some(store));
        store.follow(app);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The session `entry` keeps.
fn kept_session(keys: &MemoryCredentials, entry: &str) -> i64 {
    let kept = kept_when(keys, entry, |k| k.is_some()).unwrap_or_default();
    serde_json::from_str::<Value>(&kept).unwrap()["session"].as_i64().unwrap()
}

/// Ending the script's session in File › Info takes it out of the keychain, before the keychain
/// was read since a start too; so does deleting the script.
#[test]
fn deleting_the_script_or_ending_its_session_forgets_it() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-forget-{}", std::process::id()));
    let store = store_at(&root);
    let keys = Arc::new(MemoryCredentials::default());
    let ctx = egui::Context::default();
    let (mut app, mut channel) = keeper_window(&root, &keys);
    run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({})), |_| true);
    let entry = keeper_entry(&mut app);
    // Ended in File › Info: forgotten.
    let session = kept_session(&keys, &entry);
    ended_in_info(&mut app, &mut channel, (&store, &ctx), &keys, &entry, session);
    // Made again; after a restart, ended before any script called: forgotten once it's read.
    let (asked, _) = run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({})), |_| true);
    assert_eq!(asked.first().map(String::as_str), Some("agents.sessionCreate"), "a new session once its own was forgotten");
    let session = kept_session(&keys, &entry);
    drop((channel, app));
    let (mut app, mut channel) = keeper_window(&root, &keys);
    ended_in_info(&mut app, &mut channel, (&store, &ctx), &keys, &entry, session);
    // Made again, then the script deleted: forgotten.
    let (asked, _) = run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({})), |_| true);
    assert_eq!(asked.first().map(String::as_str), Some("agents.sessionCreate"));
    kept_when(&keys, &entry, |k| k.is_some());
    app.session.run("script.delete", &json!({"name": "keeper"})).unwrap();
    channel.follow(&mut app, &ctx, Some(&store));
    kept_when(&keys, &entry, |k| k.is_none());
    drop(store);
    let _ = std::fs::remove_dir_all(root);
}

/// A session kept that the store doesn't take (it ended, or the store started again) is dropped
/// and a new one made, asked about as a first one is, and said once.
#[test]
fn a_kept_session_the_store_no_longer_takes_is_made_again() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-rejected-{}", std::process::id()));
    let store = store_at(&root);
    let keys = Arc::new(MemoryCredentials::default());
    let ctx = egui::Context::default();
    let (mut app, mut channel) = keeper_window(&root, &keys);
    let entry = keeper_entry(&mut app);
    let stale = r#"{"session":41,"credential":"00000000-0000-4000-8000-000000000000"}"#;
    keys.set_key(&entry, stale).unwrap();
    let (asked, said) = run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({})), |_| true);
    assert_eq!(asked, KEEPER_FIRST, "{said}");
    assert_eq!(renewals(&app), 1);
    let kept = kept_when(&keys, &entry, |k| k.is_some_and(|k| k != stale)).unwrap_or_default();
    assert!(!kept.contains("00000000-0000-4000"), "the new session kept in its place");
    // The new one is used from then on, nothing said again.
    let task = number(&said, "task").expect(&said);
    let (asked, _) = run_kept(&mut app, &mut channel, (&store, &ctx), ("keeper", json!({"task": task})), |_| true);
    assert_eq!(asked, ["agents.channelPublish", "agents.taskWithdraw"]);
    assert_eq!(renewals(&app), 1);
    drop(store);
    let _ = std::fs::remove_dir_all(root);
}

/// The script deleted while the person is asked about its session: no other ask comes for it,
/// its call fails, and no session is made or kept in the keychain for a script that no longer is.
#[test]
fn deleting_a_script_as_its_session_is_asked_about_makes_none() {
    let root = std::env::temp_dir().join(format!("mailcraft-script-store-deleted-{}", std::process::id()));
    let store = store_at(&root);
    let keys = Arc::new(MemoryCredentials::default());
    let ctx = egui::Context::default();
    let (mut app, mut channel) = keeper_window(&root, &keys);
    let entry = keeper_entry(&mut app);
    channel.follow(&mut app, &ctx, Some(&store));
    app.session.run("assistant.send", &json!({"text": "Keep the team's news"})).unwrap();
    let (q, _) = asked(&mut app).expect("the model is asked");
    let call = AiToolCall { id: "call_0".into(), name: "keeper".into(), input: json!({}) };
    app.session
        .apply(Event::Ai { done: AiDone::Answered { id: q, answer: Some(AiAnswer { calls: vec![call], ..AiAnswer::default() }), error: None } });
    let start = Instant::now();
    while !channel.asking.iter().any(|(_, req, _)| req.method == "agents.sessionCreate") {
        assert!(start.elapsed() < Duration::from_secs(60), "its session wasn't asked about");
        channel.follow(&mut app, &ctx, Some(&store));
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    let first: Vec<u64> = channel.asking.iter().map(|(ticket, ..)| *ticket).collect();
    app.session.run("script.delete", &json!({"name": "keeper"})).unwrap();
    // Whatever is asked from now on is allowed: nothing should be.
    let (mut later, start) = (Vec::new(), Instant::now());
    let said = loop {
        assert!(start.elapsed() < Duration::from_secs(60), "the script timed out after {later:?}");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, req, _) in &channel.asking {
            if !first.contains(ticket) && !later.iter().any(|(t, _)| t == ticket) {
                app.agent_decide(*ticket, true, false);
                later.push((*ticket, req.method.clone()));
            }
        }
        store.follow(&mut app);
        if let Some((_, said)) = asked(&mut app) {
            break said;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(later.is_empty(), "{later:?}");
    assert!(said.contains("deleted") || said.contains("disabled"), "{said}");
    drop(store);
    assert_eq!(keys.get_key(&entry), None);
    assert_eq!(sessions_in(&root), 0, "no session made");
    let _ = std::fs::remove_dir_all(root);
}
