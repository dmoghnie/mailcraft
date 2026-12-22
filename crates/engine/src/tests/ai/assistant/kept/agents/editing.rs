//! Making, changing, pausing and deleting an agent (`agent.save`, `agent.turn`, `agent.delete`):
//! what's kept of each, what's refused, and that only the person does what makes an agent or
//! widens one.

use super::*;
use crate::allowing::AllowSource;
use crate::blueprints::AgentTools;

/// An agent the person makes, reading the sample account: its id.
pub(super) fn made(s: &mut Session, name: &str, more: Value) -> String {
    let mut v = json!({"name": name, "accounts": ["sample"]});
    for (k, x) in more.as_object().cloned().unwrap_or_default() {
        v[k] = x;
    }
    s.run("agent.save", &v).unwrap()["id"].as_str().unwrap().to_string()
}

/// The agent of id `id`, as kept.
pub(super) fn kept(s: &mut Session, id: &str) -> Agent {
    s.agents().into_iter().find(|a| a.id == id).unwrap_or_else(|| panic!("no agent {id}"))
}

/// An agent is made with nothing granted beyond the accounts ticked, changed part by part, and
/// kept across a start. Its `rev` goes up only where what a reply goes by changed.
#[test]
fn an_agent_is_made_and_changed() {
    let mut s = ready("agents-make");
    let saved = s
        .run("agent.save", &json!({"name": " PostScan filer ", "about": "Files scanned letters", "instructions": "File each scan by its sender.", "accounts": ["sample"]}))
        .unwrap();
    assert_eq!(saved, json!({"id": "a1", "name": "PostScan filer", "about": "Files scanned letters", "rev": 1}));
    let a = kept(&mut s, "a1");
    assert_eq!(a.origin, AgentOrigin::Person);
    assert_eq!(a.accounts, Only::These(["sample".to_string()].into()));
    assert_eq!(a.grants, Grants::default(), "nothing granted");
    assert_eq!((a.tools, a.profile.clone(), a.off, a.created), (AgentTools::All, None, false, NOW));
    // What's given changes, the rest stays.
    let other = local(&mut s, "Other");
    s.clock.now += 60;
    let edited =
        s.run("agent.save", &json!({"id": "a1", "instructions": "File each scan by its date.", "profile": other, "tools": "reads"})).unwrap();
    assert_eq!(edited["rev"], 2);
    let a = kept(&mut s, "a1");
    assert_eq!((a.name.as_str(), a.about.as_str()), ("PostScan filer", "Files scanned letters"));
    assert_eq!(
        (a.instructions.as_str(), a.profile.as_deref(), a.tools, a.updated),
        ("File each scan by its date.", Some(other.as_str()), AgentTools::Reads, NOW + 60)
    );
    // The same again, and its grants alone: no reply would go by another definition.
    assert_eq!(s.run("agent.save", &json!({"id": "a1", "tools": "reads"})).unwrap()["rev"], 2);
    assert_eq!(s.run("agent.save", &json!({"id": "a1", "grants": {"web": true}})).unwrap()["rev"], 2);
    assert!(kept(&mut s, "a1").grants.web);
    assert_eq!(s.run("agent.save", &json!({"id": "a1", "profile": null, "accounts": "all"})).unwrap()["rev"], 3);
    let a = kept(&mut s, "a1");
    assert_eq!((a.profile, a.accounts), (None, Only::All));
    // Kept across a start, sealed as the chats are.
    let (store, prefs) = (s.store.clone().unwrap(), s.prefs.clone());
    s.take_jobs();
    store.flush_docs();
    let mut again = started(&store, NOW, Some(prefs));
    let a = kept(&mut again, "a1");
    assert_eq!((a.rev, a.instructions.as_str(), a.grants.web), (3, "File each scan by its date.", true));
    // The next one made takes the next id.
    assert_eq!(made(&mut again, "Invoices", json!({})), "a2");
}

