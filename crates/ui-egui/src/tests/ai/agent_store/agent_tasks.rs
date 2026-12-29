//! UI tests: the agents' task board. An agent's change to it waits for the person, as every
//! change to the agents' store does, with its credential kept out of what's shown; the person's
//! own withdraw and reassign in File › Info go to the store with the board's next page.

use super::*;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::AgentAnswer;
use crate::{DirectoryRow, DirectoryView, TaskAction, TaskState};

/// The credential the agents' requests carry (their store runs on Linux and macOS alone).
#[cfg(any(target_os = "linux", target_os = "macos"))]
const TOKEN: &str = "00000000-0000-0000-0000-000000000001";

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn every_change_an_agent_asks_of_the_board_waits_for_the_person() {
    let (mut app, _) = app("agent-task-asks");
    let offer = json!({"session":1,"credential":TOKEN,"title":"Summarise the thread","body":"The long one","forSession":2});
    assert!(matches!(app.agent_request("agents.taskOffer", &offer), AgentAnswer::Now(Err(_))), "agents off");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let asks = [
        ("agents.taskOffer", offer.clone()),
        ("agents.taskClaim", json!({"session":2,"credential":TOKEN,"task":7,"leaseSeconds":60})),
        ("agents.taskFinish", json!({"session":2,"credential":TOKEN,"task":7,"outcome":"done","result":"Summarised"})),
        ("agents.taskReply", json!({"session":3,"credential":TOKEN,"task":7,"body":"Try the last week"})),
        ("agents.taskWithdraw", json!({"session":1,"credential":TOKEN,"task":7})),
    ];
    for (method, params) in asks {
        let AgentAnswer::Asking(ticket) = app.agent_request(method, &params) else { panic!("{method}: expected approval") };
        let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
        assert!(!ask.shown.contains(TOKEN) && ask.params.get("credential").is_none(), "{method}: the credential is shown");
        app.agent_decide(ticket, true, false);
        assert_eq!(app.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))], "{method}");
    }
    // Keeping or giving back a claim is never asked about: the desktop app sends it to the store
    // (a renewal waiting for the person could outlast its lease).
    for method in mailcraft_engine::agents::TASK_HOLDS {
        let params = json!({"session":2,"credential":TOKEN,"task":7});
        assert!(matches!(app.agent_request(method, &params), AgentAnswer::Now(Err(_))), "{method}");
        assert!(!app.agents_waiting(), "{method}");
    }
    let shown = |app: &mut MailApp, params: &serde_json::Value| {
        let AgentAnswer::Asking(ticket) = app.agent_request("agents.taskOffer", params) else { panic!("expected approval") };
        app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap().params.clone()
    };
    assert_eq!(shown(&mut app, &offer)["title"], "Summarise the thread");
    // What can't be asked about is refused at once.
    let mut bad = offer.clone();
    bad["forConversation"] = json!(3);
    for (method, params) in [
        ("agents.taskOffer", bad),
        ("agents.taskOffer", json!({"session":1,"credential":TOKEN,"title":""})),
        ("agents.taskOffer", json!({"session":1,"credential":TOKEN,"title":"Mine","forSession":1})),
        ("agents.taskOffer", json!({"session":1,"credential":"short","title":"Plan"})),
        ("agents.taskClaim", json!({"session":2,"credential":TOKEN,"task":0})),
        ("agents.taskClaim", json!({"session":2,"credential":TOKEN,"task":7,"leaseSeconds":1})),
        ("agents.taskFinish", json!({"session":2,"credential":TOKEN,"task":7,"outcome":"maybe"})),
        ("agents.taskReply", json!({"session":3,"credential":TOKEN,"task":7,"body":""})),
    ] {
        assert!(matches!(app.agent_request(method, &params), AgentAnswer::Now(Err(_))), "{method} {params}");
    }
    // A board method can't be slipped in as a command.
    let AgentAnswer::Now(Err(_)) = app.agent_request("engine.execute", &json!({"command":"agents.taskClaim","params":{}})) else {
        panic!("ran as a command")
    };
}

