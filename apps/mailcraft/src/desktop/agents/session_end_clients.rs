//! Ending a session with real, independently authenticated MCP clients through the desktop control
//! listener: a worker holding a task under an hour's lease ends its session mid-task, once the
//! person allowed it, and another worker claims the task at once, with no lease to wait out. The
//! ended session's credential works no more, the task's history says its claimer's session ended,
//! and the offerer is told.
use super::mailbox_clients::Client;
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};

fn with(session: &Value, mut fields: Value) -> Value {
    fields["session"] = session["session"].clone();
    fields["credential"] = session["credential"].clone();
    fields
}

/// Whether calling `tool` was refused.
fn refused(client: &mut Client, tool: &str, args: Value) -> bool {
    client.request("tools/call", json!({"name":tool,"arguments":args}))["isError"] == true
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn a_worker_whose_session_ends_mid_task_frees_it_for_another_at_once() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap_or_default());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-session-end-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap_or_default();
    let ctx = egui::Context::default();
    let store = store::Events::start(&root, ctx.clone()).unwrap();
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    let mut channel = Channel::new(Some(root.clone()));
    channel.follow(&mut app, &ctx, Some(&store));
    let path = root.clone();
    let clients = std::thread::spawn(move || {
        let mut offerer = Client::open(&cli, &path, "offerer");
        let mut leaving = Client::open(&cli, &path, "worker-leaving");
        let mut staying = Client::open(&cli, &path, "worker-staying");
        let offerer_session = offerer.call("create_agent_session", json!({"agent":"Planner","run":"Week"}));
        let leaving_session = leaving.call("create_agent_session", json!({"agent":"Worker","run":"Leaving"}));
        let staying_session = staying.call("create_agent_session", json!({"agent":"Worker","run":"Staying"}));
        let task = offerer.call("offer_agent_task", with(&offerer_session, json!({"title":"Draft the agenda"})))["task"].clone();

        // The leaving worker holds the task for an hour; the other is told who has it.
        let claim = leaving.call("claim_agent_task", with(&leaving_session, json!({"task":task,"leaseSeconds":3600})));
        assert_eq!(claim["claimed"], true, "{claim}");
        let taken = staying.call("claim_agent_task", with(&staying_session, json!({"task":task,"leaseSeconds":60})));
        assert_eq!((taken["claimed"].as_bool(), taken["claimer"].as_i64()), (Some(false), leaving_session["session"].as_i64()));

        // It ends its session mid-task: the task is given back with it.
        let ended = leaving.call("end_agent_session", with(&leaving_session, json!({})));
        assert_eq!((ended["ended"].as_bool(), ended["freed"].clone()), (Some(true), json!([task])));

        // The other worker takes it over at once: one claim, well inside the hour's lease.
        let started = Instant::now();
        let claim = staying.call("claim_agent_task", with(&staying_session, json!({"task":task,"leaseSeconds":60})));
        assert_eq!(claim["claimed"], true, "{claim}");
        assert!(started.elapsed() < Duration::from_secs(60));
        staying.call("finish_agent_task", with(&staying_session, json!({"task":task,"outcome":"done","result":"Drafted"})));

        // The ended session's credential works no more, for reading or changing.
        assert!(refused(&mut leaving, "list_agent_tasks", with(&leaving_session, json!({"limit":10}))));
        assert!(refused(&mut leaving, "list_session_events", with(&leaving_session, json!({"after":0,"limit":10}))));
        assert!(refused(&mut leaving, "offer_agent_task", with(&leaving_session, json!({"title":"After the end"}))));
        assert!(refused(&mut leaving, "end_agent_session", with(&leaving_session, json!({}))));
        let found = leaving.call("list_agent_sessions", json!({"credentials":[leaving_session["credential"]],"limit":10}));
        assert_eq!(found["sessions"], json!([]));
        // Another client can't end a session with a credential it wasn't given.
        let mut wrong = with(&offerer_session, json!({}));
        wrong["credential"] = staying_session["credential"].clone();
        assert!(refused(&mut staying, "end_agent_session", wrong));

        // The history says its claimer's session ended, and the offerer was told.
        let read = offerer.call("read_agent_task", with(&offerer_session, json!({"task":task})));
        let history: Vec<(&str, Option<i64>)> =
            read["history"].as_array().into_iter().flatten().map(|h| (h["kind"].as_str().unwrap_or_default(), h["session"].as_i64())).collect();
        let (leaving_id, staying_id) = (leaving_session["session"].as_i64(), staying_session["session"].as_i64());
        assert_eq!(
            history,
            [
                ("offered", offerer_session["session"].as_i64()),
                ("claimed", leaving_id),
                ("ended", leaving_id),
                ("claimed", staying_id),
                ("done", staying_id)
            ]
        );
        let events = offerer.call("list_session_events", with(&offerer_session, json!({"after":0,"limit":255})));
        let kinds: Vec<&str> = events["events"].as_array().into_iter().flatten().filter_map(|e| e["kind"].as_str()).collect();
        let id = task.as_i64().unwrap_or_default();
        assert!(kinds.contains(&format!("task.ended.{id}").as_str()) && kinds.contains(&format!("task.done.{id}").as_str()), "{kinds:?}");
    });
    let start = Instant::now();
    // Ending a session is asked about in the window, as every change an agent makes is.
    let mut end_asked = false;
    while !clients.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(120), "clients timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, req, _) in &channel.asking {
            end_asked |= req.method == "agents.sessionEnd";
            app.agent_decide(*ticket, true, false);
        }
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    let outcome = clients.join();
    channel.stop();
    drop(store);
    let _ = std::fs::remove_dir_all(root);
    assert!(outcome.is_ok(), "the clients failed");
    assert!(end_asked, "ending a session wasn't asked about");
}
