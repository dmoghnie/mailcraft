//! The record alone: what a file read back may hold, that an agent kept is read back as it was,
//! and which agents the automations are given.

use proptest::prelude::*;
use serde_json::json;

use super::*;

fn trigger(name: &str, agent: Option<&str>) -> Trigger {
    Trigger { name: name.into(), agent: agent.map(str::to_string), plugin: None }
}

/// A record read back is hostile input: every text is cut to its cap and every list to its
/// length, one that can't be an agent is left out, and so is a second of an id.
#[test]
fn a_record_read_back_is_made_sound() {
    let many: Vec<String> = (0..500).map(|n| format!("name-{n}")).collect();
    let hostile = json!({
        "id": "a7",
        "rev": 0,
        "name": format!("  Invoices\n{}  ", "x".repeat(500)),
        "about": "y".repeat(5000),
        "instructions": "z".repeat(50_000),
        "profile": "  ",
        "accounts": {"kind": "these", "of": many},
        "grants": {"folders": {"kind": "these", "of": ["", "  ok  ", "w".repeat(1000)]}, "chrome": {"mayUse": true, "sites": many},
            "send": (0..200).map(|n| json!({"id": format!("g{n}"), "from": "Me@Studio.Example", "recipients": ["Dana@Studio.Example"]})).collect::<Vec<_>>()},
        "channels": (0..200).map(|n| json!({"name": format!("c{n}"), "subscribe": true})).collect::<Vec<_>>(),
        "origin": {"kind": "builtIn"},
    });
    let a =
        sound_agents(vec![hostile.clone(), hostile, json!({"id": "assistant", "name": "Mine"}), json!({"id": "a01", "name": "Zero"}), json!("x")]);
    assert_eq!(a.len(), 1, "the one that can be an agent, once");
    let a = &a[0];
    assert_eq!((a.id.as_str(), a.rev), ("a7", 1));
    assert_eq!(a.name.chars().count(), NAME_MOST);
    assert!(a.name.starts_with("Invoicesx"), "on one line: {}", a.name);
    assert_eq!((a.about.chars().count(), a.instructions.chars().count()), (ABOUT_MOST, INSTRUCTIONS_MOST));
    assert_eq!(a.profile, None);
    assert!(matches!(&a.accounts, Only::These(ids) if ids.len() == NAMES_MOST));
    assert_eq!(a.grants.folders, Only::These(["ok".to_string()].into()));
    assert_eq!((a.grants.chrome.sites.len(), a.grants.send.len(), a.channels.len()), (NAMES_MOST, SEND_GRANTS_MOST, SEATS_MOST));
    assert_eq!(a.grants.send[0].from, "me@studio.example");
    assert!(a.grants.send[0].recipients.contains("dana@studio.example"));
    assert_eq!(a.origin, AgentOrigin::Person, "the built-in one is never read from a file");
    // What says nothing names none: the narrow side.
    let bare = sound_agents(vec![json!({"id": "a1", "name": "Bare"})]);
    assert_eq!((bare[0].accounts.clone(), bare[0].grants.clone()), (Only::default(), Grants::default()));
    assert!(!bare[0].accounts.has(&"work".to_string()) && Only::<String>::All.has(&"work".to_string()));
    // More than are kept: the first of them.
    let crowd: Vec<_> = (1..=AGENTS_MOST + 20).map(|n| json!({"id": format!("a{n}"), "name": format!("Agent {n}")})).collect();
    assert_eq!(sound_agents(crowd).len(), AGENTS_MOST);
}

#[test]
fn an_id_is_a_and_a_number() {
    for good in ["a1", "a42", "a999999999"] {
        assert!(id_ok(good), "{good}");
    }
    for bad in ["", "a", "a0", "a01", "b1", "a1x", "a-1", "assistant", "a1234567890", "A1", "a١"] {
        assert!(!id_ok(bad), "{bad}");
    }
}

