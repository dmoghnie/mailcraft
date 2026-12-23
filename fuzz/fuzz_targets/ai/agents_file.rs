//! MailCraft's agents, as they're kept (`ai-agents.json`, opened): whatever the file says, it's
//! read without a crash, every agent within its caps and none of an id twice; what's read is
//! written and read back the same; and giving the automations their agents from it never makes
//! two of one id, nor more than are kept.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_engine::blueprints::{
    self, ABOUT_MOST, AGENTS_MOST, Agent, INSTRUCTIONS_MOST, NAME_MOST, NAMES_MOST, Only, SEATS_MOST, SEND_GRANTS_MOST, Trigger,
};

/// Whether `only` names no more than a grant lists.
fn capped(only: &Only<String>) -> bool {
    match only {
        Only::All => true,
        Only::These(names) => names.len() <= NAMES_MOST && names.iter().all(|n| !n.is_empty()),
    }
}

fn sound(a: &Agent) -> bool {
    let name = a.name.chars().count();
    blueprints::id_ok(&a.id)
        && a.rev >= 1
        && (1..=NAME_MOST).contains(&name)
        && !a.name.chars().any(char::is_control)
        && a.about.chars().count() <= ABOUT_MOST
        && a.instructions.chars().count() <= INSTRUCTIONS_MOST
        && capped(&a.accounts)
        && capped(&a.grants.folders)
        && capped(&a.grants.secrets)
        && capped(&a.grants.mcp)
        && a.grants.chrome.sites.len() <= NAMES_MOST
        && a.grants.send.len() <= SEND_GRANTS_MOST
        && a.grants.send.iter().all(|g| g.recipients.len() <= NAMES_MOST && g.thread_ids.len() <= NAMES_MOST)
        && a.channels.len() <= SEATS_MOST
}

fn unique(agents: &[Agent]) -> bool {
    agents.iter().enumerate().all(|(i, a)| agents.iter().skip(i + 1).all(|b| a.id != b.id))
}

fuzz_target!(|data: &[u8]| {
    let Some((agents, next)) = blueprints::from_bytes(data) else { return };
    assert!(agents.len() <= AGENTS_MOST && agents.iter().all(sound) && unique(&agents));
    let written = serde_json::to_vec(&serde_json::json!({"agents": agents, "next": next}));
    let back = written.ok().and_then(|bytes| blueprints::from_bytes(&bytes));
    assert_eq!(back, Some((agents.clone(), next)), "written and read back the same");
    // Automations named after what the file holds, one naming an agent that's gone: adopted,
    // each has an agent, none of an id twice, and doing it again changes nothing.
    let mut triggers: Vec<Trigger> = agents.iter().take(8).map(|a| Trigger { name: a.name.clone(), agent: None, plugin: None }).collect();
    triggers.push(Trigger { name: "Gone".into(), agent: Some("a7".into()), plugin: None });
    triggers.push(Trigger { name: "Assistant".into(), agent: None, plugin: Some("pack".into()) });
    for reset in [false, true] {
        let adopted = blueprints::adopt(agents.clone(), next, &triggers, reset, 0);
        assert!(adopted.agents.len() <= AGENTS_MOST.max(agents.len()) && unique(&adopted.agents) && adopted.agents.iter().all(sound));
        let linked: Vec<Trigger> = triggers
            .iter()
            .map(|t| Trigger {
                agent: adopted.links.iter().find(|(name, _)| *name == t.name).map(|(_, id)| id.clone()).or_else(|| t.agent.clone()),
                ..t.clone()
            })
            .collect();
        let again = blueprints::adopt(adopted.agents.clone(), adopted.next, &linked, reset, 0);
        assert!(again.made == 0 && again.agents == adopted.agents, "done again, nothing changes");
    }
});
