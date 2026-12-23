//! The agent model (issue #236): each automation kept before there were agents is given one of
//! its name, every chat begun by hand is the Assistant's, and nothing behaves differently for
//! it; what's done when the agents' file is damaged, locked or lost, and when an older MailCraft
//! kept the data in between; whose instance a chat, a helper, a loop and a proposal are; the
//! `rev` a run and a reply went by; and what's the person's alone.

use std::sync::{Arc, Mutex};

use super::*;

mod editing;
mod grants;
mod instances;
mod proposing;
use crate::blueprints::{AGENTS_DOC, ASSISTANT_ID, Agent, AgentOrigin, Grants, Only};
use crate::chat_seal::{self, ChatKeychain};
use crate::{AgentBox, AgentState, CmdError};
use mailcraft_model::dates::Clock;
use mailcraft_model::loops::{CreatedBy, LoopItem};
use mailcraft_store::Store;

/// The automations' file an older MailCraft kept.
const OLD_AUTOMATIONS: &str = "ai-automations.json";
/// 08:00 on the day of [`NOW`], which is noon.
const EIGHT: i64 = NOW - 4 * 3600;

/// A keychain in memory.
#[derive(Default)]
struct Keychain(Mutex<Option<String>>);

impl ChatKeychain for Keychain {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, key: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(key.to_string());
        Ok(())
    }
}

/// A store holding what a MailCraft before agents kept: `chats` chats begun by hand, each in
/// its file and in the list, and three automations (one that ran once, in a chat of its own,
/// one turned off, one run as mail arrives). No file names an agent.
fn old_data(name: &str, chats: usize) -> Store {
    let s = sample_session(name);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut heads = Vec::new();
    for n in 1..=chats {
        let (id, at) = (format!("c{n}"), NOW - 86_400 - i64::try_from(n).unwrap());
        let chat = json!({"id": id, "title": format!("Chat {n}"), "created": at, "updated": at,
            "turns": [{"role": "user", "text": format!("Question {n}"), "at": at}, {"role": "assistant", "text": "Answered.", "at": at}]});
        std::fs::write(store.root().join(format!("assistant-{id}.json")), chat.to_string()).unwrap();
        heads.push(json!({"id": id, "title": format!("Chat {n}"), "created": at, "updated": at, "waitsOnYou": false}));
    }
    // The run of the first automation, as that MailCraft kept it: it names its automation.
    let run = format!("c{}", chats + 1);
    let chat = json!({"id": run, "title": "Morning digest", "created": NOW - 7200, "updated": NOW - 7200, "automation": "Morning digest",
        "automationOrigin": "schedule", "turns": [{"role": "user", "text": "A digest", "at": NOW - 7200}, {"role": "assistant", "text": "Two need you.", "at": NOW - 7200}]});
    std::fs::write(store.root().join(format!("assistant-{run}.json")), chat.to_string()).unwrap();
    heads.push(json!({"id": run, "title": "Morning digest", "created": NOW - 7200, "updated": NOW - 7200, "waitsOnYou": false, "automationOrigin": "schedule"}));
    std::fs::write(store.root().join("assistant.json"), json!(heads).to_string()).unwrap();
    let automations = json!([
        {"name": "Morning digest", "job": "A digest of what needs me", "when": {"kind": "daily", "at": 480, "days": 127}, "after": NOW - 86_400,
            "last": {"at": NOW - 7200, "scheduledFor": NOW - 7200, "chat": run, "told": true}},
        {"name": "Weekly tidy", "job": "Archive what's done", "when": {"kind": "daily", "at": 600, "days": 1}, "off": true, "after": NOW - 86_400},
        {"name": "Invoices", "job": "File each invoice", "when": {"kind": "arrives", "query": "subject:invoice"}, "after": NOW - 86_400},
    ]);
    std::fs::write(store.root().join(OLD_AUTOMATIONS), automations.to_string()).unwrap();
    store
}

/// A session on `store` at `now`, as MailCraft starts again: `prefs`, the settings the app kept
/// and hands it (none: a first start's), a model on this computer set up where there's none.
fn started(store: &Store, now: i64, prefs: Option<crate::Prefs>) -> Session {
    let mut s = Session::open(Some(store.clone()), Clock::new(now, 0));
    match prefs {
        Some(prefs) => s.prefs = prefs,
        None => {
            s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
            local(&mut s, "Local");
        }
    }
    s.take_jobs();
    s
}

fn boxes(s: &mut Session) -> Vec<AgentBox> {
    s.agent_boxes()
}

/// The agent called `name`.
fn named(s: &mut Session, name: &str) -> Agent {
    s.agents().into_iter().find(|a| a.name == name).unwrap_or_else(|| panic!("no agent {name}"))
}

