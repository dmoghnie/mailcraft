//! Always allow's settings (design C): the rules that let MailCraft's own AI make one kind of
//! reversible change without asking (`crate::allowing`), and the switch that pauses them. Only
//! the person changes them: the commands are in `crate::agents::PERSON_ONLY`, so no outside
//! agent, script or the assistant itself can grant it anything. The rules follow the accounts
//! and automations they name: a removed account leaves them, a renamed automation keeps its
//! rules, and a deleted one loses them.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::allowing::{self, ALWAYS_ASKED, AllowSource, Allowable};
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI settings";
/// The most accounts one command may name (more than anyone sets up).
const ACCOUNTS_GIVEN_MOST: usize = 1000;

impl Session {
    /// The rules as they are now, each with how the settings list it.
    fn always_shown(&self) -> Value {
        let name_of = |id: &str| self.account(id).map_or_else(|| id.to_string(), |a| a.config.email.clone());
        let rules: Vec<Value> = self
            .prefs
            .ai
            .always
            .iter()
            .map(|r| {
                let mut v = serde_json::to_value(r).unwrap_or_default();
                v["label"] = json!(r.label(name_of));
                v
            })
            .collect();
        json!({"rules": rules, "paused": self.prefs.ai.always_paused, "alwaysAsked": ALWAYS_ASKED})
    }

    /// Account `id`, removed, taken out of every rule.
    pub(crate) fn always_forget_account(&mut self, id: &str) {
        self.prefs.ai.always = allowing::without_account(&self.prefs.ai.always, id);
    }

    /// Automation `was` renamed `now`: its rules carried over.
    pub(crate) fn always_rename_automation(&mut self, was: &str, now: &str) {
        if was != now {
            self.prefs.ai.always = allowing::with_automation_renamed(&self.prefs.ai.always, was, now);
        }
    }

    /// Automation `name`, deleted, with its rules.
    pub(crate) fn always_forget_automation(&mut self, name: &str) {
        self.prefs.ai.always = allowing::without_automation(&self.prefs.ai.always, name);
    }

    /// Agent `id`, deleted, with its rules.
    pub(crate) fn always_forget_agent(&mut self, id: &str) {
        self.prefs.ai.always = allowing::without_agent(&self.prefs.ai.always, id);
    }

    /// The accounts `v` names in `accounts`: a list of ids, or `"all"` for every account there is
    /// now (an account added later isn't covered). With `known`, each must be an account.
    fn always_accounts(&self, v: &Value, known: bool) -> Result<BTreeSet<String>, CmdError> {
        let given: Vec<String> = match v.get("accounts") {
            Some(Value::String(s)) if s == "all" => self.accounts.iter().map(|a| a.config.id.clone()).collect(),
            Some(Value::Array(list)) if list.len() <= ACCOUNTS_GIVEN_MOST => {
                list.iter().map(|a| a.as_str().map(str::to_string)).collect::<Option<_>>().ok_or_else(accounts_said)?
            }
            _ => return Err(accounts_said()),
        };
        if known && let Some(stray) = given.iter().find(|id| self.account(id).is_none()) {
            return Err(CmdError::Params(format!("no account `{stray}`")));
        }
        Ok(given.into_iter().collect())
    }

    /// Where `v` says the rule applies: chats (none given), or an automation kept (with `known`).
    fn always_source(&mut self, v: &Value, known: bool) -> Result<AllowSource, CmdError> {
        let source = match v.get("source") {
            None | Some(Value::Null) => AllowSource::Chats,
            Some(s) => serde_json::from_value(s.clone()).map_err(|_| {
                CmdError::Params(
                    "`source` is {\"kind\": \"chats\"}, {\"kind\": \"automation\", \"name\": string}, {\"kind\": \"agent\", \"id\": string} or {\"kind\": \"outsideAgents\"}".into(),
                )
            })?,
        };
        if let (true, AllowSource::Agent { id }) = (known, &source) {
            self.agents_load();
            if self.agent(id).is_none_or(|a| a.built_in()) {
                return Err(CmdError::Params(format!(
                    "no agent {}: the Assistant's rules are those of chats",
                    id.chars().take(40).collect::<String>()
                )));
            }
        }
        if let (true, AllowSource::Automation { name }) = (known, &source) {
            self.automations_load();
            if !self.ai.assistant.automations().iter().any(|a| a.name == *name) {
                return Err(CmdError::Params(format!("no automation named {name}")));
            }
        }
        Ok(source)
    }
}

