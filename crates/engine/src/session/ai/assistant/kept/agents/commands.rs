//! The agents' commands. `agent.list` reads. What makes an agent, changes one, widens what one
//! may do or deletes one is the person's alone (`crate::agents::PERSON_ONLY`, and the `agent.`
//! prefix in `crate::allowing::reach::PERSON_PREFIXES`): `agent.save`, `agent.grant`,
//! `agent.delete`, and resuming one with `agent.turn`. Neither an outside agent, a script nor
//! MailCraft's own assistant can reach them. What only narrows or stops isn't: `agent.revoke`,
//! and pausing with `agent.turn`.

use serde_json::{Value, json};

use super::{AgentBox, AgentEdit, Grant};
use crate::blueprints::{Agent, AgentTools, Only};
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

/// The most names one `agent.save` lists for a grant: more is junk.
const GIVEN_MOST: usize = 1000;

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

/// `v[k]` as text, where it's given.
fn text(v: &Value, k: &str) -> Result<Option<String>, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(x)) => Ok(Some(x.clone())),
        Some(_) => Err(CmdError::Params(format!("`{k}` is a string"))),
    }
}

/// `v` as a grant's names: `"all"` (whatever the settings allow) or a list of them.
fn only(v: Option<&Value>, k: &str) -> Result<Option<Only<String>>, CmdError> {
    let said = || CmdError::Params(format!("`{k}` is a list of names, or \"all\" for whatever the settings allow"));
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(all)) if all == "all" => Ok(Some(Only::All)),
        Some(Value::Array(list)) if list.len() <= GIVEN_MOST => {
            let names: Option<std::collections::BTreeSet<String>> = list.iter().map(|n| n.as_str().map(str::to_string)).collect();
            names.map(|names| Some(Only::These(names))).ok_or_else(said)
        }
        Some(_) => Err(said()),
    }
}

/// What `agent.save` was called with.
fn edit_of(v: &Value) -> Result<AgentEdit, CmdError> {
    let tools = match text(v, "tools")?.as_deref() {
        None => None,
        Some("all") => Some(AgentTools::All),
        Some("reads") => Some(AgentTools::Reads),
        Some(_) => return Err(CmdError::Params("`tools` is \"all\" or \"reads\"".into())),
    };
    let profile = match v.get("profile") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(id)) => Some(Some(id.clone()).filter(|id| !id.trim().is_empty())),
        Some(_) => return Err(CmdError::Params("`profile` is a model profile's id, or null for the one chat work goes to".into())),
    };
    let grants = match v.get("grants") {
        None | Some(Value::Null) => &Value::Null,
        Some(g @ Value::Object(_)) => g,
        Some(_) => return Err(CmdError::Params("`grants` is {\"folders\", \"secrets\", \"mcp\", \"web\"}".into())),
    };
    let web = match grants.get("web") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(_) => return Err(CmdError::Params("`grants.web` is true or false".into())),
    };
    Ok(AgentEdit {
        name: text(v, "name")?,
        about: text(v, "about")?,
        instructions: text(v, "instructions")?,
        profile,
        tools,
        accounts: only(v.get("accounts"), "accounts")?,
        folders: only(grants.get("folders"), "grants.folders")?,
        secrets: only(grants.get("secrets"), "grants.secrets")?,
        mcp: only(grants.get("mcp"), "grants.mcp")?,
        web,
    })
}

/// An agent as the commands that change one answer it: never its instructions.
fn changed(a: &Agent) -> Value {
    json!({"id": a.id, "name": a.name, "about": a.about, "rev": a.rev})
}

/// The proposal `agent.save` says the agent is made from: its chat and its call.
fn proposal_of(v: &Value) -> Result<Option<(String, String)>, CmdError> {
    let named = |p: &Value, k: &str| p.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    match v.get("proposal") {
        None | Some(Value::Null) => Ok(None),
        Some(p) => match (named(p, "chat"), named(p, "call")) {
            (Some(chat), Some(call)) => Ok(Some((chat, call))),
            _ => Err(CmdError::Params("`proposal` is {\"chat\": string, \"call\": string}".into())),
        },
    }
}

fn save(s: &mut Session, v: &Value) -> CmdResult {
    let id = text(v, "id")?;
    let proposal = proposal_of(v)?;
    let agent = s.agent_save(id.as_deref(), edit_of(v)?)?;
    // A new one made from a card's Review first settles that card.
    if let (None, Some((chat, call))) = (&id, proposal) {
        s.agent_proposal_reviewed(&agent, &chat, &call);
    }
    Ok(changed(&agent))
}

