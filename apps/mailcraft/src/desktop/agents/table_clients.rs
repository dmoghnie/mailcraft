//! Two separately started stdio MCP clients, each with its own session and credential, on their
//! scratch tables through the desktop control listener: each makes and queries a table, one is
//! refused the other's until it is shared, and the limits refuse with their names.
use super::mailbox_clients::Client;
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};

/// The fields a tool takes, with the session's own ID and credential.
fn with(session: &Value, mut fields: Value) -> Value {
    fields["session"] = session["session"].clone();
    fields["credential"] = session["credential"].clone();
    fields
}

/// What a refused tool call says; a call that wasn't refused fails the test.
// The test driver treats a malformed response as a failed assertion.
#[allow(clippy::unwrap_used)]
fn refusal(client: &mut Client, tool: &str, args: Value) -> String {
    let result = client.request("tools/call", json!({"name":tool,"arguments":args}));
    let text = result["content"][0]["text"].as_str().unwrap().to_owned();
    assert_eq!(result["isError"], true, "{tool} was taken: {text}");
    text
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn two_clients_keep_their_tables_apart_until_one_shares() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-tables-{}", std::process::id()));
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
        let mut a = Client::open(&cli, &path, "planner");
        let mut b = Client::open(&cli, &path, "reviewer");
        let a_session = a.call("create_agent_session", json!({"agent":"Planner","run":"Notes"}));
        let b_session = b.call("create_agent_session", json!({"agent":"Reviewer","run":"Notes"}));
        for (client, session, body) in [(&mut a, &a_session, "from a"), (&mut b, &b_session, "from b")] {
            let made = client.call("change_agent_tables", with(session, json!({"sql":"CREATE TABLE notes (id int, body text, e vector(2))"})));
            assert_eq!(made["command"], "CREATE TABLE");
            client.call("change_agent_tables", with(session, json!({"sql":format!("INSERT INTO notes VALUES (1, '{body}', '[3,4]')")})));
            let rows = client.call("query_agent_tables", with(session, json!({"sql":"SELECT body, e <-> '[0,0]' AS far FROM notes"})));
            assert_eq!(rows["columns"], json!(["body", "far"]));
            assert_eq!(rows["rows"], json!([[body, "5"]]));
        }
        let theirs = json!({"sql":format!("SELECT body FROM mc_agent_{}.notes", a_session["session"])});
        let refused = refusal(&mut b, "query_agent_tables", with(&b_session, theirs.clone()));
        assert!(refused.contains("permission denied for schema"), "{refused}");
        // The store's own tables are out of reach, however the statement asks.
        for sql in ["SELECT owner FROM agent_sessions", "RESET ROLE; SELECT owner FROM agent_sessions", "SET ROLE postgres"] {
            refusal(&mut b, "query_agent_tables", with(&b_session, json!({"sql":sql})));
        }

        let shared = a.call("share_agent_table", with(&a_session, json!({"table":"notes","withSession":b_session["session"]})));
        assert_eq!(shared["added"], true);
        assert_eq!(b.call("query_agent_tables", with(&b_session, theirs.clone()))["rows"], json!([["from a"]]));
        let write = json!({"sql":format!("DELETE FROM mc_agent_{}.notes", a_session["session"])});
        refusal(&mut b, "change_agent_tables", with(&b_session, write));
        a.call("unshare_agent_table", with(&a_session, json!({"table":"notes","withSession":b_session["session"]})));
        refusal(&mut b, "query_agent_tables", with(&b_session, theirs));

        let slow = refusal(&mut a, "query_agent_tables", with(&a_session, json!({"sql":"SELECT pg_sleep(5)","timeoutMs":300})));
        assert!(slow.contains("time limit of 300 ms"), "{slow}");
        // Past the run's scratch quota (16 MiB unless the person changed it): nothing is kept.
        let fill = json!({"sql":"INSERT INTO notes SELECT i, repeat(md5(i::text), 10) FROM generate_series(1, 60000) i"});
        let over = refusal(&mut a, "change_agent_tables", with(&a_session, fill));
        assert!(over.contains("run over its scratch quota"), "{over}");
        assert_eq!(a.call("query_agent_tables", with(&a_session, json!({"sql":"SELECT count(*) FROM notes"})))["rows"], json!([["1"]]));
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
    clients.join().unwrap();
    channel.stop();
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
