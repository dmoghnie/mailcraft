//! Design G, section 1 (owner's decision 12): new mail told of by key alone, against a fake window
//! whose feed gives the keys queued in it (no MailCraft is started), and with MailCraft closed on
//! the sample mailbox.

use super::super::notify::{self, Notifier};
use super::*;
use std::sync::Mutex;

/// The fake window's control methods, as MailCraft's channel names them.
struct FakeFeed;

impl craft_control::server::Protocol for FakeFeed {
    fn summary(&self, method: &str, _: &Value) -> craft_control::server::Summary {
        let effect = if matches!(method, "engine.execute" | "engine.propose") { Effect::Changes } else { Effect::ReadsOnly };
        craft_control::server::Summary { what: format!("`{method}`"), effect, command: None, steps: None, long: false }
    }
    fn document(&self) -> &'static str {
        "mailbox"
    }
    fn change_event(&self) -> &'static str {
        "mailbox.changed"
    }
    fn revision_method(&self) -> &'static str {
        "mailbox.revision"
    }
    fn docs(&self) -> &'static str {
        "docs/mcp.md"
    }
    fn capabilities(&self) -> Value {
        json!({"methods": ["agents.read", "engine.execute"]})
    }
}

/// A window on `root` whose feed of new mail gives what came into `news` after the cursor asked
/// after (`9.<n>`: the first n had come), and which keeps one proposal, `p9-1`, in `state`. Each
/// request it took is kept, with its params.
struct FakeWindowFeed {
    news: Arc<Mutex<Vec<String>>>,
    state: Arc<Mutex<String>>,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

impl FakeWindowFeed {
    fn open(root: &Path) -> FakeWindowFeed {
        let news: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let state = Arc::new(Mutex::new("waiting".to_string()));
        let (queued, kept, now) = (news.clone(), seen.clone(), state.clone());
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let token = craft_control::server::new_token().unwrap();
        let token_file = root.join(craft_control::agents::TOKEN_FILE);
        app().write_token_file(&token_file, &token).unwrap();
        let hub = Arc::new(craft_control::server::Hub::new(FakeFeed, || {}, 1 << 20));
        let (tx, requests) = std::sync::mpsc::channel::<craft_control::ControlRequest>();
        let stop = hub.listen_stoppable(listener, token, tx, false).unwrap();
        craft_control::agents::write_connection(root, &craft_control::agents::Connection::new(port, token_file, "MailCraft (test)")).unwrap();
        std::thread::spawn(move || {
            let _stop = stop;
            for req in requests {
                kept.lock().unwrap().push((req.method.clone(), req.params.clone()));
                let result = match (req.method.as_str(), req.params["tool"].as_str()) {
                    ("agents.read", Some("mail_arrivals")) => {
                        let news = queued.lock().unwrap();
                        let after = req.params["args"]["cursor"].as_str().and_then(|c| c.strip_prefix("9.")).and_then(|n| n.parse().ok());
                        let keys = after.map_or(&[][..], |n: usize| news.get(n..).unwrap_or_default());
                        // A cursor not of this feed's (`9.`): some may be missing.
                        let reset = req.params["args"]["cursor"].is_string() && after.is_none();
                        json!({"cursor": format!("9.{}", news.len()), "keys": keys, "reset": reset, "live": true, "more": false})
                    }
                    ("engine.propose", _) => json!({"proposal": "p9-1", "command": req.params["command"], "state": "waiting"}),
                    ("engine.proposal", _) => json!({"proposal": req.params["proposal"], "state": *now.lock().unwrap()}),
                    _ => json!({"ran": req.params["command"]}),
                };
                let _ = req.reply.send(json!({"ok": true, "result": result}));
            }
        });
        FakeWindowFeed { news, state, seen }
    }

    fn arrives(&self, key: &str) {
        self.news.lock().unwrap().push(key.into());
    }

    fn asked(&self) -> Vec<(String, Value)> {
        self.seen.lock().unwrap().clone()
    }