/// The automations as kept, by name.
fn automation(s: &mut Session, name: &str) -> Value {
    let v = s.run("automation.list", &json!({})).unwrap();
    v["automations"].as_array().unwrap().iter().find(|a| a["name"] == name).cloned().unwrap_or_else(|| panic!("no automation {name}"))
}

/// Every chat file's bytes, by name.
fn chat_files(store: &Store) -> Vec<(String, Vec<u8>)> {
    store.flush_docs();
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(store.root())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("assistant-") && n.ends_with(".json"))
        .map(|n| (n.clone(), std::fs::read(store.root().join(&n)).unwrap()))
        .collect();
    files.sort();
    files
}

/// 50 chats and 3 automations kept before there were agents become the Assistant, which the 50
/// chats are instances of, and 3 agents, each automation its agent's one trigger. Not one chat
/// file is written, the automations keep their schedule, state and runs, each agent is as wide
/// as automations always were, and starting again changes nothing.
#[test]
fn fifty_chats_and_three_automations_become_the_assistant_and_three_agents() {
    let store = old_data("agents-migrate", 50);
    let before = chat_files(&store);
    assert_eq!(before.len(), 51);
    let mut s = started(&store, NOW, None);
    assert!(!s.prefs.ai.agents_migrated);
    let all = boxes(&mut s);
    let names: Vec<&str> = all.iter().map(|b| b.agent.name.as_str()).collect();
    assert_eq!(all.len(), 4, "{names:?}");
    assert_eq!(all[0].agent.id, ASSISTANT_ID, "the Assistant first");
    assert_eq!(all[0].counted().count(), 50, "every chat begun by hand is the Assistant's");
    assert_eq!((all[0].running, all[0].waiting, all[0].done), (0, 0, 50));
    for (name, id) in [("Morning digest", "a1"), ("Weekly tidy", "a2"), ("Invoices", "a3")] {
        let b = all.iter().find(|b| b.agent.name == name).unwrap_or_else(|| panic!("no agent {name}: {names:?}"));
        assert_eq!(b.agent.id, id);
        assert_eq!(b.agent.origin, AgentOrigin::Migrated { automation: name.into() });
        assert_eq!((b.agent.accounts.clone(), b.agent.grants.clone()), (Only::All, Grants::open()), "as wide as automations were");
        assert!(b.agent.instructions.is_empty() && b.agent.profile.is_none() && !b.agent.off, "{name}: nothing of its own yet");
        assert_eq!(b.triggers.len(), 1, "{name}: its one trigger");
        assert_eq!(b.triggers[0].name, name);
        assert_eq!(automation(&mut s, name)["agent"], id, "its automation names it");
    }
    let digest = all.iter().find(|b| b.agent.name == "Morning digest").unwrap();
    assert_eq!(digest.counted().map(|i| i.chat.as_str()).collect::<Vec<_>>(), ["c51"], "its run is its instance, not the Assistant's");
    assert_eq!(digest.purpose, "A digest of what needs me", "what its trigger does, until the person says what it's for");
    let tidy = all.iter().find(|b| b.agent.name == "Weekly tidy").unwrap();
    assert_eq!((tidy.state, tidy.next_run), (AgentState::Paused, None), "its trigger is off: none runs");
    assert!(all.iter().find(|b| b.agent.name == "Invoices").unwrap().on_arrival);
    assert!(s.prefs.ai.agents_migrated, "done once");
    assert!(s.notices.is_empty(), "nothing to tell: {:?}", s.notices);
    // Nothing lost: no chat file written, and the automations as they were but for their agent.
    assert_eq!(chat_files(&store), before, "not one chat file is touched");
    let kept = automation(&mut s, "Morning digest");
    assert_eq!(kept["when"], json!({"kind": "daily", "at": 480, "days": 127}));
    assert_eq!((kept["after"].clone(), kept["last"]["chat"].clone(), kept["last"]["told"].clone()), (json!(NOW - 86_400), json!("c51"), json!(true)));
    assert_eq!(automation(&mut s, "Weekly tidy")["off"], true);
    // Which agent an automation is a trigger of isn't what it does: naming one made no new
    // revision of the library they're kept in (nor would it of a plugin's).
    let library = store.plugin_state(mailcraft_store::plugins::Resources::Automations.id()).unwrap().expect("the automations' library");
    assert_eq!(library.revision, 1, "as the automations were first kept");
    // Started again, with the settings the app kept: the same agents, the same ids.
    let prefs = s.prefs.clone();
    store.flush_docs();
    let agents = std::fs::read(store.root().join(AGENTS_DOC)).unwrap();
    let mut again = started(&store, NOW, Some(prefs));
    assert_eq!(boxes(&mut again), all, "twice gives the same");
    store.flush_docs();
    assert_eq!(std::fs::read(store.root().join(AGENTS_DOC)).unwrap(), agents, "nothing written again");
    assert_eq!(chat_files(&store), before);
}