#[test]
fn the_board_lists_tasks_by_state_and_the_person_withdraws_or_reassigns_one() {
    let (mut a, _) = app("agent-task-board");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    a.take_local_directory_request();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent sessions");
    frame(&ctx, &mut a, vec![]);
    let runs = a.take_local_directory_request().unwrap();
    runs.reply.send(Ok(vec![])).ok().unwrap();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent tasks");
    let board = a.take_local_directory_request().unwrap();
    assert_eq!((board.view, board.task), (DirectoryView::Tasks(TaskState::Offered), None));
    let task = |id, claimer| DirectoryRow::Task {
        id,
        title: format!("Fixture task {id}"),
        offerer: 3,
        agent: "Planner".into(),
        for_session: None,
        for_conversation: Some(5),
        claimer,
        result: None,
    };
    board.reply.send(Ok(vec![task(9, None)])).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0));
    assert!(has(&drawn, "#9 Fixture task 9") && has(&drawn, "From #3 Planner → Conversation #5"), "{drawn:?}");

    // Withdrawing asks first, in red; Cancel leaves the task as it was.
    click_named(&ctx, &mut a, "Withdraw…");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), "This task will be withdrawn, and no one can claim it again."));
    click_named(&ctx, &mut a, "Cancel");
    frame(&ctx, &mut a, vec![]);
    assert!(a.take_local_directory_request().is_none());
    click_named(&ctx, &mut a, "Withdraw…");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Withdraw");
    let withdrawn = a.take_local_directory_request().unwrap();
    assert_eq!((withdrawn.view, withdrawn.task), (DirectoryView::Tasks(TaskState::Offered), Some(TaskAction::Withdraw(9))));
    withdrawn.reply.send(Ok(vec![task(8, None)])).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }

    // The claimed tasks, and one offered to a session instead.
    click_named(&ctx, &mut a, "Claimed");
    let claimed = a.take_local_directory_request().unwrap();
    assert_eq!((claimed.view, claimed.task), (DirectoryView::Tasks(TaskState::Claimed), None));
    claimed.reply.send(Ok(vec![task(8, Some(4))])).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), "Claimed by #4"));
    click_named(&ctx, &mut a, "Reassign…");
    frame(&ctx, &mut a, vec![]);
    a.ui.agents.directory.acting = crate::app::agent_directory::tasks::Acting::Reassigning(8, "6".into());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Reassign");
    let reassigned = a.take_local_directory_request().unwrap();
    assert_eq!(reassigned.task, Some(TaskAction::Reassign { task: 8, session: 6 }));
    reassigned.reply.send(Err("The task can't be reassigned".into())).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), "Couldn't be done"));
    // A finished task offers nothing to do.
    click_named(&ctx, &mut a, "Done");
    let done = a.take_local_directory_request().unwrap();
    let mut finished = task(7, Some(4));
    if let DirectoryRow::Task { result, .. } = &mut finished {
        *result = Some("Summarised".into());
    }
    done.reply.send(Ok(vec![finished])).ok().unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0));
    assert!(has(&drawn, "Summarised") && !has(&drawn, "Withdraw…") && !has(&drawn, "Reassign…"), "{drawn:?}");
    assert!(a.agent_may_picture(&json!({})).is_err(), "the board is not pictured for agents");
}

/// A kept script's change to the board (fork issue 136) is asked about as an agent's is, and the
/// asking window says which kept script asks, its credential kept out of what's shown.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_kept_scripts_change_says_which_script_asks() {
    let (mut a, _) = app("agent-task-script");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let offer = json!({"session":5,"credential":TOKEN,"title":"Tidy the inbox"});
    let AgentAnswer::Asking(ticket) = a.agent_request("agents.taskOffer", &offer) else { panic!("expected approval") };
    a.agent_ask_from_script(ticket, "board");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(has(&drawn, "Asked by the kept script board"), "{drawn:?}");
    assert!(!drawn.iter().any(|t| t.contains(TOKEN)), "the credential isn't shown");
    // Allow waits a moment as a question comes to the front (a frame is a 60th of a second).
    for _ in 0..70 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))]);
}

/// An agent ending its session waits for the person, with its credential kept out of what's
/// shown; what can't be asked about is refused at once.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn an_agent_ending_its_session_waits_for_the_person() {
    let (mut app, _) = app("agent-session-end-asks");
    let end = json!({"session":2,"credential":TOKEN});
    assert!(matches!(app.agent_request("agents.sessionEnd", &end), AgentAnswer::Now(Err(_))), "agents off");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.sessionEnd", &end) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert!(!ask.shown.contains(TOKEN) && ask.params.get("credential").is_none(), "the credential is shown");
    assert_eq!(ask.params, json!({"session":2}));
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))]);
    for params in [
        json!({"session":0,"credential":TOKEN}),
        json!({"session":2,"credential":"short"}),
        json!({"session":2}),
        json!({"session":2,"credential":TOKEN,"other":3}),
    ] {
        assert!(matches!(app.agent_request("agents.sessionEnd", &params), AgentAnswer::Now(Err(_))), "{params}");
    }
    let AgentAnswer::Now(Err(_)) = app.agent_request("engine.execute", &json!({"command":"agents.sessionEnd","params":{}})) else {
        panic!("ran as a command")
    };
}