    fn decides(&self, state: &str) {
        *self.state.lock().unwrap() = state.into();
    }

    /// How many times proposal `p9-1` was read.
    fn proposal_reads(&self) -> usize {
        self.asked().iter().filter(|(m, _)| m == "engine.proposal").count()
    }
}

/// A notifier for `watch` on `root`, and the lines it writes.
fn notifier(root: &Path, watch: &notify::Shared) -> (Notifier, Arc<Mutex<Vec<Value>>>) {
    let lines: Arc<Mutex<Vec<Value>>> = Arc::default();
    let written = lines.clone();
    let sink: notify::Sink = Arc::new(move |line: &str| written.lock().unwrap().push(serde_json::from_str(line).unwrap()));
    (Notifier::new(root.to_path_buf(), watch.clone(), sink), lines)
}

const KEY: &str = "sample:1:99:INBOX";

#[test]
fn nothing_is_asked_without_a_client_wanting_it() {
    let (root, _) = sample("notify-idle");
    settings(&root, json!({"agents": true}));
    let window = FakeWindowFeed::open(&root);
    window.arrives(KEY);
    let watch = notify::Shared::default();
    let (mut n, lines) = notifier(&root, &watch);
    for _ in 0..3 {
        n.tick();
    }
    assert!(window.asked().is_empty(), "{:?}", window.asked());
    assert!(lines.lock().unwrap().is_empty());
    assert!(!notify::woken(&watch));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_channel_push_names_the_key_alone_and_wakes_the_client() {
    let (root, files) = sample("notify-channel");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let window = FakeWindowFeed::open(&root);
    let mut tools = MailTools::new(root.clone(), files);
    notify::lock(&tools.watch).channel = true;
    let (mut n, lines) = notifier(&root, &tools.watch);
    // The first look finds where the feed stands; what was there before isn't new.
    n.tick();
    assert!(lines.lock().unwrap().is_empty());
    tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap();
    let before = window.asked().into_iter().find(|(m, _)| m == "engine.execute").unwrap().1;
    assert_eq!(before.get("fromMail"), None, "not woken yet: {before}");

    window.arrives(KEY);
    n.tick();
    let pushed = lines.lock().unwrap().clone();
    assert_eq!(
        pushed,
        [
            json!({"jsonrpc": "2.0", "method": "notifications/claude/channel", "params": {"content": format!("New mail: {KEY}"), "meta": {"key": KEY}}})
        ]
    );
    assert!(notify::woken(&tools.watch));
    // The window's feed gave nothing more (as for an account kept from agents): nothing pushed.
    n.tick();
    assert_eq!(lines.lock().unwrap().len(), 1);
    // Woken by mail: what it asks to run says so, for the window to ask every time.
    tools.run("execute_command", &json!({"command": "mail.flag"})).unwrap();
    tools.run("propose_command", &json!({"command": "mail.flag"})).unwrap();
    let asked = window.asked();
    let changes: Vec<&Value> = asked.iter().filter(|(m, _)| m.starts_with("engine.")).map(|(_, p)| p).collect();
    assert_eq!(changes.len(), 3);
    assert!(changes[1..].iter().all(|p| p["fromMail"] == true), "{changes:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_subscribed_client_is_told_new_mail_came_and_reads_its_keys() {
    let (root, files) = sample("notify-subscribed");
    settings(&root, json!({"agents": true}));
    let window = FakeWindowFeed::open(&root);
    let tools = MailTools::new(root.clone(), files);
    let watch = tools.watch.clone();
    let mut server = Server::new(INFO, tools);
    let mut ask = |method: &str, params: Value| -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        serde_json::from_str(&server.handle_line(&line).unwrap_or_default()).unwrap()
    };
    let init = ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}}));
    assert_eq!(init["result"]["capabilities"]["resources"]["subscribe"], true, "{init}");
    assert!(init["result"]["capabilities"].get("experimental").is_none(), "no channel without --channel");
    // Only new mail changes of what's served.
    let message = ask("resources/subscribe", json!({"uri": "mailcraft://message/x"}));
    assert!(message.get("error").is_some(), "{message}");
    assert_eq!(ask("resources/subscribe", json!({"uri": "mailcraft://mail/arrivals"}))["result"], json!({}));

    let (mut n, lines) = notifier(&root, &watch);
    n.tick();
    window.arrives(KEY);
    n.tick();
    let told = lines.lock().unwrap().clone();
    assert_eq!(told, [json!({"jsonrpc": "2.0", "method": "notifications/resources/updated", "params": {"uri": "mailcraft://mail/arrivals"}})]);
    assert!(!notify::woken(&watch), "told only that something came");
    // Read: the key, from where the feed stood before it came.
    let read = ask("resources/read", json!({"uri": "mailcraft://mail/arrivals"}));
    let v: Value = serde_json::from_str(read["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(v["keys"], json!([KEY]), "{read}");
    assert!(notify::woken(&watch));
    // Unsubscribed: not asked again.
    assert_eq!(ask("resources/unsubscribe", json!({"uri": "mailcraft://mail/arrivals"}))["result"], json!({}));
    let asked = window.asked().len();
    window.arrives("sample:1:100:INBOX");
    n.tick();
    assert_eq!((window.asked().len(), lines.lock().unwrap().len()), (asked, 1));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn with_the_channel_on_it_is_said_at_initialize() {
    let (root, files) = sample("notify-capability");
    let tools = MailTools::new(root.clone(), files);
    notify::lock(&tools.watch).channel = true;
    let mut server = Server::new(INFO, tools);
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}}});
    let reply: Value = serde_json::from_str(&server.handle_line(&init.to_string()).unwrap()).unwrap();
    assert_eq!(reply["result"]["capabilities"]["experimental"], json!({"claude/channel": {}}), "{reply}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn wait_for_mail_waits_for_new_mail_and_wakes_the_client() {
    let (root, files) = sample("notify-wait");
    settings(&root, json!({"agents": true}));
    let window = FakeWindowFeed::open(&root);
    let mut tools = MailTools::new(root.clone(), files);
    let now = tools.wait_for_mail(&json!({})).unwrap();
    assert_eq!((now["keys"].clone(), now["live"].clone()), (json!([]), json!(true)), "{now}");
    assert!(!notify::woken(&tools.watch));
    let news = window.news.clone();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        news.lock().unwrap().push(KEY.into());
    });
    let t = std::time::Instant::now();
    let came = tools.wait_for_mail(&json!({"cursor": now["cursor"], "waitMs": 20_000})).unwrap();
    later.join().unwrap();
    assert_eq!(came["keys"], json!([KEY]), "{came}");
    assert!(t.elapsed() >= Duration::from_secs(1) && t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert!(notify::woken(&tools.watch));
    // Listed read-only, with what it answers; its answer is structured.
    let listed = tools.list();
    let def = listed.iter().find(|t| t["name"] == notify::WAIT).unwrap();
    assert_eq!(def["annotations"]["readOnlyHint"], true);
    let result = tools.call(notify::WAIT, &json!({"cursor": came["cursor"]}));
    craft_mcp_server::check_output(&listed, notify::WAIT, &result).unwrap_or_else(|e| panic!("{e}: {result}"));
    // A cursor of a MailCraft since closed: said at once, not waited past, so the client knows to
    // look with `since`.
    let t = std::time::Instant::now();
    let reset = tools.wait_for_mail(&json!({"cursor": "8.3", "waitMs": 20_000})).unwrap();
    assert_eq!(reset["reset"], true, "{reset}");
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    // Cancelled, it stops.
    tools.cancelled.store(true, Ordering::Release);
    let t = std::time::Instant::now();
    let stopped = tools.wait_for_mail(&json!({"cursor": came["cursor"], "waitMs": 20_000}));
    assert!(stopped.as_ref().is_err() || stopped.as_ref().is_ok_and(|v| v["keys"] == json!([])), "{stopped:?}");
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    let _ = std::fs::remove_dir_all(&root);
}