/// Nothing behaves differently after the migration: an automation runs at its time, told what
/// it always was, asking the model chat work goes to, in a chat that names it (so what it's
/// always allowed still applies); that chat is its agent's instance, under its definition.
#[test]
fn a_migrated_automation_runs_as_it_always_did() {
    let store = old_data("agents-migrate-runs", 2);
    // The next morning, a minute past its time.
    let mut s = started(&store, EIGHT + 86_400 + 60, None);
    s.tick();
    let mut asked = asked(&mut s);
    assert_eq!(asked.len(), 1, "it ran once, at its time");
    let (_, _, endpoint, said) = asked.remove(0);
    assert_eq!(endpoint.model, "llama3.2", "the model chat work goes to");
    let text = said.turns.last().map(|t| t.text.clone()).unwrap_or_default();
    assert!(text.contains("(The automation “Morning digest”, run by itself at its time.") && text.ends_with("A digest of what needs me"), "{text}");
    let system = said.system.clone();
    assert!(!system.contains("Morning digest"), "its agent tells the model nothing of its own: {system}");
    let run = automation(&mut s, "Morning digest")["last"].clone();
    let chat = run["chat"].as_str().expect("its chat").to_string();
    assert_eq!(run["rev"], 1, "the definition it ran under");
    let v = chat_shown(&mut s, &chat);
    assert_eq!(
        (v["chat"]["automation"].clone(), v["chat"]["agent"].clone(), v["chat"]["agentRev"].clone()),
        (json!("Morning digest"), json!("a1"), json!(1))
    );
    assert_eq!(s.agent_of_chat(&chat), "a1");
    // The one turned off doesn't run, as before.
    assert!(automation(&mut s, "Weekly tidy")["last"].is_null());
}

fn chat_shown(s: &mut Session, id: &str) -> Value {
    s.run("assistant.chat", &json!({"chat": id})).unwrap()
}

/// The agents' file damaged after agents were first made: set aside as `.bad`, and the agents
/// made again from the automations under the ids they had, with nothing granted (made again
/// wide, one the person had narrowed would be widened); the person is told, once.
#[test]
fn a_damaged_agents_file_is_set_aside_and_the_grants_reset() {
    let store = old_data("agents-damaged", 3);
    let mut s = started(&store, NOW, None);
    assert_eq!(boxes(&mut s).len(), 4);
    let prefs = s.prefs.clone();
    store.flush_docs();
    drop(s);
    std::fs::write(store.root().join(AGENTS_DOC), b"{\"agents\": [ not json").unwrap();
    let mut s = started(&store, NOW, Some(prefs.clone()));
    let all = boxes(&mut s);
    store.flush_docs();
    assert_eq!(std::fs::read(store.root().join(format!("{AGENTS_DOC}.bad"))).unwrap(), b"{\"agents\": [ not json", "set aside, never written over");
    assert_eq!(all.len(), 4, "the Assistant and an agent for each automation again");
    for (name, id) in [("Morning digest", "a1"), ("Weekly tidy", "a2"), ("Invoices", "a3")] {
        let a = named(&mut s, name);
        assert_eq!(a.id, id, "under the id it had: its chats and its automation still name it");
        assert_eq!((a.accounts, a.grants), (Only::default(), Grants::default()), "{name}: nothing granted");
    }
    assert_eq!(s.agent(ASSISTANT_ID).map(|a| a.grants), Some(Grants::open()), "the Assistant is as it was: it's never kept");
    assert_eq!(s.agents_reset(), 3);
    let told: Vec<&str> = s.notices.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(told, ["Agents' settings couldn't be read: their grants were reset"]);
    assert_eq!(s.agent_of_chat("c4"), "a1", "its run is still its instance");
    // Started again: what was made is kept, and nothing more is told.
    store.flush_docs();
    let mut again = started(&store, NOW, Some(prefs.clone()));
    assert_eq!(named(&mut again, "Invoices").grants, Grants::default());
    assert_eq!(again.agents_reset(), 0);
    assert!(again.notices.is_empty(), "{:?}", again.notices);
    // Gone altogether after agents were first made: taken the same way, not as a first start.
    drop(again);
    std::fs::remove_file(store.root().join(AGENTS_DOC)).unwrap();
    let mut gone = started(&store, NOW, Some(prefs));
    assert_eq!(named(&mut gone, "Morning digest").accounts, Only::default(), "not made again wide");
    assert_eq!(gone.agents_reset(), 3);
}

