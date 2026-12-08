//! Five separately started stdio MCP clients on one named channel, through the desktop control
//! listener: three subscribers, a publisher, and an outsider.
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

/// What a tool call says when it fails.
fn refused(client: &mut Client, tool: &str, args: Value) -> bool {
    client.request("tools/call", json!({"name":tool,"arguments":args}))["isError"] == true
}

// The test driver treats a malformed response as a failed assertion.
#[allow(clippy::unwrap_used)]
fn ids(page: &Value) -> Vec<Value> {
    page["messages"].as_array().unwrap().iter().map(|m| m["id"].clone()).collect()
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn three_subscribers_each_receive_a_fourth_clients_publish_once() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-channel-{}", std::process::id()));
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
        let mut a = Client::open(&cli, &path, "owner");
        let mut b = Client::open(&cli, &path, "second");
        let mut c = Client::open(&cli, &path, "third");
        let mut d = Client::open(&cli, &path, "publisher");
        let mut e = Client::open(&cli, &path, "outsider");
        let [a_session, b_session, c_session, d_session, e_session] =
            [&mut a, &mut b, &mut c, &mut d, &mut e].map(|client| client.call("create_agent_session", json!({})));
        let created = a.call(
            "create_agent_channel",
            with(
                &a_session,
                json!({"channel":"tasks","publishers":[d_session["session"]],"subscribers":[b_session["session"],c_session["session"]]}),
            ),
        );
        assert_eq!(created["created"], true);
        for (client, session) in [(&mut a, &a_session), (&mut b, &b_session), (&mut c, &c_session)] {
            assert_eq!(client.call("subscribe_agent_channel", with(session, json!({"channel":"tasks"})))["acknowledged"], 0);
        }
        // The outsider is refused both, even with each request allowed in the window.
        assert!(refused(&mut e, "subscribe_agent_channel", with(&e_session, json!({"channel":"tasks"}))));
        assert!(refused(&mut e, "publish_agent_channel", with(&e_session, json!({"channel":"tasks","requestId":"e","body":"Mine now"}))));
        assert!(refused(&mut e, "read_agent_channel", with(&e_session, json!({"channel":"tasks","after":0,"limit":8}))));
        let read = json!({"channel":"tasks","limit":8});
        let mut wait = read.clone();
        wait["waitMs"] = json!(3000);
        let offer = json!({"channel":"tasks","requestId":"offer-7","body":"Task 7 is offered"});
        let (sent, woken) = std::thread::scope(|threads| {
            let listener = threads.spawn(|| b.call("read_agent_channel", with(&b_session, wait)));
            std::thread::sleep(Duration::from_millis(200));
            assert!(!listener.is_finished());
            let sent = d.call("publish_agent_channel", with(&d_session, offer.clone()));
            let published = Instant::now();
            let woken = listener.join().unwrap();
            assert!(published.elapsed() < Duration::from_secs(2), "the publish woke the waiting read before its deadline");
            (sent, woken)
        });
        assert_eq!(sent["position"], 1);
        assert_eq!(ids(&woken), [sent["message"].clone()]);
        // A retry is the same message, delivered once.
        assert_eq!(d.call("publish_agent_channel", with(&d_session, offer))["message"], sent["message"]);
        for (client, session) in [(&mut a, &a_session), (&mut b, &b_session), (&mut c, &c_session)] {
            let page = client.call("read_agent_channel", with(session, read.clone()));
            assert_eq!(ids(&page), [sent["message"].clone()]);
            assert_eq!(page["messages"][0]["sender"], d_session["session"]);
            assert_eq!(page["missed"], 0);
            client.call("acknowledge_agent_channel", with(session, json!({"channel":"tasks","position":1})));
            assert!(ids(&client.call("read_agent_channel", with(session, read.clone()))).is_empty(), "received once");
        }
        // The third subscriber goes away; what is published meanwhile waits for it.
        drop(c);
        let later = d.call("publish_agent_channel", with(&d_session, json!({"channel":"tasks","requestId":"offer-8","body":"Task 8 is offered"})));
        let mut c = Client::open(&cli, &path, "third-reconnected");
        let caught_up = c.call("read_agent_channel", with(&c_session, read.clone()));
        assert_eq!(ids(&caught_up), [later["message"].clone()]);
        assert_eq!(caught_up["messages"][0]["position"], 2);
        c.call("acknowledge_agent_channel", with(&c_session, json!({"channel":"tasks","position":2})));
        assert!(ids(&c.call("read_agent_channel", with(&c_session, read))).is_empty());
    });
    let start = Instant::now();
    while !clients.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(90), "clients timed out");
        channel.follow(&mut app, &ctx, Some(&store));
        for (ticket, _, _) in &channel.asking {
            app.agent_decide(*ticket, true, false);
        }
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    clients.join().unwrap();
    let settle = Instant::now();
    while app.agents_log().filter(|r| r.what.starts_with("agent.channel.")).count() < 2 && settle.elapsed() < Duration::from_secs(5) {
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Two publishes committed, each noted once, by channel and row ID alone.
    let noted: Vec<String> = app.agents_log().filter(|r| r.what.starts_with("agent.channel.")).map(|r| r.what.clone()).collect();
    assert_eq!(noted.len(), 2, "{noted:?}");
    assert!(!app.agents_log().any(|r| r.what.contains("Task")));
    channel.stop();
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
