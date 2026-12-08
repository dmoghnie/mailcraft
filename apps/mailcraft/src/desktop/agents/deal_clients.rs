//! The business hub's deals with real, independently authenticated MCP clients through the
//! desktop control listener: one session saves a deal and links it to a conversation, each change
//! allowed by the person in the window; another session reads it with its own credential; a
//! change naming an account kept from agents is refused, and a deal naming one is left out of
//! what agents read; and the window's own list of deals takes the agent's change.
use super::mailbox_clients::Client;
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};

fn with(session: &Value, mut fields: Value) -> Value {
    fields["session"] = session["session"].clone();
    fields["credential"] = session["credential"].clone();
    fields
}

fn refused(client: &mut Client, tool: &str, args: Value) -> bool {
    client.request("tools/call", json!({"name":tool,"arguments":args}))["isError"] == true
}

/// A read of the deals whose params aren't an object is answered as invalid: naming the accounts
/// kept from agents in them would panic.
#[test]
fn a_read_of_deals_with_params_that_arent_an_object_is_refused() {
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_hidden = vec!["gallery".into()];
    for params in [json!([]), json!("x"), json!(7), json!(null)] {
        let (req, answer) = ControlRequest::new("agents.deals", params.clone());
        assert!(to_store(&app, req, None).is_none(), "{params}");
        let read = answer.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(read["ok"], false, "{params}: {read}");
    }
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn agents_change_deals_only_as_the_person_allows_and_read_them_with_their_own_credential() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap_or_default());
    let root = std::env::temp_dir().join(format!("mailcraft-stdio-deals-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap_or_default();
    let ctx = egui::Context::default();
    let store = store::Events::start(&root, ctx.clone()).unwrap();
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    app.session.prefs.agents_hidden = vec!["gallery".into()];
    let mut channel = Channel::new(Some(root.clone()));
    channel.follow(&mut app, &ctx, Some(&store));
    let path = root.clone();
    let clients = std::thread::spawn(move || {
        let mut planner = Client::open(&cli, &path, "planner");
        let mut reader = Client::open(&cli, &path, "reader");
        let planner_session = planner.call("create_agent_session", json!({"agent":"Planner","run":"Pipeline"}));
        let reader_session = reader.call("create_agent_session", json!({"agent":"Reader","run":"Review"}));
        let deal = json!({"title":"Studio rebrand","organisation":"Northwind Films","stage":"proposal","value":"12500","currency":"EUR","nextStep":"2026-12-14"});
        let uid = planner.call("save_deal", with(&planner_session, json!({"deal":deal})))["deal"].as_str().unwrap_or_default().to_owned();
        assert!(uid.starts_with("deal-"), "{uid}");
        let link = json!({"deal":uid,"kind":"message","account":"sample","item":"sample:1:4:INBOX"});
        assert_eq!(planner.call("link_deal", with(&planner_session, link))["linked"], true);
        // Kept from agents: neither saved nor linked, and not read.
        let gallery = json!({"title":"Opening night","stage":"lead","contact":{"account":"gallery","uid":"card-1"}});
        assert!(refused(&mut planner, "save_deal", with(&planner_session, json!({"deal":gallery}))));
        let kept = json!({"deal":uid,"kind":"message","account":"gallery","item":"gallery:1:2:INBOX"});
        assert!(refused(&mut planner, "link_deal", with(&planner_session, kept)));
        // Read with the reader's own credential; another's credential reads nothing.
        let deals = reader.call("list_deals", with(&reader_session, json!({})));
        let listed = deals["deals"].as_array().cloned().unwrap_or_default();
        assert_eq!(listed.len(), 1, "{deals}");
        assert_eq!((&listed[0]["uid"], &listed[0]["stage"], &listed[0]["by"]), (&json!(uid), &json!("proposal"), &planner_session["session"]));
        assert_eq!(listed[0]["links"][0]["item"], "sample:1:4:INBOX");
        let mixed = json!({"session":reader_session["session"],"credential":planner_session["credential"]});
        assert!(refused(&mut reader, "list_deals", mixed));
        (uid, reader_session)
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
    // The window's deals take the agent's change.
    let (uid, reader) = outcome.as_ref().cloned().unwrap_or_default();
    while !(app.session.hub.settled() && app.session.hub.deal(&uid).is_some_and(|d| d.links.len() == 1)) {
        assert!(start.elapsed() < Duration::from_secs(120), "the window's deals never took the change");
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(20));
    }
    // Kept from agents now: the deal naming that account is left out of what they read.
    app.session.prefs.agents_hidden = vec!["sample".into()];
    // The window names the accounts kept, over the agent's own list.
    let (req, answer) = ControlRequest::new("agents.deals", with(&reader, json!({"hidden": []})));
    assert!(to_store(&app, req, Some(&store)).is_none());
    let read = answer.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!((&read["ok"], &read["result"]["deals"]), (&json!(true), &json!([])), "{read}");
    channel.stop();
    drop(store);
    let _ = std::fs::remove_dir_all(root);
    assert!(outcome.is_ok(), "the clients failed");
}