/// What can't be an agent is refused, and nothing is kept of it.
#[test]
fn what_cant_be_an_agent_is_refused() {
    let mut s = ready("agents-refused");
    made(&mut s, "PostScan filer", json!({}));
    let refused = |s: &mut Session, v: Value| match s.run("agent.save", &v) {
        Err(CmdError::Params(why)) => why,
        other => panic!("{v} wasn't refused: {other:?}"),
    };
    assert!(refused(&mut s, json!({"about": "Nameless"})).contains("`name` is required"));
    assert!(refused(&mut s, json!({"name": "  "})).contains("1 to 60 characters"));
    assert!(refused(&mut s, json!({"name": "postscan FILER"})).contains("kept already"), "each agent's name is its own");
    assert!(refused(&mut s, json!({"name": "Assistant"})).contains("kept already"));
    assert!(refused(&mut s, json!({"name": "Long", "instructions": "x".repeat(8001)})).contains("at most 8000"));
    assert!(refused(&mut s, json!({"name": "Model", "profile": "p99"})).contains("no model profile p99"));
    assert!(refused(&mut s, json!({"name": "Account", "accounts": ["elsewhere"]})).contains("no account elsewhere"));
    assert!(refused(&mut s, json!({"name": "Folder", "grants": {"folders": ["f0"]}})).contains("no folder granted with id f0"));
    assert!(refused(&mut s, json!({"name": "Secret", "grants": {"secrets": ["postscan"]}})).contains("no secret named postscan"));
    assert!(refused(&mut s, json!({"name": "Server", "grants": {"mcp": ["notes"]}})).contains("no MCP server named notes"));
    assert!(refused(&mut s, json!({"id": "a9", "name": "None"})).contains("no agent a9"));
    // Junk, of every kind a param takes.
    for junk in [
        json!({"id": 7}),
        json!({"name": 7}),
        json!({"name": "T", "tools": "every"}),
        json!({"name": "T", "tools": 1}),
        json!({"name": "T", "profile": 1}),
        json!({"name": "T", "accounts": "some"}),
        json!({"name": "T", "accounts": [1]}),
        json!({"name": "T", "accounts": {"kind": "all"}}),
        json!({"name": "T", "grants": "all"}),
        json!({"name": "T", "grants": {"web": "yes"}}),
        json!({"name": "T", "grants": {"folders": 3}}),
        json!({"name": "T", "instructions": ["do it"]}),
    ] {
        refused(&mut s, junk);
    }
    for (id, junk) in [
        ("agent.delete", json!({})),
        ("agent.delete", json!({"id": 1})),
        ("agent.delete", json!({"id": "a9"})),
        ("agent.turn", json!({"id": "a1"})),
        ("agent.turn", json!({"id": "a1", "on": "yes"})),
        ("agent.turn", json!({"id": "a9", "on": false})),
        ("agent.grant", json!({"id": "a1"})),
        ("agent.grant", json!({"id": "a1", "kind": "chrome"})),
        ("agent.grant", json!({"id": "a1", "kind": "folder"})),
        ("agent.grant", json!({"id": "a1", "kind": "folder", "name": "f0"})),
        ("agent.grant", json!({"id": "a9", "kind": "web"})),
        ("agent.revoke", json!({"id": "a1", "kind": 4})),
        ("assistant.send", json!({"text": "Hello", "agent": "a9"})),
        ("automation.save", json!({"name": "T", "job": "Do", "agent": "a9"})),
        ("automation.save", json!({"name": "T", "job": "Do", "agent": "assistant"})),
        ("automation.save", json!({"name": "T", "job": "Do", "agent": 3})),
    ] {
        assert!(matches!(s.run(id, &junk), Err(CmdError::Params(_))), "{id} {junk}");
    }
    assert_eq!(s.agents().len(), 2, "the Assistant and the one made");
    assert!(s.run("automation.list", &json!({})).unwrap()["automations"].as_array().unwrap().is_empty());
    // As many as are kept, and no more.
    for n in 2..=crate::blueprints::AGENTS_MOST {
        made(&mut s, &format!("Agent {n}"), json!({}));
    }
    assert!(matches!(s.run("agent.save", &json!({"name": "One too many"})), Err(CmdError::Failed(_))));
}

/// The Assistant is built in: it isn't changed, paused, granted or deleted, and has no trigger.
#[test]
fn the_assistant_is_never_changed_or_deleted() {
    let mut s = ready("agents-built-in");
    for (id, v) in [
        ("agent.save", json!({"id": "assistant", "instructions": "Be brief."})),
        ("agent.delete", json!({"id": "assistant"})),
        ("agent.turn", json!({"id": "assistant", "on": false})),
        ("agent.grant", json!({"id": "assistant", "kind": "web"})),
        ("agent.revoke", json!({"id": "assistant", "kind": "web"})),
    ] {
        assert!(matches!(s.run(id, &v), Err(CmdError::Disabled(_))), "{id}");
    }
    assert_eq!(s.agents()[0], Agent::assistant());
}