/// The automations couldn't be read (here a folder where their library goes): no agent is made
/// this run and nothing is settled, so it's tried again at the next start.
#[test]
fn automations_that_cant_be_read_put_the_migration_off() {
    let s = sample_session("agents-automations-unread");
    let store = s.store.clone().unwrap();
    drop(s);
    std::fs::create_dir(store.root().join(OLD_AUTOMATIONS)).unwrap();
    let mut s = started(&store, NOW, None);
    assert_eq!(boxes(&mut s).len(), 1, "the Assistant alone");
    assert!(!s.prefs.ai.agents_migrated, "not settled: tried again next start");
    store.flush_docs();
    assert!(!store.root().join(AGENTS_DOC).exists(), "nothing written");
    // Readable again at the next start: the migration runs then.
    std::fs::remove_dir(store.root().join(OLD_AUTOMATIONS)).unwrap();
    let old = json!([{"name": "Morning digest", "job": "A digest", "when": {"kind": "daily", "at": 480, "days": 127}, "after": NOW}]);
    std::fs::write(store.root().join(OLD_AUTOMATIONS), old.to_string()).unwrap();
    let mut again = started(&store, NOW, Some(s.prefs.clone()));
    assert_eq!(named(&mut again, "Morning digest").grants, Grants::open(), "a first migration: as wide as automations were");
    assert!(again.prefs.ai.agents_migrated);
}

/// A locked chat (sealed with a key this computer's keychain hasn't) is never read or written:
/// it's the Assistant's, and counted among its earlier conversations.
#[test]
fn a_locked_chat_is_the_assistants_and_is_never_written() {
    let store = old_data("agents-locked-chat", 2);
    let name = "assistant-c9.json";
    let sealed =
        chat_seal::seal_fresh(br#"{"title": "Sealed elsewhere", "automation": "Invoices"}"#, name, &chat_seal::ChatKey::random().unwrap()).unwrap();
    std::fs::write(store.root().join(name), &sealed).unwrap();
    let mut s = started(&store, NOW, None);
    let all = boxes(&mut s);
    let locked: Vec<&crate::AgentInstance> = all.iter().flat_map(|b| b.instances.iter()).filter(|i| i.locked).collect();
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].chat, "c9");
    assert!(all[0].instances.iter().any(|i| i.chat == "c9"), "under the Assistant");
    assert_eq!(all[0].done, 3, "counted as earlier work");
    s.take_jobs();
    store.flush_docs();
    assert_eq!(std::fs::read(store.root().join(name)).unwrap(), sealed, "as it was");
}

/// The agents' file sealed with a key this keychain hasn't: left as it is and never written
/// over; the agents shown are made from the automations, with nothing granted, and kept nowhere.
#[test]
fn locked_agents_are_shown_and_never_written_over() {
    let store = old_data("agents-locked", 1);
    let keychain = Arc::new(Keychain::default());
    let mut s = started(&store, NOW, None);
    s.lock_chats_with(keychain);
    assert_eq!(boxes(&mut s).len(), 4);
    let prefs = s.prefs.clone();
    s.take_jobs();
    store.flush_docs();
    let sealed = std::fs::read(store.root().join(AGENTS_DOC)).unwrap();
    assert!(chat_seal::is_sealed(&sealed) && !sealed.windows(7).any(|w| w == b"Morning"), "sealed, nothing plain");
    drop(s);
    // Another computer's keychain: it has no key for it.
    let mut away = Session::open(Some(store.clone()), Clock::new(NOW, 0));
    away.prefs = prefs;
    away.lock_chats_with(Arc::new(Keychain::default()));
    assert!(away.agents_locked());
    let digest = named(&mut away, "Morning digest");
    assert_eq!((digest.id.as_str(), digest.grants.clone()), ("a1", Grants::default()), "shown under its id, with nothing granted");
    let refused = away.run("agent.save", &json!({"id": "a1", "name": "Mornings"}));
    assert!(matches!(refused, Err(CmdError::Disabled(_))), "{refused:?}");
    assert_eq!(away.agents_reset(), 0, "nothing was reset: it's only locked here");
    away.take_jobs();
    store.flush_docs();
    assert_eq!(std::fs::read(store.root().join(AGENTS_DOC)).unwrap(), sealed, "never written over");
}