/// MailCraft closed: no feed runs, so the wait answers at once with what the Inboxes hold since a
/// time, of the accounts agents read alone.
#[test]
fn with_mailcraft_closed_wait_for_mail_answers_at_once_and_keeps_kept_accounts() {
    let (root, files) = sample("notify-closed");
    settings(&root, json!({"agents": true, "agentsHidden": ["sample"]}));
    let mut tools = MailTools::new(root.clone(), files.clone());
    let t = std::time::Instant::now();
    let kept = tools.wait_for_mail(&json!({"since": 0, "waitMs": 20_000})).unwrap();
    assert_eq!((kept["keys"].clone(), kept["live"].clone()), (json!([]), json!(false)), "{kept}");
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert!(!notify::woken(&tools.watch), "no key given");
    settings(&root, json!({"agents": true}));
    let mut tools = MailTools::new(root.clone(), files);
    let found = tools.wait_for_mail(&json!({"since": 0, "waitMs": 20_000})).unwrap();
    assert!(notify::gives_keys(&found), "{found}");
    assert!(found["keys"].as_array().unwrap().iter().all(|k| k.as_str().is_some_and(|k| k.starts_with("sample:"))));
    assert!(notify::woken(&tools.watch));
    let _ = std::fs::remove_dir_all(&root);
}

