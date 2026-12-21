//! The agents' commands. `agent.list` reads; `agent.save` changes an agent, and what creates an
//! agent or widens what one may do is the person's alone (`crate::agents::PERSON_ONLY`, and the
//! `agent.` prefix in `crate::allowing::reach::PERSON_PREFIXES`): neither an outside agent nor
//! MailCraft's own assistant can reach it. Here `agent.save` renames an agent and says what it's
//! for; `agent.grant` and `agent.delete` are named person-only already, before they exist, so
//! neither can arrive reachable.

use serde_json::{Value, json};

use super::AgentBox;
use crate::blueprints::Only;
use crate::{CmdError, CommandSpec, Session, p};

const WHERE: &str = "AI assistant";

/// How many `only` names, for a list that says a count: none where it's whatever the settings
/// allow.
fn named(only: &Only<String>) -> Value {
    match only {
        Only::All => Value::Null,
        Only::These(names) => json!(names.len()),
    }
}

/// An agent as `agent.list` answers it: what its box says. Its instructions and the people its
/// send grants name aren't in it.
fn listed(b: &AgentBox) -> Value {
    let a = &b.agent;
    let accounts = match &a.accounts {
        Only::All => Value::Null,
        Only::These(ids) => json!(ids),
    };
    json!({
        "id": a.id,
        "rev": a.rev,
        "name": a.name,
        "about": b.purpose,
        "state": b.state,
        "running": b.running,
        "waiting": b.waiting,
        "done": b.done,
        "decisions": b.decisions,
        "nextRun": b.next_run,
        "onArrival": b.on_arrival,
        "last": b.last,
        "profile": b.profile,
        "costToday": b.cost_today,
        "off": a.off,
        "pluginOff": b.plugin_off,
        "triggers": b.triggers,
        "conversations": b.counted().map(|i| &i.chat).collect::<Vec<_>>(),
        "grants": {
            "accounts": accounts,
            "folders": named(&a.grants.folders),
            "secrets": named(&a.grants.secrets),
            "mcp": named(&a.grants.mcp),
            "web": a.grants.web,
            "chrome": a.grants.chrome.may_use,
            "send": a.grants.send.len(),
        },
    })
}

pub(in crate::session::ai::assistant) fn agent_commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("agent.list", "List the agents of MailCraft's AI", WHERE, |s: &mut Session, _| {
            let boxes = s.agent_boxes();
            Ok(json!({"agents": boxes.iter().map(listed).collect::<Vec<_>>(), "locked": s.agents_locked(), "reset": s.agents_reset()}))
        })
        .params(r#"{} → {"agents": [{"id", "name", "about", "state": "needsYou"|"working"|"failed"|"idle"|"paused", "running", "waiting", "done" (its conversations, by how each stands), "decisions", "nextRun", "last", "profile", "costToday", "triggers", "conversations", "grants" (null: whatever the settings allow)}]} (the Assistant first: every chat begun by hand is its)"#),
        CommandSpec::new("agent.save", "Rename an agent, or say what it's for", WHERE, |s: &mut Session, v| {
            let id = p::req_str(v, "id")?.to_string();
            let text = |k: &str| match v.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(x)) => Ok(Some(x.as_str())),
                Some(_) => Err(CmdError::Params(format!("`{k}` is a string"))),
            };
            let agent = s.agent_save(&id, text("name")?, text("about")?)?;
            Ok(json!({"id": agent.id, "name": agent.name, "about": agent.about, "rev": agent.rev}))
        })
        .params(r#"{"id": string (from agent.list; not the Assistant's), "name"?: string (1 to 60 characters, one line, each agent's own), "about"?: string (what it's for, in a line)} (what's given changes, the rest stays; its rev goes up by one)"#),
    ]
}