/// An older MailCraft, which knows no agents, kept the automations in between: it drops the
/// agent each named. Read again, each is given back the agent made for its name, as that agent
/// is (narrowed or not), and none is made twice. What a newer MailCraft kept that this one
/// doesn't know is passed over, and an agent that can't be one is left out of the rest.
#[test]
fn data_an_older_or_newer_mailcraft_kept_is_still_read() {
    let store = old_data("agents-older-build", 2);
    let mut s = started(&store, NOW, None);
    let narrowed = Agent { accounts: Only::These(["sample".to_string()].into()), grants: Grants::default(), ..named(&mut s, "Invoices") };
    s.agent_keep_for_tests(narrowed.clone()).unwrap();
    let prefs = s.prefs.clone();
    // The older one saves the automations as it knows them: without `agent`.
    let list = s.run("automation.list", &json!({})).unwrap()["automations"].clone();
    let mut old: Vec<crate::Automation> = serde_json::from_value(list).unwrap();
    for a in &mut old {
        assert!(a.agent.take().is_some());
    }
    mailcraft_store::plugins::Resources::Automations.save(&store, &old).unwrap();
    store.flush_docs();
    drop(s);
    let mut s = started(&store, NOW, Some(prefs.clone()));
    assert_eq!(boxes(&mut s).len(), 4, "none made twice");
    assert_eq!(named(&mut s, "Invoices"), narrowed, "the agent made for its name, as the person left it");
    assert_eq!(automation(&mut s, "Invoices")["agent"], "a3", "named again");
    assert_eq!(s.agents_reset(), 0);
    // A newer MailCraft's file: fields this one doesn't know, and an agent that isn't one.
    store.flush_docs();
    drop(s);
    let mut file: Value = serde_json::from_slice(&std::fs::read(store.root().join(AGENTS_DOC)).unwrap()).unwrap();
    file["agents"][0]["dailyLimit"] = json!(500);
    file["agents"][0]["grants"]["calendars"] = json!({"kind": "all"});
    file["agents"].as_array_mut().unwrap().push(json!({"id": "nonsense", "name": "Not one"}));
    file["agents"].as_array_mut().unwrap().push(json!(7));
    file["later"] = json!({"x": 1});
    std::fs::write(store.root().join(AGENTS_DOC), file.to_string()).unwrap();
    let mut s = started(&store, NOW, Some(prefs));
    let names: Vec<String> = s.agents().into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["Assistant", "Morning digest", "Weekly tidy", "Invoices"]);
    assert_eq!(named(&mut s, "Invoices"), narrowed);
}

/// An agent's id is its for good: kept across starts and a rename, and never given to another
/// once its agent is gone.
#[test]
fn an_agents_id_is_stable_and_never_reused() {
    let store = old_data("agents-ids", 1);
    let mut s = started(&store, NOW, None);
    assert_eq!(named(&mut s, "Invoices").id, "a3");
    // Renamed in the automations' settings: its agent follows, under its id.
    s.run("automation.save", &json!({"name": "Bills", "job": "File each invoice", "when": {"kind": "arrives"}, "was": "Invoices"})).unwrap();
    let bills = named(&mut s, "Bills");
    assert_eq!((bills.id.as_str(), bills.rev), ("a3", 2));
    assert_eq!(bills.origin, AgentOrigin::Migrated { automation: "Bills".into() });
    assert_eq!(automation(&mut s, "Bills")["agent"], "a3");
    // Its automation deleted: its agent goes with it, and its runs are the Assistant's.
    s.run("automation.delete", &json!({"name": "Bills"})).unwrap();
    assert!(s.agent("a3").is_none());
    // A new automation gets an agent of its name with a new id, not the one let go.
    s.run("automation.save", &json!({"name": "Receipts", "job": "File each receipt", "when": {"kind": "arrives"}})).unwrap();
    let receipts = named(&mut s, "Receipts");
    assert_eq!(receipts.id, "a4", "a3 isn't given again");
    assert_eq!(receipts.grants, Grants::open(), "a new automation's is as wide as automations are");
    let prefs = s.prefs.clone();
    store.flush_docs();
    let mut again = started(&store, NOW, Some(prefs));
    let ids: Vec<String> = again.agents().into_iter().map(|a| a.id).collect();
    assert_eq!(ids, ["assistant", "a1", "a2", "a4"]);
    again.run("automation.save", &json!({"name": "Scans", "job": "File each scan", "when": {"kind": "arrives"}})).unwrap();
    assert_eq!(named(&mut again, "Scans").id, "a5");
}