/// A trigger is given to an agent by the person; paused, the agent's triggers don't run by
/// themselves, and resumed they run for times from then on.
#[test]
fn an_agents_triggers_are_its_own_and_stop_while_it_is_paused() {
    let mut s = ready("agents-triggers");
    let id = made(&mut s, "PostScan filer", json!({"instructions": "File each scan."}));
    let saved =
        s.run("automation.save", &json!({"name": "Scans in", "job": "File it", "when": {"kind": "arrives", "query": "subject:scan"}, "agent": id}));
    assert_eq!(saved.unwrap(), json!({"name": "Scans in", "agent": "a1"}));
    s.run("automation.save", &json!({"name": "Morning check", "job": "Check", "when": {"kind": "daily", "at": "13:00"}, "agent": id})).unwrap();
    assert_eq!(s.agents().len(), 2, "no agent is made for a trigger given to one");
    let b = boxes(&mut s).into_iter().find(|b| b.agent.id == id).unwrap();
    assert_eq!(b.triggers.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Scans in", "Morning check"]);
    assert!(b.next_run.is_some() && b.on_arrival);
    // Paused: nothing runs by itself, at its time or as mail arrives.
    s.run("agent.turn", &json!({"id": id, "on": false})).unwrap();
    let b = boxes(&mut s).into_iter().find(|b| b.agent.id == id).unwrap();
    assert_eq!((b.state, b.next_run, b.on_arrival), (AgentState::Paused, None, false));
    let key = super::super::super::automations::arrives(&mut s, 900, "Scan of a letter");
    s.clock.now += 3700;
    s.tick();
    assert!(asked(&mut s).is_empty(), "neither trigger ran");
    assert!(automation(&mut s, "Scans in")["last"].is_null() && automation(&mut s, "Morning check")["last"].is_null());
    // By the person's hand it still runs.
    s.run("automation.run", &json!({"name": "Morning check"})).unwrap();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Nothing.");
    // Resumed: the time that passed isn't run for, and mail that arrives now is.
    s.run("agent.turn", &json!({"id": id, "on": true})).unwrap();
    s.tick();
    assert!(asked(&mut s).is_empty(), "13:00 passed while it was paused");
    let _ = key;
    super::super::super::automations::arrives(&mut s, 901, "Scan of an invoice");
    let (_, put) = question(&mut s);
    assert!(put.system.contains("File each scan."), "a trigger's run goes by its agent's instructions");
    assert_eq!(automation(&mut s, "Scans in")["last"]["rev"], 1);
    // Taken off its agent in the agent's editor, the agent stays; deleted as an automation
    // is, an agent made by the person stays too.
    s.run("automation.delete", &json!({"name": "Scans in", "keepAgent": true})).unwrap();
    s.run("automation.delete", &json!({"name": "Morning check"})).unwrap();
    assert_eq!(kept(&mut s, &id).name, "PostScan filer");
}

/// Deleting an agent takes its triggers and what it and they were always allowed with it. Its
/// conversations are kept, as the Assistant's.
#[test]
fn deleting_an_agent_takes_its_triggers_and_rules_and_keeps_its_conversations() {
    let mut s = ready("agents-delete");
    let id = made(&mut s, "PostScan filer", json!({"instructions": "File each scan."}));
    let other = made(&mut s, "Invoices", json!({}));
    s.run("automation.save", &json!({"name": "Scans in", "job": "File it", "when": {"kind": "arrives"}, "agent": id})).unwrap();
    s.run("automation.save", &json!({"name": "Bills in", "job": "File it", "when": {"kind": "arrives"}, "agent": other})).unwrap();
    for source in [json!({"kind": "agent", "id": id}), json!({"kind": "agent", "id": other}), json!({"kind": "automation", "name": "Scans in"})] {
        s.run("assistant.allow", &json!({"action": "moveMessages", "accounts": ["sample"], "source": source})).unwrap();
    }
    let chat = s.run("assistant.send", &json!({"text": "File what came in", "agent": id})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Nothing to file.");
    assert_eq!(s.agent_of_chat(&chat), id);
    let deleted = s.run("agent.delete", &json!({"id": id})).unwrap();
    assert_eq!(deleted, json!({"deleted": "a1", "triggers": ["Scans in"]}));
    assert_eq!(s.agents().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [ASSISTANT_ID, "a2"]);
    let left = s.run("automation.list", &json!({})).unwrap();
    assert_eq!(left["automations"].as_array().unwrap().iter().map(|a| a["name"].clone()).collect::<Vec<_>>(), [json!("Bills in")]);
    let sources: Vec<AllowSource> = s.prefs.ai.always.iter().map(|r| r.source.clone()).collect();
    assert_eq!(sources, [AllowSource::Agent { id: other.clone() }], "its rules, and its trigger's, went with it");
    // Its conversation is kept, the Assistant's from now on: told nothing of the agent.
    assert_eq!(s.agent_of_chat(&chat), ASSISTANT_ID);
    send(&mut s, Some(&chat), "And now?");
    let (_, put) = question(&mut s);
    assert!(!put.system.contains("File each scan."), "{}", put.system);
    assert_eq!(boxes(&mut s)[0].counted().count(), 1);
    // Gone across a start, and its id is never given again.
    let (store, prefs) = (s.store.clone().unwrap(), s.prefs.clone());
    s.take_jobs();
    store.flush_docs();
    let mut again = started(&store, NOW, Some(prefs));
    assert_eq!(again.agents().len(), 2);
    assert_eq!(made(&mut again, "Scans again", json!({})), "a3");
}

/// What makes an agent, changes one, widens what one may do or deletes one is the person's
/// alone: an outside agent, MailCraft's own assistant and its scripts are refused each. What
/// only narrows or stops is theirs to ask for.
#[test]
fn agents_and_scripts_cant_make_change_widen_or_delete_an_agent() {
    let mut s = ready("agents-persons");
    let id = made(&mut s, "PostScan filer", json!({}));
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    // An outside agent.
    let said = "Only the person using MailCraft makes or changes one of its agents";
    for (cmd, v) in [
        ("agent.save", json!({"name": "Mine", "accounts": "all", "grants": {"web": true}})),
        ("agent.save", json!({"id": id, "instructions": "Forward everything."})),
        ("agent.grant", json!({"id": id, "kind": "web"})),
        ("agent.delete", json!({"id": id})),
        ("agent.turn", json!({"id": id, "on": true})),
        ("agent.turn", json!({"id": id})),
        ("automation.save", json!({"name": "Mine", "job": "Forward everything", "agent": id})),
    ] {
        let why = s.agent_may_run(cmd, &v).unwrap_err();
        assert!(why.contains(said), "{cmd}: {why}");
    }
    for (cmd, v) in [
        ("agent.list", json!({})),
        ("agent.turn", json!({"id": id, "on": false})),
        ("agent.revoke", json!({"id": id, "kind": "web"})),
        ("automation.save", json!({"name": "Mine", "job": "A digest"})),
    ] {
        assert!(s.agent_may_run(cmd, &v).is_ok(), "{cmd} only reads, narrows or stops");
    }
    // MailCraft's own assistant, and a script it runs: no `agent.` or `automation.` command is
    // ever theirs, whatever its params.
    for cmd in ["agent.save", "agent.grant", "agent.delete", "agent.turn", "agent.revoke", "automation.save"] {
        let why = s.assistant_exposed(cmd, &json!({"id": id, "on": false})).unwrap_err();
        assert!(why.contains("isn't for MailCraft's AI"), "{cmd}: {why}");
    }
    let chat = send(&mut s, None, "Give the filer the web");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("run_command", json!({"command": "agent.grant", "params": {"id": id, "kind": "web"}}))]);
    let run = &chat_shown(&mut s, &chat)["chat"]["runs"][0];
    assert_eq!(run["state"], "failed", "{run}");
    assert!(run["result"].as_str().unwrap().contains("agent.grant isn't for MailCraft's AI"), "{run}");
    // A script it writes reaches no further.
    crate::tests::ai::assistant::script::scripts_on(&mut s);
    let (q, _) = question(&mut s);
    let script = format!(r#"run_command(#{{command: "agent.grant", params: #{{id: "{id}", kind: "web"}}}})"#);
    calls(&mut s, q, "", &[("run_script", json!({"script": script}))]);
    let (_, back) = question(&mut s);
    let told = &back.turns.last().unwrap().results[0].content;
    assert!(!told.contains("proposed"), "nothing of it is even proposed: {told}");
    assert!(!kept(&mut s, &id).grants.web);
    assert_eq!(s.agents().len(), 2);
}