/// Design G, slice G6b: what came of a proposal this connection made is pushed over the channel,
/// by its id and state alone, once the person answered; then it's asked after no more.
#[test]
fn a_proposals_answer_is_pushed_over_the_channel() {
    let (root, files) = sample("notify-proposal-channel");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let window = FakeWindowFeed::open(&root);
    let mut tools = MailTools::new(root.clone(), files);
    let (mut n, lines) = notifier(&root, &tools.watch);
    // Without the channel, nor a subscription, a proposal made isn't asked after.
    tools.run("propose_command", &json!({"command": "mail.flag"})).unwrap();
    n.tick();
    assert_eq!(window.proposal_reads(), 0);
    notify::lock(&tools.watch).channel = true;
    tools.run("propose_command", &json!({"command": "mail.flag"})).unwrap();
    n.tick();
    assert_eq!((window.proposal_reads(), lines.lock().unwrap().len()), (1, 0), "waiting: nothing told");
    window.decides("denied");
    n.tick();
    let pushed = lines.lock().unwrap().clone();
    let want = json!({"jsonrpc": "2.0", "method": "notifications/claude/channel",
        "params": {"content": "Proposal p9-1: denied", "meta": {"proposal": "p9-1", "state": "denied"}}});
    assert_eq!(pushed, [want]);
    n.tick();
    assert_eq!((window.proposal_reads(), lines.lock().unwrap().len()), (2, 1), "decided: asked after no more");
    assert!(!notify::woken(&tools.watch), "a proposal's answer isn't new mail");
    let _ = std::fs::remove_dir_all(&root);
}