fn accounts_said() -> CmdError {
    CmdError::Params("`accounts` is a list of account ids, or \"all\" for every account there is now".into())
}

/// The change `v` names in `action`: its kind as a word, or `{"kind": …}`. An MCP server's tool
/// needn't say its `shape`: a rule made is for the tool as it stands.
fn action_of(v: &Value) -> Result<Allowable, CmdError> {
    let mut action = match v.get("action") {
        Some(Value::String(kind)) => json!({"kind": kind}),
        Some(a @ Value::Object(_)) => a.clone(),
        _ => return Err(CmdError::Params("`action` is required".into())),
    };
    if action["kind"] == "mcpTool" && action.get("shape").is_none() {
        action["shape"] = json!("-");
    }
    serde_json::from_value(action).map_err(|_| {
        CmdError::Params(
            "Always allow covers only changes Undo puts back (moveMessages, markRead, flag, categorize, followUp, draft, fileDocuments, addTask, changeTask, or {\"kind\": \"command\", \"id\": string}) and one tool of an MCP server ({\"kind\": \"mcpTool\", \"server\": string, \"tool\": string})"
                .into(),
        )
    })
}

/// `assistant.allow`: a rule made, joined to, or (with `on` false) forgotten.
fn allow(s: &mut Session, v: &Value) -> CmdResult {
    let action = action_of(v)?;
    let on = p::bool(v, "on").unwrap_or(true);
    let accounts = s.always_accounts(v, on)?;
    let source = s.always_source(v, on)?;
    // An MCP server's tool, named by the person: the tool as it and its server stand now.
    let action = match action {
        Allowable::McpTool { server, tool, .. } if on => s.mcp_rule_as_it_stands(&server, &tool).ok_or_else(|| {
            CmdError::Params(format!(
                "no MCP server {} lists a tool {}",
                server.chars().take(40).collect::<String>(),
                tool.chars().take(64).collect::<String>()
            ))
        })?,
        other => other,
    };
    let rules = if on {
        // A command: one MailCraft's AI may run whose change Always allow may cover
        // (`crate::allowing::reach::coverable`): never a delete, Junk Email, an event or a contact.
        if let Allowable::Command { id } = &action
            && !s.registry().get(id).is_some_and(|spec| allowing::reach::coverable(spec) && s.agent_command(spec.id).is_ok())
        {
            return Err(CmdError::Params(format!(
                "running {id} can't be always allowed: only commands MailCraft's AI may run that Undo puts back, and that don't delete, report junk, or change an event or a contact"
            )));
        }
        allowing::with_allowed(&s.prefs.ai.always, &action, &accounts, &source, s.clock.now).map_err(CmdError::Params)?
    } else {
        allowing::without_allowed(&s.prefs.ai.always, &action, &accounts, &source)
    };
    s.prefs.ai.always = rules;
    Ok(s.always_shown())
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("assistant.allow", "Always allow a change by MailCraft's AI", WHERE, allow).params(
            r#"{"action": "moveMessages"|"markRead"|"flag"|"categorize"|"followUp"|"draft"|"fileDocuments"|"addTask"|"changeTask"|{"kind": "command", "id": string} (a command run_command proposes, Undo puts back)|{"kind": "mcpTool", "server": string, "tool": string} (one tool of an MCP server, as it stands: called without asking), "accounts": [string] (account ids) or "all" (every account there is now; one added later isn't covered), "source"?: {"kind": "chats"} or {"kind": "automation", "name": string} or {"kind": "agent", "id": string} (every conversation of that agent) or {"kind": "outsideAgents"} (AI agents outside MailCraft; none: chats), "on"?: bool (false: no longer allowed for those accounts; none: true)} (only changes Undo puts back; sending, deleting, moving to Junk Email, rules and settings are always asked, and so is anything started by arriving mail)"#,
        ),
        CommandSpec::new("assistant.allowed", "Show what MailCraft's AI may do without asking", WHERE, |s, _| Ok(s.always_shown())),
        CommandSpec::new("assistant.allowPause", "Pause Always allow", WHERE, |s, v| {
            s.prefs.ai.always_paused = p::bool(v, "on").unwrap_or(!s.prefs.ai.always_paused);
            Ok(json!({"paused": s.prefs.ai.always_paused}))
        })
        .params(r#"{"on"?: bool (true: every change is asked, the rules kept; none: switch)}"#),
    ]
}

#[cfg(test)]
mod tests;