/// The first time: every automation gets an agent of its name, as wide as automations were,
/// under ids in the order they're kept; done again, nothing changes.
#[test]
fn every_automation_is_adopted_once() {
    let triggers = [trigger("Morning digest", None), trigger("Invoices", None), trigger(ASSISTANT_NAME, None)];
    let first = adopt(Vec::new(), 0, &triggers, false, 100);
    assert_eq!((first.made, first.narrowed, first.left, first.next), (3, 0, 0, 4));
    assert_eq!(
        first.agents.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect::<Vec<_>>(),
        [("a1", "Morning digest"), ("a2", "Invoices"), ("a3", "Assistant (automation)")]
    );
    assert!(first.agents.iter().all(|a| a.accounts == Only::All && a.grants == Grants::open() && a.rev == 1 && a.created == 100));
    assert_eq!(
        first.links,
        [("Morning digest".to_string(), "a1".to_string()), ("Invoices".into(), "a2".into()), (ASSISTANT_NAME.into(), "a3".into())]
    );
    // With what it said kept: nothing more to do.
    let linked: Vec<Trigger> = first.links.iter().map(|(name, id)| trigger(name, Some(id))).collect();
    let again = adopt(first.agents.clone(), first.next, &linked, false, 200);
    assert_eq!((again.made, again.links.len(), again.next), (0, 0, 4));
    assert_eq!(again.agents, first.agents);
}