/// A client subscribed to a proposal is told it changed once it's decided, and reads it; one gone
/// with its window is told of too.
#[test]
fn a_subscribed_proposal_is_told_of_once_decided() {
    let (root, files) = sample("notify-proposal-subscribed");
    settings(&root, json!({"agents": true, "agentsRun": true}));
    let window = FakeWindowFeed::open(&root);
    let tools = MailTools::new(root.clone(), files);
    let watch = tools.watch.clone();
    let mut server = Server::new(INFO, tools);
    let mut ask = |method: &str, params: Value| -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        serde_json::from_str(&server.handle_line(&line).unwrap_or_default()).unwrap()
    };
    for junk in ["mailcraft://proposal/p9;1", "mailcraft://proposal/", "mailcraft://thread/x"] {
        assert!(ask("resources/subscribe", json!({"uri": junk})).get("error").is_some(), "{junk}");
    }
    assert_eq!(ask("resources/subscribe", json!({"uri": "mailcraft://proposal/p9-1"}))["result"], json!({}));
    let (mut n, lines) = notifier(&root, &watch);
    n.tick();
    assert!(lines.lock().unwrap().is_empty());
    window.decides("ran");
    n.tick();
    let told = lines.lock().unwrap().clone();
    assert_eq!(told, [json!({"jsonrpc": "2.0", "method": "notifications/resources/updated", "params": {"uri": "mailcraft://proposal/p9-1"}})]);
    let read = ask("resources/read", json!({"uri": "mailcraft://proposal/p9-1"}));
    assert!(read["result"]["contents"][0]["text"].as_str().unwrap().contains("\"ran\""), "{read}");
    // Subscribed again, and MailCraft closes: the proposal went with its window.
    assert_eq!(ask("resources/subscribe", json!({"uri": "mailcraft://proposal/p9-2"}))["result"], json!({}));
    craft_control::agents::remove_connection(&root, std::process::id());
    n.tick();
    assert_eq!(lines.lock().unwrap().last().unwrap()["params"]["uri"], "mailcraft://proposal/p9-2");
    // Unsubscribed, one this connection didn't make is let go of. At most so many followed at once.
    assert_eq!(ask("resources/subscribe", json!({"uri": "mailcraft://proposal/p9-3"}))["result"], json!({}));
    assert_eq!(ask("resources/unsubscribe", json!({"uri": "mailcraft://proposal/p9-3"}))["result"], json!({}));
    assert!(notify::lock(&watch).proposals.is_empty());
    let refused = (0..40)
        .map(|i| ask("resources/subscribe", json!({"uri": format!("mailcraft://proposal/p{i}-1")})))
        .filter(|r| r.get("error").is_some())
        .count();
    assert_eq!(refused, 40 - 32);
    let _ = std::fs::remove_dir_all(&root);
}

/// Without the channel, a proposal this connection makes is told of to nobody: it isn't kept, so
/// the proposals it made don't fill the most followed and keep it from subscribing to another.
#[test]
fn without_the_channel_proposals_made_dont_fill_what_is_followed() {
    let watch = notify::Shared::default();
    for i in 1..=40 {
        notify::proposed(&watch, &json!({"proposal": format!("p9-{i}"), "state": "waiting"}));
    }
    assert!(notify::lock(&watch).proposals.is_empty(), "{:?}", notify::lock(&watch).proposals);
    assert_eq!(notify::subscribe(&watch, "mailcraft://proposal/p8-1", true), Ok(()));
    // With the channel on, it is followed.
    notify::lock(&watch).channel = true;
    notify::proposed(&watch, &json!({"proposal": "p9-41", "state": "waiting"}));
    assert_eq!(notify::lock(&watch).proposals.len(), 2);
}

/// MailCraft closed since this connection last read `mailcraft://mail/arrivals`: a read finds
/// what came since then, and the next what came since that read, not the same keys again.
#[test]
fn with_mailcraft_closed_new_mail_read_twice_isnt_given_twice() {
    let (root, files) = sample("notify-closed-twice");
    settings(&root, json!({"agents": true}));
    let tools = MailTools::new(root.clone(), files);
    // Last read while a MailCraft, since closed, ran: before any of the sample's mail came.
    notify::lock(&tools.watch).read_to = Some(("9.0".into(), 0));
    let mut server = Server::new(INFO, tools);
    let mut read = || -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": {"uri": "mailcraft://mail/arrivals"}}).to_string();
        let reply: Value = serde_json::from_str(&server.handle_line(&line).unwrap_or_default()).unwrap();
        serde_json::from_str(reply["result"]["contents"][0]["text"].as_str().unwrap_or_else(|| panic!("{reply}"))).unwrap()
    };
    let first = read();
    assert!(notify::gives_keys(&first) && first["live"] == false, "{first}");
    let again = read();
    assert_eq!(again["keys"], json!([]), "{again}");
    let _ = std::fs::remove_dir_all(&root);
}
