//! A kept script's calls to the agents' store (`agents(method, args)`): each queued for the
//! window, the script waiting for its answer and going on with it; refused plainly where there's
//! no store, for a script of the model's own, and with a session or credential of the script's;
//! a call still queued let go once its chat stopped.

use super::*;
use crate::ScriptStoreCall;

/// A kept script that publishes on a channel, and offers, claims and finishes a task.
const BOARD: &str = r#"agents("channelCreate", #{channel: "news"});
let sent = agents("channelPublish", #{channel: "news", requestId: "r1", body: params.about});
let offered = agents("taskOffer", #{title: "Tidy the inbox"});
agents("taskClaim", #{task: offered.task});
agents("taskFinish", #{task: offered.task, outcome: "done", result: "Tidied"});
`message ${sent.message}, task ${offered.task}`"#;

fn run_of(s: &mut Session, id: &str, tool: &str) -> Vec<Value> {
    chat(s, id)["chat"]["runs"].as_array().unwrap().iter().filter(|r| r["tool"] == tool).cloned().collect()
}

/// A session whose model may run scripts, the kept script `board` saved, and the store answered
/// by a window when `store`; the model has called `board`: the chat's id.
fn called_board(name: &str, store: bool) -> (Session, String) {
    let mut s = ready(name);
    scripts_on(&mut s);
    s.set_agent_store(store);
    save(&mut s, "board", BOARD).unwrap();
    let id = send(&mut s, None, "Tell the team and tidy up");
    let (q, asked) = question(&mut s);
    let told = asked.tools.iter().find(|t| t.name == "run_script").unwrap().description.contains("agents(method");
    assert_eq!(told, store, "the model is told of agents() only where a window answers it");
    calls(&mut s, q, "", &[("board", json!({"about": "Inbox tidied today"}))]);
    (s, id)
}

/// The one call queued for the window.
fn one_call(s: &mut Session) -> ScriptStoreCall {
    let mut queued = s.take_script_store_calls();
    assert_eq!(queued.len(), 1, "{queued:?}");
    queued.remove(0)
}

/// Each call waits for the window, the script going on with what it answered; its card shows each
/// call, and the model gets what the script came to.
#[test]
fn a_kept_scripts_store_calls_wait_for_the_window_and_go_on() {
    let (mut s, id) = called_board("script-store", true);
    assert!(questions(&mut s).is_empty(), "the chat waits for the store");
    let answers = [
        ("agents.channelCreate", json!({"channel": "news"}), json!({"channel": "news", "id": 3, "created": true})),
        ("agents.channelPublish", json!({"channel": "news", "requestId": "r1", "body": "Inbox tidied today"}), json!({"message": 11, "position": 1})),
        ("agents.taskOffer", json!({"title": "Tidy the inbox"}), json!({"task": 7})),
        ("agents.taskClaim", json!({"task": 7}), json!({"claimed": true, "task": 7})),
        ("agents.taskFinish", json!({"task": 7, "outcome": "done", "result": "Tidied"}), json!({"state": "done"})),
    ];
    for (method, args, answer) in answers {
        let call = one_call(&mut s);
        assert_eq!((call.script.as_str(), call.method.as_str(), &call.args), ("board", method, &args));
        assert!(s.script_store_waits(call.id));
        assert!(questions(&mut s).is_empty(), "nothing asked of the model meanwhile");
        s.script_store_came(call.id, Ok(answer));
        assert!(!s.script_store_waits(call.id));
    }
    assert!(s.take_script_store_calls().is_empty());
    let (_, back) = question(&mut s);
    let r = &results(&back)[0];
    assert!(!r.error && r.content.contains("message 11, task 7"), "{}", r.content);
    let runs = run_of(&mut s, &id, "agents");
    assert_eq!(runs.len(), 5);
    assert!(runs.iter().all(|r| r["state"] == "ran"), "{runs:?}");
    assert_eq!(runs[1]["what"], "Agents' store: channelPublish");
}

/// A change the person didn't allow fails the call, as an error the script can catch.
#[test]
fn a_store_call_the_window_refused_is_an_error_the_script_catches() {
    let mut s = ready("script-store-refused");
    scripts_on(&mut s);
    s.set_agent_store(true);
    let code = r#"let said = "offered"; try { agents("taskOffer", #{title: "Tidy"}); } catch (e) { said = `refused: ${e}`; } said"#;
    save(&mut s, "offer", code).unwrap();
    send(&mut s, None, "Offer it");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("offer", json!({}))]);
    let call = one_call(&mut s);
    s.script_store_came(call.id, Err("the user didn't allow `agents.taskOffer`".into()));
    let (_, back) = question(&mut s);
    let r = &results(&back)[0].content;
    assert!(r.contains("refused: the agents' store didn't do it: the user didn't allow"), "{r}");
}

/// Where no window answers (the browser build, the phones), a call fails at once, plainly.
#[test]
fn without_a_store_a_call_fails_plainly() {
    let (mut s, id) = called_board("script-store-none", false);
    assert!(s.take_script_store_calls().is_empty());
    let (_, back) = question(&mut s);
    let r = &results(&back)[0];
    assert!(r.error && r.content.contains("there is no agents' store here"), "{}", r.content);
    assert_eq!(run_of(&mut s, &id, "agents")[0]["state"], "failed");
}

/// A script of the model's own, a call naming a session or credential, and a method scripts
/// don't call are each refused, nothing queued.
#[test]
fn store_calls_a_script_may_not_make_are_refused() {
    let mut s = ready("script-store-refusals");
    scripts_on(&mut s);
    s.set_agent_store(true);
    send(&mut s, None, "Publish it");
    let cases = [
        (r#"agents("channelPublish", #{channel: "news", requestId: "r", body: "b"})"#, "only a kept script"),
        (r#"agents("sessionCreate", #{agent: "x"})"#, "no method sessionCreate"),
        (r#"agents("sqlExecute", #{sql: "DROP TABLE t"})"#, "no method sqlExecute"),
    ];
    let mut q = question(&mut s).0;
    for (code, said) in cases {
        calls(&mut s, q, "", &[("run_script", json!({"script": code}))]);
        let (next, back) = question(&mut s);
        let r = &results(&back)[0];
        assert!(r.error && r.content.contains(said), "{code}: {}", r.content);
        q = next;
    }
    save(&mut s, "forged", r#"agents("tasks", #{limit: 5, session: 1, credential: "x"})"#).unwrap();
    calls(&mut s, q, "", &[("forged", json!({}))]);
    let (_, back) = question(&mut s);
    let r = &results(&back)[0];
    assert!(r.error && r.content.contains("leave out session and credential"), "{}", r.content);
    assert!(s.take_script_store_calls().is_empty());
}

/// A chat stopped while its script waits lets the call go: still queued, it's taken back; taken,
/// the window is told no one waits for it, and its answer is let go.
#[test]
fn a_stopped_chat_lets_its_store_call_go() {
    let (mut s, id) = called_board("script-store-stopped", true);
    s.run("assistant.stop", &json!({"chat": id})).unwrap();
    assert!(s.take_script_store_calls().is_empty(), "taken back before the window took it");
    assert_eq!(run_of(&mut s, &id, "agents")[0]["result"], "stopped before the agents' store answered");

    let (mut s, id) = called_board("script-store-stopped-taken", true);
    let call = one_call(&mut s);
    s.run("assistant.stop", &json!({"chat": id})).unwrap();
    assert!(!s.script_store_waits(call.id));
    s.script_store_came(call.id, Ok(json!({"created": true})));
    assert!(s.take_script_store_calls().is_empty() && questions(&mut s).is_empty(), "nothing goes on");
}

/// An outside agent's script run on its own (`script.run`) doesn't reach the store.
#[test]
fn a_script_run_on_its_own_does_not_reach_the_store() {
    let mut s = ready("script-store-run");
    s.set_agent_store(true);
    let e = s.run("script.run", &json!({"code": r#"agents("tasks", #{limit: 5})"#})).unwrap_err().to_string();
    assert!(e.contains("doesn't reach the agents' store"), "{e}");
    assert!(s.take_script_store_calls().is_empty());
}

/// The time a store call waits for the person to allow a change isn't the script's: a script that
/// called `http()` first still finishes when the person answers after its HTTP time limit, and the
/// model isn't told it failed for a change that was stored.
#[test]
fn the_wait_for_a_store_change_does_not_count_against_the_http_time() {
    let mut s = ready("script-store-http-time");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s.set_agent_store(true);
    let code = r#"let r = http(#{url: "https://api.example/v1"}); let offered = agents("taskOffer", #{title: r.body}); `task ${offered.task}`"#;
    save(&mut s, "fetch_offer", code).unwrap();
    send(&mut s, None, "Offer what the service says");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("fetch_offer", json!({}))]);
    let http = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ScriptHttp { id, .. } } => Some(id),
            _ => None,
        })
        .expect("the script's request");
    let response = mailcraft_model::ScriptHttpResponse { status: 200, headers: Default::default(), body: "Call back".into(), file: None };
    s.apply(Event::Ai { done: AiDone::ScriptHttp { id: http, result: Ok(response) } });
    let call = one_call(&mut s);
    assert_eq!(call.args, json!({"title": "Call back"}));
    // The person takes three minutes to allow the offer; the window stores it.
    s.clock.now += 180;
    s.script_store_came(call.id, Ok(json!({"task": 7})));
    let (_, back) = question(&mut s);
    let r = &results(&back)[0];
    assert!(!r.error && r.content.contains("task 7"), "{}", r.content);
}

/// The id its call carries, which its agent session is kept under: the same through an edit, a
/// rename and a new session on the data folder; a script deleted is told to the window by it,
/// and one kept again under its name has another, never the deleted one's session.
#[test]
fn a_kept_scripts_own_id_lasts_and_its_deletion_is_told() {
    let (mut s, _) = called_board("script-store-id", true);
    let key = one_call(&mut s).key;
    let keys = s.kept_script_keys();
    assert!(keys.contains(&("board".to_string(), key.clone())), "{keys:?}");
    // MailCraft's own have their names' ids, the same at each start.
    assert!(keys.contains(&("tidy".to_string(), "named-tidy".to_string())), "{keys:?}");
    let edit = |s: &mut Session, was: &str, name: &str| {
        s.run(
            "script.save",
            &json!({"name": name, "was": was, "about": "Tells the team", "params": [{"name": "about", "about": "what"}], "code": BOARD}),
        )
        .unwrap();
    };
    edit(&mut s, "board", "board");
    edit(&mut s, "board", "news_board");
    let mut again = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    again.set_agent_store(true);
    assert!(again.kept_script_keys().contains(&("news_board".to_string(), key.clone())), "kept through edits, renames and restarts");
    assert!(again.take_scripts_gone().is_empty(), "nothing deleted yet");
    again.run("script.delete", &json!({"name": "news_board"})).unwrap();
    assert_eq!(again.take_scripts_gone(), vec![key.clone()]);
    save(&mut again, "news_board", BOARD).unwrap();
    let now = again.kept_script_keys();
    let new = now.iter().find(|(name, _)| name == "news_board").map(|(_, id)| id.clone());
    assert!(new.is_some_and(|id| id != key && id.starts_with("s-")), "{now:?}");
}

/// The id of the kept script named `name` in `s`.
fn key_of(s: &mut Session, name: &str) -> String {
    s.kept_script_keys().into_iter().find(|(n, _)| n == name).map(|(_, id)| id).unwrap()
}

/// Scripts that leave with a plugin turned off, or with an earlier revision of the person's own
/// library restored, are told to the window by their ids, as a deleted one is: their agent
/// sessions are forgotten, never left for another script to be given.
#[test]
fn scripts_gone_with_a_plugin_or_a_restored_revision_are_told() {
    let mut s = ready("script-store-gone-plugin");
    s.set_agent_store(true);
    let library = json!([{"name":"daily_report","about":"Report","code":"42"}]);
    let mut source = ready("script-store-gone-source");
    source.store.as_ref().unwrap().save_doc("ai-scripts.json", &library).unwrap();
    source.run("plugin.list", &json!({})).unwrap();
    let mut package = source.run("plugin.export", &json!({"id":"kept-scripts"})).unwrap();
    package["bundle"]["id"] = json!("pack-a");
    s.run("plugin.import", &package).unwrap();
    s.run("plugin.turn", &json!({"id":"pack-a","revision":1,"on":true})).unwrap();
    let theirs = key_of(&mut s, "daily_report");
    assert!(s.take_scripts_gone().is_empty(), "nothing gone as it's turned on");
    // A fresh session that never read its scripts: they're read before it's turned off.
    let mut s = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    s.set_agent_store(true);
    s.run("plugin.turn", &json!({"id":"pack-a","revision":1,"on":false})).unwrap();
    assert_eq!(s.take_scripts_gone(), vec![theirs]);
    // The person's own library, back to a revision before a script was kept.
    save(&mut s, "first", "1").unwrap();
    let revision = |s: &Session| s.store.as_ref().unwrap().plugin_state("kept-scripts").unwrap().unwrap().revision;
    let before = revision(&s);
    save(&mut s, "second", "2").unwrap();
    let second = key_of(&mut s, "second");
    s.take_scripts_gone();
    s.run("plugin.restore", &json!({"id":"kept-scripts","revision":revision(&s),"from":before})).unwrap();
    assert_eq!(s.take_scripts_gone(), vec![second]);
    assert!(s.kept_script_keys().iter().any(|(name, _)| name == "first"));
}