/// An automation whose agent is gone gets one again under the id it named, with nothing
/// granted; every one does when the file was lost; and one an older MailCraft dropped the id of
/// is given back the agent made for its name, as it is.
#[test]
fn a_lost_agent_comes_back_narrow_and_a_dropped_link_is_given_back() {
    let kept = adopt(Vec::new(), 0, &[trigger("Morning digest", None), trigger("Invoices", None)], false, 100);
    // The file lost: both again, under their ids, narrow.
    let named = [trigger("Morning digest", Some("a1")), trigger("Invoices", Some("a2"))];
    let reset = adopt(Vec::new(), 0, &named, true, 200);
    assert_eq!((reset.made, reset.narrowed, reset.next), (2, 2, 3));
    assert_eq!(reset.agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a1", "a2"]);
    assert!(reset.agents.iter().all(|a| a.accounts == Only::default() && a.grants == Grants::default()));
    assert!(reset.links.is_empty(), "they name them already");
    // One alone gone, the file there: that one narrow, the other as it was.
    let one = adopt(kept.agents.iter().take(1).cloned().collect(), 3, &named, false, 200);
    assert_eq!((one.made, one.narrowed), (1, 1));
    assert_eq!((one.agents[0].grants.clone(), one.agents[1].grants.clone()), (Grants::open(), Grants::default()));
    // An older MailCraft dropped the ids: each is given back its own agent.
    let narrowed: Vec<Agent> = kept.agents.iter().map(|a| Agent { grants: Grants::default(), ..a.clone() }).collect();
    let dropped = adopt(narrowed.clone(), 3, &[trigger("Invoices", None), trigger("Morning digest", None)], false, 300);
    assert_eq!((dropped.made, dropped.agents.clone()), (0, narrowed), "none made, none widened");
    assert_eq!(dropped.links, [("Invoices".to_string(), "a2".to_string()), ("Morning digest".into(), "a1".into())]);
    // The file lost and the ids dropped both: nothing says what they had, so narrow.
    let both = adopt(Vec::new(), 0, &[trigger("Invoices", None)], true, 300);
    assert_eq!((both.narrowed, both.agents[0].grants.clone()), (1, Grants::default()));
}

/// An id let go is never given again, a plugin's automation says whose it is, and past the most
/// agents kept none is made.
#[test]
fn ids_are_never_given_again_and_the_most_agents_holds() {
    let kept = adopt(Vec::new(), 0, &[trigger("One", None), trigger("Two", None)], false, 100);
    // Two's agent deleted: the file still says the next is 3.
    let left: Vec<Agent> = kept.agents.iter().take(1).cloned().collect();
    let next = adopt(left, kept.next, &[trigger("One", Some("a1")), trigger("Three", None)], false, 200);
    assert_eq!(next.agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a1", "a3"], "a2 isn't given again");
    let plugin = Trigger { plugin: Some("studio-pack".into()), ..trigger("Leads", None) };
    let from_plugin = adopt(Vec::new(), 0, &[plugin], false, 100);
    assert_eq!(from_plugin.agents[0].origin, AgentOrigin::Plugin { id: "studio-pack".into(), automation: "Leads".into() });
    let crowd: Vec<Trigger> = (0..AGENTS_MOST + 5).map(|n| trigger(&format!("Job {n}"), None)).collect();
    let full = adopt(Vec::new(), 0, &crowd, false, 100);
    assert_eq!((full.agents.len(), full.left), (AGENTS_MOST, 5));
}

#[test]
fn a_name_is_each_agents_own() {
    let one = Agent::for_automation("a1".into(), "Invoices".into(), "Invoices", None, true, 0);
    assert!(name_taken(std::slice::from_ref(&one), "invoices", None), "whatever its capitals");
    assert!(!name_taken(std::slice::from_ref(&one), "Invoices", Some("a1")), "its own");
    assert!(name_taken(&[], "ASSISTANT", None), "the Assistant's too");
    assert!(checked("  Bills ", " Files them ").is_ok_and(|x| x == ("Bills".to_string(), "Files them".to_string())));
    assert!(checked("", "").is_err() && checked(&"x".repeat(NAME_MOST + 1), "").is_err() && checked("Bills", "two\nlines").is_err());
}

fn only() -> impl Strategy<Value = Only<String>> {
    prop_oneof![Just(Only::All), proptest::collection::btree_set("[a-z0-9@.]{1,12}", 0..5).prop_map(Only::These)]
}

fn agents() -> impl Strategy<Value = Agent> {
    let texts = ("[A-Za-z][A-Za-z0-9 ]{0,30}[A-Za-z0-9]", "[A-Za-z0-9 ,.]{0,60}", "[A-Za-z0-9 ,.\n]{0,200}");
    let grants = (only(), only(), only(), any::<bool>(), any::<bool>(), proptest::collection::btree_set("[a-z]{1,10}\\.example", 0..4));
    let origin = prop_oneof![
        Just(AgentOrigin::Person),
        "[a-z0-9]{1,8}".prop_map(|chat| AgentOrigin::Card { chat }),
        "[A-Za-z]{1,12}".prop_map(|automation| AgentOrigin::Migrated { automation }),
        ("[a-z]{1,8}", "[A-Za-z]{1,12}").prop_map(|(id, automation)| AgentOrigin::Plugin { id, automation }),
    ];
    (1u32..999_999, 1u32..9999, texts, only(), grants, origin, any::<bool>(), 0i64..4_000_000_000).prop_map(
        |(n, rev, (name, about, instructions), accounts, (folders, secrets, mcp, web, may_use, sites), origin, off, at)| Agent {
            id: format!("a{n}"),
            rev,
            name,
            about: about.trim().to_string(),
            instructions: instructions.trim().to_string(),
            profile: off.then(|| "p2".to_string()),
            tools: if web { AgentTools::All } else { AgentTools::Reads },
            accounts,
            grants: Grants { folders, secrets, mcp, web, chrome: ChromeGrant { may_use, sites: sites.into_iter().collect() }, send: Vec::new() },
            channels: vec![ChannelSeat { name: "leads".into(), subscribe: true, publish: off }],
            memory: if may_use { AgentMemory::Own } else { AgentMemory::Shared },
            standing_chat: may_use.then(|| "c12".to_string()),
            session: web.then_some(7),
            origin,
            off,
            created: at,
            updated: at,
        },
    )
}

proptest! {
    /// An agent kept is read back as it was: written, read as the file is and made sound.
    #[test]
    fn an_agent_survives_save_and_load(agent in agents()) {
        let written = serde_json::to_string(&json!({"agents": [agent], "next": 3})).unwrap();
        let read: serde_json::Value = serde_json::from_str(&written).unwrap();
        let back = sound_agents(read["agents"].as_array().cloned().unwrap_or_default());
        prop_assert_eq!(back, vec![agent]);
    }

    /// Whatever a file holds, reading it never fails, and what's read is sound: read again, the same.
    #[test]
    fn any_file_reads_to_sound_agents(text in "\\PC{0,300}") {
        let values: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let once = sound_agents(values);
        let again = sound_agents(once.iter().map(|a| serde_json::to_value(a).unwrap()).collect());
        prop_assert_eq!(once, again);
    }
}