/// With a session selected, the board lists its tasks alone; All tasks lists every one. The
/// person ends a session from its page, asked first in red, and it then shows as ended.
#[test]
fn the_board_follows_the_selected_session_and_the_person_ends_one() {
    let (mut a, _) = app("agent-session-end");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    a.take_local_directory_request();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent sessions");
    frame(&ctx, &mut a, vec![]);
    let run = |ended| DirectoryRow::Run { id: 7, title: "Agenda".into(), agent: "Planner".into(), at: 200, started: 100, ended };
    let settle = |a: &mut MailApp| {
        for _ in 0..3 {
            frame(&ctx, a, vec![]);
        }
    };
    let runs = a.take_local_directory_request().unwrap();
    assert_eq!((runs.session, runs.end), (None, None));
    runs.reply.send(Ok(vec![run(None)])).ok().unwrap();
    settle(&mut a);
    click_named(&ctx, &mut a, "#7 Planner Agenda");
    a.take_local_directory_request().unwrap().reply.send(Ok(vec![])).ok().unwrap();
    settle(&mut a);

    // The selected session's board.
    click_named(&ctx, &mut a, "Agent tasks");
    let board = a.take_local_directory_request().unwrap();
    assert_eq!((board.view, board.session), (DirectoryView::Tasks(TaskState::Offered), Some(7)));
    board.reply.send(Ok(vec![])).ok().unwrap();
    settle(&mut a);
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0));
    assert!(has(&drawn, "#7 Planner Agenda") && has(&drawn, "All tasks"), "{drawn:?}");
    click_named(&ctx, &mut a, "Claimed");
    assert_eq!(a.take_local_directory_request().unwrap().session, Some(7), "its tabs keep to it");
    settle(&mut a);
    click_named(&ctx, &mut a, "All tasks");
    let all = a.take_local_directory_request().unwrap();
    assert_eq!((all.view, all.session), (DirectoryView::Tasks(TaskState::Claimed), None));
    all.reply.send(Ok(vec![])).ok().unwrap();
    settle(&mut a);
    assert!(!has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), "All tasks"));

    // Back to the session: ending it asks first; Cancel leaves it as it was.
    click_named(&ctx, &mut a, "Agent sessions");
    a.take_local_directory_request().unwrap().reply.send(Ok(vec![run(None)])).ok().unwrap();
    settle(&mut a);
    click_named(&ctx, &mut a, "#7 Planner Agenda");
    a.take_local_directory_request().unwrap().reply.send(Ok(vec![])).ok().unwrap();
    settle(&mut a);
    click_named(&ctx, &mut a, "End session…");
    frame(&ctx, &mut a, vec![]);
    let asked = "This session will end: the tasks it holds are given back, those it offered that no one claimed are withdrawn, it leaves its conversations and channels, and its agent can't use it any more.";
    assert!(has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), asked));
    click_named(&ctx, &mut a, "Cancel");
    frame(&ctx, &mut a, vec![]);
    assert!(a.take_local_directory_request().is_none());
    click_named(&ctx, &mut a, "End session…");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "End session");
    let ended = a.take_local_directory_request().unwrap();
    assert_eq!((ended.view, ended.end), (DirectoryView::Events(7), Some(7)));
    ended.reply.send(Ok(vec![DirectoryRow::Event { id: 12, title: "session.ended".into(), at: 300 }])).ok().unwrap();
    settle(&mut a);
    let drawn = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0));
    assert!(has(&drawn, "Ended") && has(&drawn, "session.ended") && !has(&drawn, "End session…"), "{drawn:?}");
    // The next page asks nothing more of it.
    click_named(&ctx, &mut a, "Activity");
    assert_eq!(a.take_local_directory_request().unwrap().end, None);

    // An ended session in the list says so, and offers no end.
    click_named(&ctx, &mut a, "Agent sessions");
    a.take_local_directory_request().unwrap().reply.send(Ok(vec![run(Some(300))])).ok().unwrap();
    settle(&mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), "Ended"));
    click_named(&ctx, &mut a, "#7 Planner Agenda");
    a.take_local_directory_request().unwrap().reply.send(Ok(vec![])).ok().unwrap();
    settle(&mut a);
    assert!(!has(&drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 1200.0)), "End session…"));
}