/// `agent.grant` (`on`) and `agent.revoke`.
fn grant(s: &mut Session, v: &Value, on: bool) -> CmdResult {
    let id = p::req_str(v, "id")?.to_string();
    // A rule of what it's always allowed, forgotten: made only from a card, or AI settings.
    if !on && p::str(v, "kind") == Some("always") {
        let action = serde_json::from_value(match v.get("action") {
            Some(Value::String(kind)) => json!({"kind": kind}),
            Some(a) => a.clone(),
            None => Value::Null,
        })
        .map_err(|_| CmdError::Params("`action` is the change always allowed, as assistant.allowed lists it".into()))?;
        let forgotten = s.agent_forget_always(&id, &action, p::str(v, "trigger"))?;
        return Ok(json!({"id": id, "revoked": forgotten}));
    }
    let before = s.agent(&id).map(|a| a.grants);
    let grant = Grant::of(p::req_str(v, "kind")?, p::str(v, "name")).map_err(CmdError::Params)?;
    let agent = s.agent_grant(&id, &grant, on)?;
    let mut answer = changed(&agent);
    if !on {
        answer["revoked"] = json!(before.is_some_and(|g| g != agent.grants));
    }
    Ok(answer)
}

pub(in crate::session::ai::assistant) fn agent_commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("agent.list", "List the agents of MailCraft's AI", WHERE, |s: &mut Session, _| {
            let boxes = s.agent_boxes();
            Ok(json!({"agents": boxes.iter().map(listed).collect::<Vec<_>>(), "locked": s.agents_locked(), "reset": s.agents_reset()}))
        })
        .params(r#"{} → {"agents": [{"id", "name", "about", "state": "needsYou"|"working"|"failed"|"idle"|"paused", "running", "waiting", "done" (its conversations, by how each stands), "decisions", "nextRun", "last", "profile", "costToday", "triggers", "conversations", "grants" (null: whatever the settings allow)}]} (the Assistant first: every chat begun by hand is its)"#),
        CommandSpec::new("agent.save", "Make or change an agent of MailCraft's AI", WHERE, save)
        .params(r#"{"id"?: string (from agent.list, not the Assistant's; none: a new agent, which reads no account and is granted nothing but what's given here), "name"?: string (1 to 60 characters, one line, each agent's own; required for a new one), "about"?: string (what it's for, in a line), "instructions"?: string (what its model is told in every conversation), "profile"?: string|null (the model it asks; null: the one chat work goes to), "tools"?: "all"|"reads", "accounts"?: [string]|"all" (the accounts whose mail it may read), "grants"?: {"folders"?: [string]|"all" (ids from ai.saveFolders), "secrets"?: [string]|"all" (names), "mcp"?: [string]|"all" (MCP servers' names), "web"?: bool}, "proposal"?: {"chat": string, "call": string} (a new agent made from the card MailCraft's AI proposed it on, looked at first in the editor: that card is settled as done, and the schedule it proposed is kept as the agent's trigger)} (what's given changes, the rest stays; its rev goes up by one where what a reply goes by changed: its conversations pick that up at their next reply, and a grant at their next tool call)"#),
        CommandSpec::new("agent.delete", "Delete an agent of MailCraft's AI", WHERE, |s: &mut Session, v| {
            let id = p::req_str(v, "id")?.to_string();
            let triggers = s.agent_delete(&id)?;
            Ok(json!({"deleted": id, "triggers": triggers}))
        })
        .params(r#"{"id": string (not the Assistant's)} (its triggers and what it was always allowed go with it; its conversations are kept, as the Assistant's. This can't be undone)"#),
        CommandSpec::new("agent.turn", "Pause or resume an agent of MailCraft's AI", WHERE, |s: &mut Session, v| {
            let id = p::req_str(v, "id")?.to_string();
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` (bool) is required".into()))?;
            s.agent_turn(&id, on)?;
            Ok(json!({"id": id, "on": on}))
        })
        .params(r#"{"id": string (not the Assistant's), "on": bool (false: paused, none of its triggers run; true: they run for times from now on)} (its conversations open and can be written in either way)"#),
        CommandSpec::new("agent.grant", "Grant an agent of MailCraft's AI something", WHERE, |s: &mut Session, v| grant(s, v, true))
        .params(r#"{"id": string, "kind": "folder"|"secret"|"mcp"|"web", "name"?: string (a folder's id, a secret's name, an MCP server's name; none for the web)} (one AI settings hold: a grant never widens a setting)"#),
        CommandSpec::new("agent.revoke", "Take a grant away from an agent of MailCraft's AI", WHERE, |s: &mut Session, v| grant(s, v, false))
        .params(r#"{"id": string, "kind": "folder"|"secret"|"mcp"|"web", "name"?: string} or {"id": string, "kind": "always", "action": string|{"kind": …} (as assistant.allowed lists it), "trigger"?: string (a trigger of it, for that trigger's rule; none: the agent's own)} (its conversations' next use of it is refused, a reply under way too; Undo puts it back, the person's alone)"#),
    ]
}
