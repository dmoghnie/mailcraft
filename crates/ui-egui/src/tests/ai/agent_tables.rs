//! UI tests: agents' scratch tables in the open window. A change to them, or a share, waits for
//! the person, shown with the statement and without the session's credential; File › Info shows
//! a run's tables and drops them once the person confirms.

use super::*;
use crate::AgentAnswer;
use serde_json::Value;

const TOKEN: &str = "00000000-0000-0000-0000-000000000001";

#[test]
fn table_changes_are_checked_then_asked_with_the_statement_and_without_the_credential() {
    let (mut app, _) = app("table-requests");
    app.run("options.agents", json!({"on": true}));
    app.run("options.agentsRun", json!({"on": true}));
    let base = json!({"session":1,"credential":TOKEN});
    let with = |fields: Value| {
        let mut request = base.clone();
        for (key, value) in fields.as_object().into_iter().flatten() {
            request[key] = value.clone();
        }
        request
    };
    for (method, invalid) in [
        ("agents.sqlExecute", with(json!({}))),
        ("agents.sqlExecute", with(json!({"sql":"  "}))),
        ("agents.sqlExecute", with(json!({"sql":"x".repeat(100_001)}))),
        ("agents.sqlExecute", with(json!({"sql":"SELECT 1","timeoutMs":0}))),
        ("agents.sqlExecute", with(json!({"sql":"SELECT 1","credential":"short"}))),
        ("agents.sqlShare", with(json!({"table":"notes"}))),
        ("agents.sqlShare", with(json!({"table":"notes","withSession":2,"withConversation":3}))),
        ("agents.sqlShare", with(json!({"table":"","withSession":2}))),
        ("agents.sqlUnshare", with(json!({"table":"notes","withSession":0}))),
    ] {
        assert!(matches!(app.agent_request(method, &invalid), AgentAnswer::Now(Err(_))), "{method}: {invalid}");
    }
    // Reading goes to the agents' store, never through the window.
    assert!(matches!(app.agent_request("agents.sqlQuery", &with(json!({"sql":"SELECT 1"}))), AgentAnswer::Now(Err(_))));

    let change = with(json!({"sql":"CREATE TABLE notes (body text)","timeoutMs":500}));
    let AgentAnswer::Asking(ticket) = app.agent_request("agents.sqlExecute", &change) else { panic!("expected approval") };
    let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert_eq!(ask.label, "Change an agent's scratch tables");
    assert_eq!(ask.params, json!({"session":1,"sql":"CREATE TABLE notes (body text)","timeoutMs":500}));
    assert!(!ask.shown.contains(TOKEN));
    app.agent_decide(ticket, true, false);
    assert_eq!(app.agent_decisions(), vec![(ticket, Ok(Value::Null))]);

    for (method, label, fields) in [
        ("agents.sqlShare", "Share an agent's scratch table", json!({"table":"notes","withConversation":4})),
        ("agents.sqlUnshare", "Stop sharing an agent's scratch table", json!({"table":"notes","withSession":2})),
    ] {
        let AgentAnswer::Asking(ticket) = app.agent_request(method, &with(fields.clone())) else { panic!("{method} expected approval") };
        let ask = app.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
        assert_eq!(ask.label, label);
        let mut shown = fields;
        shown["session"] = json!(1);
        assert_eq!(ask.params, shown);
        app.agent_decide(ticket, false, false);
        assert!(matches!(app.agent_decisions().as_slice(), [(id, Err(_))] if *id == ticket));
    }
}

