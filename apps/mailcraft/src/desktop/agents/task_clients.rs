//! The task board with real, independently authenticated MCP clients through the desktop control
//! listener: one session offers three tasks, two workers claim them at once and none is claimed
//! twice, a worker killed mid-task has its task taken over once its lease ends, and the offerer
//! is told each result.
use super::mailbox_clients::Client;
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};

/// The lease the workers claim with: short, so the killed worker's runs out within the test.
const LEASE: u64 = 10;

fn with(session: &Value, mut fields: Value) -> Value {
    fields["session"] = session["session"].clone();
    fields["credential"] = session["credential"].clone();
    fields
}

/// Each worker claims every task, the two at once; who got each, by task.
fn claim_all(workers: [(&mut Client, &Value); 2], tasks: &[Value]) -> Vec<(i64, Value)> {
    let [(one, one_session), (two, two_session)] = workers;
    let claim = |client: &mut Client, session: &Value, order: Vec<&Value>| {
        order.into_iter().map(|task| client.call("claim_agent_task", with(session, json!({"task":task,"leaseSeconds":LEASE})))).collect::<Vec<_>>()
    };
    let (first, second) = std::thread::scope(|threads| {
        let a = threads.spawn(|| claim(one, one_session, tasks.iter().collect()));
        let b = threads.spawn(|| claim(two, two_session, tasks.iter().rev().collect()));
        (a.join(), b.join())
    });
    let (first, mut second) = (first.unwrap_or_default(), second.unwrap_or_default());
    second.reverse();
    assert_eq!((first.len(), second.len()), (tasks.len(), tasks.len()), "a worker's claims failed");
    let ids = [one_session["session"].as_i64(), two_session["session"].as_i64()];
    tasks
        .iter()
        .zip(first.iter().zip(&second))
        .map(|(task, (a, b))| {
            // Exactly one claim wins; the other is told who has it.
            let won = (a["claimed"].as_bool(), b["claimed"].as_bool());
            assert!(matches!(won, (Some(true), Some(false)) | (Some(false), Some(true))), "task {task} claimed as {a} and {b}");
            let holder = if won.0 == Some(true) { ids[0] } else { ids[1] };
            let loser = if a["claimed"] == true { b } else { a };
            assert_eq!(loser["claimer"].as_i64(), holder, "the losing claim names the holder");
            (holder.unwrap_or_default(), task.clone())
        })
        .collect()
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn workers_share_offered_tasks_and_a_killed_workers_task_is_taken_over() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap_or_default());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-tasks-{}", std::process::id()));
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
        let mut one = Client::open(&cli, &path, "worker-one");
        let mut two = Client::open(&cli, &path, "worker-two");
        let offerer_session = offerer.call("create_agent_session", json!({"agent":"Planner","run":"Week"}));
        let one_session = one.call("create_agent_session", json!({"agent":"Worker","run":"One"}));
        let two_session = two.call("create_agent_session", json!({"agent":"Worker","run":"Two"}));
        let tasks: Vec<Value> = ["Draft the agenda", "Book the room", "Send the invites"]
            .into_iter()
            .map(|title| offerer.call("offer_agent_task", with(&offerer_session, json!({"title":title,"body":"For Monday"})))["task"].clone())
            .collect();
        let offered = offerer.call("list_agent_tasks", with(&offerer_session, json!({"state":"offered","limit":10})));
        assert_eq!(offered["tasks"].as_array().map(Vec::len), Some(3));

        let held = claim_all([(&mut one, &one_session), (&mut two, &two_session)], &tasks);
        // The holder of the first task is killed mid-task; the other worker finishes its own.
        let victim = held[0].0;
        let (mut survivor, survivor_session, killed) =
            if one_session["session"].as_i64() == Some(victim) { (two, two_session, one) } else { (one, one_session, two) };
        drop(killed);
        let survivor_id = survivor_session["session"].as_i64().unwrap_or_default();
        let mut finished = Vec::new();
        for (holder, task) in &held {
            if *holder == survivor_id {
                let renewed = survivor.call("renew_agent_task", with(&survivor_session, json!({"task":task,"leaseSeconds":60})));
                assert!(renewed["leaseUntil"].as_i64().is_some_and(|until| until > 0));
                survivor.call("finish_agent_task", with(&survivor_session, json!({"task":task,"outcome":"done","result":"Done in time"})));
                finished.push(task.clone());
            }
        }
        // The killed worker's tasks are refused while its lease holds, then taken over.
        let orphaned: Vec<&Value> = held.iter().filter(|(holder, _)| *holder == victim).map(|(_, task)| task).collect();
        let refused = survivor.call("claim_agent_task", with(&survivor_session, json!({"task":orphaned[0]})));
        assert_eq!((refused["claimed"].as_bool(), refused["claimer"].as_i64()), (Some(false), Some(victim)));
        let started = Instant::now();
        for (n, task) in orphaned.iter().enumerate() {
            loop {
                let claim = survivor.call("claim_agent_task", with(&survivor_session, json!({"task":task,"leaseSeconds":60})));
                if claim["claimed"] == true {
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(LEASE * 6), "the killed worker's lease never ended");
                std::thread::sleep(Duration::from_millis(500));
            }
            let outcome = if n == 0 { "failed" } else { "done" };
            survivor.call("finish_agent_task", with(&survivor_session, json!({"task":task,"outcome":outcome,"result":"Picked up after the lease"})));
            finished.push((*task).clone());
        }
        assert_eq!(finished.len(), 3);

        // The offerer is told each result, and the first task's history says its claim lapsed.
        let events = offerer.call("list_session_events", with(&offerer_session, json!({"after":0,"limit":255})));
        let kinds: Vec<&str> = events["events"].as_array().into_iter().flatten().filter_map(|e| e["kind"].as_str()).collect();
        for task in &tasks {
            let id = task.as_i64().unwrap_or_default();
            let failed = id == orphaned[0].as_i64().unwrap_or_default();
            let told = if failed { format!("task.failed.{id}") } else { format!("task.done.{id}") };
            assert!(kinds.contains(&told.as_str()), "{told} not in {kinds:?}");
        }
        let first = offerer.call("read_agent_task", with(&offerer_session, json!({"task":orphaned[0]})));
        let history: Vec<(&str, Option<i64>)> =
            first["history"].as_array().into_iter().flatten().map(|h| (h["kind"].as_str().unwrap_or_default(), h["session"].as_i64())).collect();
        assert_eq!(
            history,
            [
                ("offered", offerer_session["session"].as_i64()),
                ("claimed", Some(victim)),
                ("lapsed", Some(victim)),
                ("claimed", Some(survivor_id)),
                ("failed", Some(survivor_id)),
            ]
        );
        assert_eq!(first["task"]["result"], "Picked up after the lease");
        // Claiming gave the survivor nothing of the offerer's: its events stay the offerer's.
        let theirs = survivor.call("list_session_events", with(&survivor_session, json!({"after":0,"limit":255})));
        assert!(!theirs["events"].as_array().into_iter().flatten().any(|e| e["kind"].as_str().is_some_and(|k| k.starts_with("task.done"))));
    });
    let start = Instant::now();
    while !clients.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(120), "clients timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, _, _) in &channel.asking {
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
}