/// An automation called as the Assistant is gets an agent that says it's an automation's, so
/// two boxes never read the same; the automation keeps its name.
#[test]
fn an_automation_named_assistant_gets_an_agent_that_says_so() {
    let mut s = ready("agents-named-assistant");
    s.run("automation.save", &json!({"name": "Assistant", "job": "A digest", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
    let names: Vec<String> = s.agents().into_iter().map(|a| a.name).collect();
    assert_eq!(names, ["Assistant", "Assistant (automation)"]);
    assert_eq!(automation(&mut s, "Assistant")["agent"], "a1");
}

/// What makes or changes an agent, grants it something or deletes it is the person's alone:
/// neither an outside agent nor MailCraft's own assistant reaches it. Listing them isn't.
#[test]
fn what_widens_an_agent_is_the_persons_alone() {
    let mut s = ready("agents-person-only");
    s.run("automation.save", &json!({"name": "Invoices", "job": "File them", "when": {"kind": "arrives"}})).unwrap();
    for id in ["agent.save", "agent.grant", "agent.delete"] {
        assert!(crate::agents::PERSON_ONLY.contains(&id), "{id}");
    }
    let refused = s.agent_command("agent.save").unwrap_err();
    assert!(refused.contains("Only the person using MailCraft makes or changes one of its agents"), "{refused}");
    assert!(s.agent_command("agent.list").is_ok(), "listing them widens nothing");
    // MailCraft's own assistant: no `agent.` command is ever one it may be offered.
    let registry = s.registry();
    let ours: Vec<&crate::CommandSpec> = registry.all().iter().filter(|c| c.id.starts_with("agent.")).collect();
    let ids = ["agent.list", "agent.save", "agent.delete", "agent.turn", "agent.grant", "agent.revoke"];
    assert_eq!(ours.iter().map(|c| c.id).collect::<Vec<_>>(), ids);
    for spec in ours {
        assert!(crate::allowing::reach::unreachable_why(spec).is_some(), "{} is never the assistant's to run", spec.id);
    }
    // The person's own: a rename, what it's for; the Assistant keeps its name.
    let saved = s.run("agent.save", &json!({"id": "a1", "name": "Bills", "about": "Files invoices"})).unwrap();
    assert_eq!(saved, json!({"id": "a1", "name": "Bills", "about": "Files invoices", "rev": 2}));
    assert_eq!(automation(&mut s, "Invoices")["agent"], "a1", "its trigger keeps its own name");
    assert!(matches!(s.run("agent.save", &json!({"id": "assistant", "name": "Helper"})), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("agent.save", &json!({"id": "a1", "name": "assistant"})), Err(CmdError::Params(_))), "each agent's name is its own");
    assert!(matches!(s.run("agent.save", &json!({"id": "a9", "name": "None"})), Err(CmdError::Params(_))));
    assert!(matches!(s.run("agent.save", &json!({"id": "a1", "name": "two\nlines"})), Err(CmdError::Params(_))));
}

/// Whose instance each chat is: one begun by hand, the Assistant's; an automation's run, its
/// agent's (an old run the automation no longer lists, once its chat is read); a helper, its
/// parent's; and the proposals of each say so in the review inbox.
#[test]
fn a_chat_resolves_its_agent() {
    let mut s = ready("agents-resolve");
    s.run("automation.save", &json!({"name": "Invoices", "job": "File them", "when": {"kind": "arrives"}})).unwrap();
    let by_hand = send(&mut s, None, "What needs me?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("add_task", json!({"title": "Answer Zoe"}))]);
    assert_eq!(s.agent_of_chat(&by_hand), ASSISTANT_ID);
    assert_eq!(chat_shown(&mut s, &by_hand)["chat"]["agent"], Value::Null, "nothing is written in a chat begun by hand");
    let run = s.run("automation.run", &json!({"name": "Invoices"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("delegate", json!({"task": "Find the invoices", "title": "Invoices found"}))]);
    s.tick();
    assert_eq!(s.agent_of_chat(&run), "a1");
    let helper = s.ai.assistant.heads().find(|h| h.parent.as_deref() == Some(run.as_str())).map(|h| h.id.clone()).expect("its helper began");
    assert_eq!(s.agent_of_chat(&helper), "a1", "a helper is part of its parent's instance");
    assert_eq!(chat_shown(&mut s, &helper)["chat"]["agent"], "a1");
    assert_eq!(s.agent_of_chat("c999"), ASSISTANT_ID, "a chat not kept is no other agent's");
    // Each proposal says whose it is.
    let items = s.review_waiting();
    assert_eq!(items.iter().find(|i| i.chat == by_hand).map(|i| i.agent.as_str()), Some(ASSISTANT_ID));
    let listed = s.run("review.list", &json!({})).unwrap();
    assert_eq!(listed["items"][0]["agent"], ASSISTANT_ID, "{listed}");
    // The box of each counts its own: the helper is listed with its parent, not counted.
    let all = boxes(&mut s);
    let invoices = all.iter().find(|b| b.agent.id == "a1").unwrap();
    assert_eq!(invoices.counted().map(|i| i.chat.as_str()).collect::<Vec<_>>(), [run.as_str()]);
    assert!(invoices.instances.iter().any(|i| i.chat == helper && i.parent.as_deref() == Some(run.as_str())));
    assert_eq!((all[0].waiting, all[0].decisions, all[0].state), (1, 1, AgentState::NeedsYou));
    assert_eq!(all[0].counted().map(|i| i.chat.as_str()).collect::<Vec<_>>(), [by_hand.as_str()]);
}

/// An old run the automation no longer lists (past the runs it keeps) names no agent and isn't
/// found by its automation's runs: it's the Assistant's until its chat is read, which names the
/// automation, and its agent from then on; the list of chats alone is written for it.
#[test]
fn an_old_run_is_found_by_its_automation_once_its_chat_is_read() {
    let store = old_data("agents-old-run", 1);
    let old = json!({"id": "c7", "title": "Invoices", "created": NOW - 9000, "updated": NOW - 9000, "automation": "Invoices",
        "automationOrigin": "mailArrival", "turns": [{"role": "user", "text": "File it", "at": NOW - 9000}, {"role": "assistant", "text": "Filed.", "at": NOW - 9000}]});
    std::fs::write(store.root().join("assistant-c7.json"), old.to_string()).unwrap();
    let before = chat_files(&store);
    let mut s = started(&store, NOW, None);
    s.agents_load();
    s.assistant_history();
    assert_eq!(s.agent_of_chat("c7"), ASSISTANT_ID, "not known yet: started by arriving mail, whose isn't said");
    assert!(s.assistant_peek("c7").is_some());
    assert_eq!(s.agent_of_chat("c7"), "a3");
    assert_eq!(s.ai.assistant.heads().find(|h| h.id == "c7").and_then(|h| h.agent.clone()).as_deref(), Some("a3"), "noted in the list");
    s.take_jobs();
    assert_eq!(chat_files(&store), before, "its file isn't written");
    // Its automation gone: the Assistant's again.
    s.run("automation.delete", &json!({"name": "Invoices"})).unwrap();
    assert_eq!(s.agent_of_chat("c7"), ASSISTANT_ID);
}

/// An open loop is work of the agent whose chat started it; one the person tracks alone has
/// none; one kept before there were agents is found from who made it, and is the Assistant's
/// once that's gone.
#[test]
fn a_loop_resolves_its_agent() {
    let mut s = ready("agents-loops");
    s.run("automation.save", &json!({"name": "Invoices", "job": "Chase them", "when": {"kind": "arrives"}})).unwrap();
    let run = s.run("automation.run", &json!({"name": "Invoices"})).unwrap()["chat"].as_str().unwrap().to_string();
    let item = |by: CreatedBy| LoopItem::new("l00000000aa".into(), "Chase the print shop", "sample", "me@studio.example", by, NOW);
    assert_eq!(s.agent_of_loop(&item(CreatedBy::Chat { id: run.clone() })).as_deref(), Some("a1"), "its chat's agent");
    assert_eq!(s.agent_of_loop(&item(CreatedBy::Automation { name: "Invoices".into() })).as_deref(), Some("a1"));
    assert_eq!(s.agent_of_loop(&item(CreatedBy::Person)), None, "no agent works on one the person tracks");
    assert_eq!(s.agent_of_loop(&item(CreatedBy::Automation { name: "Gone".into() })).as_deref(), Some(ASSISTANT_ID));
    assert_eq!(s.agent_of_loop(&item(CreatedBy::Chat { id: "c999".into() })).as_deref(), Some(ASSISTANT_ID));
    // One that names its agent keeps it while there's one of that id.
    let named = LoopItem { agent: Some("a1".into()), ..item(CreatedBy::Chat { id: "c999".into() }) };
    assert_eq!(s.agent_of_loop(&named).as_deref(), Some("a1"));
    let gone = LoopItem { agent: Some("a8".into()), ..item(CreatedBy::Chat { id: "c999".into() }) };
    assert_eq!(s.agent_of_loop(&gone).as_deref(), Some(ASSISTANT_ID));
    // The chat it wakes the agent in is that agent's instance.
    let woken = LoopItem { chats: vec!["c50".into()], ..item(CreatedBy::Chat { id: run }) };
    s.loop_keep_for_tests(woken.clone().sound().unwrap()).unwrap();
    let store = s.store.clone().unwrap();
    let chat = json!({"id": "c50", "title": "Open loop", "created": NOW, "updated": NOW, "automationOrigin": "loop", "loopId": "l00000000aa",
        "turns": [{"role": "user", "text": "A reply came", "at": NOW}]});
    std::fs::write(store.root().join("assistant-c50.json"), chat.to_string()).unwrap();
    let prefs = s.prefs.clone();
    s.take_jobs();
    store.flush_docs();
    let mut again = started(&store, NOW, Some(prefs));
    again.agents_load();
    again.loop_items();
    again.assistant_history();
    assert_eq!(again.agent_of_chat("c50"), "a1");
    // The agent's id is capped as a loop is read back.
    let long = LoopItem { agent: Some("a".repeat(500)), ..woken };
    assert_eq!(long.sound().and_then(|l| l.agent), None);
}

/// The `rev` of an agent goes up by one on every save; each run keeps the one it began under,
/// and each chat the one its last reply began under, so a reply under a newer one is known for
/// one the person changed the agent before.
#[test]
fn the_rev_is_recorded_per_run_and_per_chat() {
    let mut s = ready("agents-rev");
    s.run("automation.save", &json!({"name": "Invoices", "job": "File them", "when": {"kind": "arrives"}})).unwrap();
    let rev = |s: &mut Session, chat: &str| chat_shown(s, chat)["chat"]["agentRev"].clone();
    let first = s.run("automation.run", &json!({"name": "Invoices"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Nothing to file.");
    assert_eq!(automation(&mut s, "Invoices")["last"]["rev"], 1);
    assert_eq!(rev(&mut s, &first), 1);
    assert_eq!(s.run("agent.save", &json!({"id": "a1", "about": "Files invoices"})).unwrap()["rev"], 2);
    assert_eq!(rev(&mut s, &first), 1, "its last reply went by the old one");
    // A new run begins under the new one, and so does the next reply in the old chat.
    let second = s.run("automation.run", &json!({"name": "Invoices"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Nothing to file.");
    let kept = automation(&mut s, "Invoices");
    assert_eq!((kept["last"]["rev"].clone(), kept["history"][0]["rev"].clone()), (json!(2), json!(1)), "each run its own");
    assert_eq!(rev(&mut s, &second), 2);
    send(&mut s, Some(&first), "And yesterday's?");
    assert_eq!(rev(&mut s, &first), 2, "picked up at its next reply");
    // The Assistant's definition is the built-in one.
    let (q, _) = question(&mut s);
    answer(&mut s, q, "None.");
    let by_hand = send(&mut s, None, "What needs me?");
    assert_eq!(rev(&mut s, &by_hand), 1);
    // Kept with the run and the chat across a start.
    let (store, prefs) = (s.store.clone().unwrap(), s.prefs.clone());
    s.take_jobs();
    store.flush_docs();
    let mut again = started(&store, NOW, Some(prefs));
    assert_eq!(automation(&mut again, "Invoices")["last"]["rev"], 2);
    assert_eq!(rev(&mut again, &second), 2);
}

/// `agent.list` answers each agent as its box says it, the Assistant first, and holds neither
/// an agent's instructions nor whom its send grants name.
#[test]
fn agent_list_answers_each_agents_box() {
    let store = old_data("agents-list", 3);
    let mut s = started(&store, NOW, None);
    let mut private = named(&mut s, "Invoices");
    private.instructions = "Look for invoices from the print shop".into();
    private.grants.send =
        vec![crate::blueprints::SendGrant { id: "g1".into(), recipients: ["dana@studio.example".to_string()].into(), ..Default::default() }];
    s.agent_keep_for_tests(private).unwrap();
    let v = s.run("agent.list", &json!({})).unwrap();
    let agents = v["agents"].as_array().unwrap();
    // The Assistant first; then the idle ones, the one that did something last first; the paused last.
    assert_eq!(agents.iter().map(|a| a["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Assistant", "Invoices", "Morning digest", "Weekly tidy"]);
    assert_eq!((agents[0]["id"].clone(), agents[0]["done"].clone(), agents[0]["state"].clone()), (json!("assistant"), json!(3), json!("idle")));
    let digest = &agents[2];
    assert_eq!(
        (digest["state"].clone(), digest["done"].clone(), digest["last"]["said"]["kind"].clone()),
        (json!("idle"), json!(1), json!("answered"))
    );
    assert_eq!(digest["nextRun"], json!(EIGHT + 86_400), "tomorrow's: today's has passed");
    assert_eq!(digest["grants"]["accounts"], Value::Null, "whatever the settings allow");
    assert_eq!(agents[1]["grants"]["send"], 1);
    assert_eq!(agents[3]["state"], "paused");
    let all = v.to_string();
    assert!(!all.contains("print shop") && !all.contains("dana@"), "{all}");
    assert_eq!((v["locked"].clone(), v["reset"].clone()), (json!(false), json!(0)));
}