#[test]
fn the_storage_page_shows_a_runs_tables_and_drops_them_once_confirmed() {
    let (mut a, _) = app("local-agent-tables");
    a.take_local_directory_request();
    a.ui.agents.directory.selected = Some((7, "Planner".into()));
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Agent storage");
    frame(&ctx, &mut a, vec![]);
    let req = a.take_local_storage_request().unwrap();
    assert!(matches!(req.work, crate::StorageWork::Usage(7)));
    req.reply
        .send(Ok(Some(crate::StorageReply { run: 40_960, agent: 40_960, run_limit: 100_000, agent_limit: 300_000, tables: 32_768, kept: false })))
        .ok()
        .unwrap();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let text = drawn_strings(&ctx, &mut a, egui::vec2(1280., 1200.));
    assert!(has(&text, "Run tables: 32768 B"), "{text:?}");
    assert!(has(&text, "Backups leave out agents' scratch tables, and restoring one drops them."));
    // Asked first: nothing is dropped until the person confirms, and Cancel drops nothing.
    click_named(&ctx, &mut a, "Drop this run's tables…");
    assert!(a.take_local_storage_request().is_none());
    assert!(has(
        &drawn_strings(&ctx, &mut a, egui::vec2(1280., 1200.)),
        "This run's tables and what they hold will be dropped, and can't be brought back."
    ));
    click_named(&ctx, &mut a, "Cancel");
    assert!(a.take_local_storage_request().is_none());
    click_named(&ctx, &mut a, "Drop this run's tables…");
    click_named(&ctx, &mut a, "Drop tables");
    let drop = a.take_local_storage_request().unwrap();
    assert!(matches!(drop.work, crate::StorageWork::DropTables(7)));
    // The store's queue was full: the request isn't lost, it is given again.
    a.local_storage_request_later(drop);
    assert!(matches!(a.take_local_storage_request().unwrap().work, crate::StorageWork::DropTables(7)));
}

/// The storage page of a run with tables, its usage answered with `kept`; drawn, its strings.
fn storage_page(a: &mut MailApp, ctx: &egui::Context, ended: bool, kept: bool) -> Vec<String> {
    a.take_local_directory_request();
    a.ui.agents.directory.selected = Some((7, "Planner".into()));
    a.ui.agents.directory.selected_ended = ended;
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Info));
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(ctx, a, vec![]);
    click_named(ctx, a, "Agent storage");
    frame(ctx, a, vec![]);
    let req = a.take_local_storage_request().unwrap();
    let reply = crate::StorageReply { run: 40_960, agent: 40_960, run_limit: 100_000, agent_limit: 300_000, tables: 32_768, kept };
    req.reply.send(Ok(Some(reply))).ok().unwrap();
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
    drawn_strings(ctx, a, egui::vec2(1280., 1200.))
}

#[test]
fn an_ended_runs_tables_are_kept_with_one_tick_and_a_running_ones_arent_offered_it() {
    let said = "This run has ended: its tables are dropped 30 days after it ended, unless they're kept.";
    let (mut a, _) = app("local-agent-keep-running");
    let text = storage_page(&mut a, &egui::Context::default(), false, false);
    assert!(has(&text, "Run tables: 32768 B") && !has(&text, said) && !has(&text, "Keep this run's tables"), "{text:?}");

    let (mut a, _) = app("local-agent-keep");
    let ctx = egui::Context::default();
    let text = storage_page(&mut a, &ctx, true, false);
    assert!(has(&text, said) && has(&text, "Keep this run's tables"), "{text:?}");
    // Not asked first: it's undone as easily.
    click_named(&ctx, &mut a, "Keep this run's tables");
    let keep = a.take_local_storage_request().unwrap();
    assert!(matches!(keep.work, crate::StorageWork::KeepTables { session: 7, keep: true }));

    // Kept, the tick takes it back.
    let (mut a, _) = app("local-agent-kept");
    let ctx = egui::Context::default();
    storage_page(&mut a, &ctx, true, true);
    click_named(&ctx, &mut a, "Keep this run's tables");
    assert!(matches!(a.take_local_storage_request().unwrap().work, crate::StorageWork::KeepTables { session: 7, keep: false }));
}

#[test]
fn the_windows_own_requests_the_store_couldnt_take_are_given_again() {
    let (mut a, _) = app("local-agent-later");
    a.take_local_directory_request();
    a.ui.agents.directory.load();
    let listed = a.take_local_directory_request().unwrap();
    a.local_directory_request_later(listed);
    let again = a.take_local_directory_request().unwrap();
    // Its answer still reaches the page that asked.
    again.reply.send(Ok(Vec::new())).ok().unwrap();
    a.ui.agents.directory.poll();
    assert!(!a.ui.agents.directory.loading && !a.ui.agents.directory.error);
    // One the person asked for since is the one given.
    a.ui.agents.directory.load();
    let newer = a.take_local_directory_request().unwrap();
    a.ui.agents.directory.search = "newer".into();
    a.ui.agents.directory.load();
    a.local_directory_request_later(newer);
    assert_eq!(a.take_local_directory_request().unwrap().search, "newer");
}
