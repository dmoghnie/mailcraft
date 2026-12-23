//! Making, changing and deleting an agent, pausing it, and giving or taking away one of its
//! grants. Only the person makes an agent, changes one, widens what one may do or deletes one
//! (`agent.save`, `agent.grant`, `agent.delete`, and `agent.turn` on); what only narrows or
//! stops is anyone's to ask for (`agent.revoke`, `agent.turn` off).
//!
//! A save that changes what a reply goes by raises the agent's `rev`, which is how its
//! conversations know to say so (`applying.rs`). A change to its grants alone doesn't: grants
//! are read at every use, so there's no reply they'd be stale in.
//!
//! The Assistant is built in: it isn't saved, paused or deleted here. An agent a plugin brought
//! isn't deleted here either: it goes with its plugin's automation.

use std::collections::BTreeSet;

use serde_json::json;

use super::super::super::automations::Automation;
use crate::allowing::{self, AllowRule, AllowSource, Allowable};
use crate::blueprints::{self, AGENTS_MOST, ASSISTANT_ID, Agent, AgentOrigin, AgentTools, GrantPart, Grants, Only};
use crate::session::Undo;
use crate::{CmdError, CmdResult, Session};

/// What `agent.save` changes of an agent: each part where it's given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::session::ai::assistant) struct AgentEdit {
    pub(in crate::session::ai::assistant) name: Option<String>,
    pub(in crate::session::ai::assistant) about: Option<String>,
    pub(in crate::session::ai::assistant) instructions: Option<String>,
    /// The model profile it asks; `Some(None)`: the one chat work goes to.
    pub(in crate::session::ai::assistant) profile: Option<Option<String>>,
    pub(in crate::session::ai::assistant) tools: Option<AgentTools>,
    pub(in crate::session::ai::assistant) accounts: Option<Only<String>>,
    pub(in crate::session::ai::assistant) folders: Option<Only<String>>,
    pub(in crate::session::ai::assistant) secrets: Option<Only<String>>,
    pub(in crate::session::ai::assistant) mcp: Option<Only<String>>,
    pub(in crate::session::ai::assistant) web: Option<bool>,
}

/// One thing an agent is granted: a kind of it, and which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::session::ai::assistant) enum Grant {
    /// A folder to save files into, by its id.
    Folder(String),
    /// A secret its scripts may use, by name.
    Secret(String),
    /// An MCP server, by name.
    Mcp(String),
    /// Searching the web and reading pages.
    Web,
}

impl Grant {
    /// The grant `kind` and `name` say, or why they say none.
    pub(in crate::session::ai::assistant) fn of(kind: &str, name: Option<&str>) -> Result<Grant, String> {
        let named = || name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).ok_or_else(|| format!("`name` says which {kind}"));
        match kind {
            "folder" => named().map(Grant::Folder),
            "secret" => named().map(Grant::Secret),
            "mcp" => named().map(Grant::Mcp),
            "web" => Ok(Grant::Web),
            _ => Err("`kind` is \"folder\", \"secret\", \"mcp\" or \"web\"".into()),
        }
    }
}

/// Why `name` can't be granted: AI settings hold no such thing (`what`: its kind, in words).
fn not_held(what: &str, name: &str) -> String {
    format!("no {what} {name}: AI settings hold the ones there are")
}

fn no_agent(id: &str) -> CmdError {
    CmdError::Params(format!("no agent {}", id.chars().take(40).collect::<String>()))
}

impl Session {
    /// The names `only` holds, each one of `known` (the accounts there are, or what the settings
    /// hold of a kind), or which isn't: said as `missing` says it of that name.
    fn grant_known(only: Only<String>, known: &BTreeSet<String>, missing: impl Fn(&str) -> String) -> Result<Only<String>, CmdError> {
        let only = blueprints::checked_names(only).map_err(CmdError::Params)?;
        if let Only::These(names) = &only
            && let Some(stray) = names.iter().find(|n| !known.contains(*n))
        {
            return Err(CmdError::Params(missing(&stray.chars().take(40).collect::<String>())));
        }
        Ok(only)
    }

    /// What the settings hold that an agent can be granted: the folders' ids, the secrets'
    /// names and the MCP servers' names.
    fn grantable(&self) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
        let ai = &self.prefs.ai;
        (
            ai.save_folders.iter().map(|f| f.id.clone()).collect(),
            ai.secrets.iter().map(|k| k.name.clone()).collect(),
            ai.mcp.iter().map(|m| m.name.clone()).collect(),
        )
    }

    /// `old` changed as `edit` says, each part checked: its name its own, its model one set
    /// up, its accounts ones there are, its grants things the settings hold.
    fn agent_edited(&self, old: &Agent, edit: AgentEdit, others: &[Agent]) -> Result<Agent, CmdError> {
        let (name, about) =
            blueprints::checked(edit.name.as_deref().unwrap_or(&old.name), edit.about.as_deref().unwrap_or(&old.about)).map_err(CmdError::Params)?;
        if blueprints::name_taken(others, &name, Some(&old.id)) {
            return Err(CmdError::Params(format!("an agent named {name} is kept already")));
        }
        let instructions = match &edit.instructions {
            Some(text) => blueprints::checked_instructions(text).map_err(CmdError::Params)?,
            None => old.instructions.clone(),
        };
        let profile = match edit.profile {
            Some(Some(id)) if self.prefs.ai.profile(&id).is_none() => return Err(CmdError::Params(format!("no model profile {id}"))),
            Some(profile) => profile,
            None => old.profile.clone(),
        };
        let accounts = match edit.accounts {
            Some(only) => {
                let known: BTreeSet<String> = self.accounts.iter().map(|a| a.config.id.clone()).collect();
                Self::grant_known(only, &known, |id| format!("no account {id}"))?
            }
            None => old.accounts.clone(),
        };
        let (folders, secrets, servers) = self.grantable();
        let grants = Grants {
            folders: edit.folders.map_or_else(
                || Ok(old.grants.folders.clone()),
                |only| Self::grant_known(only, &folders, |id| not_held("folder granted with id", id)),
            )?,
            secrets: edit
                .secrets
                .map_or_else(|| Ok(old.grants.secrets.clone()), |only| Self::grant_known(only, &secrets, |name| not_held("secret named", name)))?,
            mcp: edit
                .mcp
                .map_or_else(|| Ok(old.grants.mcp.clone()), |only| Self::grant_known(only, &servers, |name| not_held("MCP server named", name)))?,
            web: edit.web.unwrap_or(old.grants.web),
            ..old.grants.clone()
        };
        Ok(Agent { name, about, instructions, profile, tools: edit.tools.unwrap_or(old.tools), accounts, grants, ..old.clone() })
    }

    /// The agents as `list`, kept: put back as they were where they can't be written.
    fn agents_put(&mut self, list: Vec<Agent>, next: u32) -> Result<(), CmdError> {
        let agents = &mut self.ai.assistant.agents;
        let before = (std::mem::replace(&mut agents.list, list), std::mem::replace(&mut agents.next, next));
        if let Err(e) = self.agents_write() {
            let agents = &mut self.ai.assistant.agents;
            (agents.list, agents.next) = before;
            return Err(e);
        }
        Ok(())
    }

    /// Agent `id` changed as `edit` says, or with no `id` a new one made (its name given): kept.
    /// Its `rev` goes up where what a reply goes by changed. The agent as it is now.
    pub(in crate::session::ai::assistant) fn agent_save(&mut self, id: Option<&str>, edit: AgentEdit) -> Result<Agent, CmdError> {
        self.agents_load();
        if id == Some(ASSISTANT_ID) {
            return Err(CmdError::Disabled("the Assistant is built in: its model, accounts and instructions are AI settings'".into()));
        }
        let (list, next) = (self.ai.assistant.agents.list.clone(), self.ai.assistant.agents.next);
        let now = self.clock.now;
        let (old, made) = match id {
            Some(id) => (list.iter().find(|a| a.id == id).cloned().ok_or_else(|| no_agent(id))?, false),
            None => {
                if list.len() >= AGENTS_MOST {
                    return Err(CmdError::Failed(format!("at most {AGENTS_MOST} agents are kept: delete one first")));
                }
                if edit.name.is_none() {
                    return Err(CmdError::Params("`name` is required for a new agent".into()));
                }
                (Agent::made(format!("a{}", next.max(1)), String::new(), now), true)
            }
        };
        let edited = self.agent_edited(&old, edit, &list)?;
        if !made && edited == old {
            return Ok(old);
        }
        // Its grants alone changed: no reply goes by another definition for it.
        let new = if made {
            edited
        } else if edited.same_definition(&old) {
            Agent { rev: old.rev, updated: old.updated, ..edited }
        } else {
            Agent { rev: old.rev.saturating_add(1), updated: now, ..edited }
        };
        let (list, next) = if made {
            (list.into_iter().chain([new.clone()]).collect(), next.max(1).saturating_add(1))
        } else {
            (list.into_iter().map(|a| if a.id == new.id { new.clone() } else { a }).collect(), next)
        };
        self.agents_put(list, next)?;
        Ok(new)
    }

    /// Agent `id`, just made from the card chat `chat` proposed, says so: where it came from.
    /// Kept as it was where that can't be written.
    pub(in crate::session::ai::assistant) fn agent_from_card(&mut self, id: &str, chat: &str) {
        let (list, next) = (self.ai.assistant.agents.list.clone(), self.ai.assistant.agents.next);
        let from_card = |a: &Agent| if a.id == id { Agent { origin: AgentOrigin::Card { chat: chat.to_string() }, ..a.clone() } } else { a.clone() };
        if let Err(e) = self.agents_put(list.iter().map(from_card).collect(), next) {
            log::info!("an agent made from a card is kept as the person's own: {e}");
        }
    }

    /// Agent `id` deleted, with its triggers and what they and it were always allowed to do.
    /// Its conversations are kept: they name an agent there no longer is, so they're the
    /// Assistant's from their next reply. The triggers that went, by name.
    pub(in crate::session::ai::assistant) fn agent_delete(&mut self, id: &str) -> Result<Vec<String>, CmdError> {
        self.agents_load();
        if id == ASSISTANT_ID {
            return Err(CmdError::Disabled("the Assistant is built in: it can't be deleted".into()));
        }
        let (list, next) = (self.ai.assistant.agents.list.clone(), self.ai.assistant.agents.next);
        let agent = list.iter().find(|a| a.id == id).ok_or_else(|| no_agent(id))?;
        if matches!(agent.origin, AgentOrigin::Plugin { .. }) {
            return Err(CmdError::Disabled(format!("{} came with a plugin: turn the plugin off, or remove it, in AI settings", agent.name)));
        }
        let automations = self.ai.assistant.automations.list().to_vec();
        let (gone, left): (Vec<Automation>, Vec<Automation>) = automations.iter().cloned().partition(|a| a.agent.as_deref() == Some(id));
        if !gone.is_empty() {
            self.automations_put(left)?;
        }
        if let Err(e) = self.agents_put(list.into_iter().filter(|a| a.id != id).collect(), next) {
            // Its triggers stay with it.
            if !gone.is_empty()
                && let Err(back) = self.automations_put(automations)
            {
                log::warn!("an agent's triggers couldn't be put back: {back}");
            }
            return Err(e);
        }
        for a in &gone {
            self.always_forget_automation(&a.name);
        }
        self.always_forget_agent(id);
        Ok(gone.into_iter().map(|a| a.name).collect())
    }

    /// Agent `id` paused (none of its triggers run) or resumed (they run for times from now
    /// on). Its conversations open and can be written in either way.
    pub(in crate::session::ai::assistant) fn agent_turn(&mut self, id: &str, on: bool) -> Result<(), CmdError> {
        self.agents_load();
        if id == ASSISTANT_ID {
            return Err(CmdError::Disabled("the Assistant is built in: it has no triggers to pause".into()));
        }
        let (list, next) = (self.ai.assistant.agents.list.clone(), self.ai.assistant.agents.next);
        let old = list.iter().find(|a| a.id == id).ok_or_else(|| no_agent(id))?;
        if old.off != on {
            return Ok(());
        }
        let now = self.clock.now;
        let list = list.iter().map(|a| if a.id == id { Agent { off: !on, ..a.clone() } } else { a.clone() }).collect();
        self.agents_put(list, next)?;
        if on {
            // No time passed while it was paused is run for.
            let resumed = |a: &Automation| if a.agent.as_deref() == Some(id) { a.clone().running_after(now) } else { a.clone() };
            let automations = self.ai.assistant.automations.list().iter().map(resumed).collect();
            if let Err(e) = self.automations_put(automations) {
                log::warn!("a resumed agent's triggers keep their earlier times: {e}");
            }
        }
        Ok(())
    }

    /// Agent `id` given `grant` (`on`) or left without it: kept, the agent as it is now. Its
    /// `rev` stays: a grant is read at every use. Giving one is the person's alone; one taken
    /// away is put back by Undo, the person's too.
    pub(in crate::session::ai::assistant) fn agent_grant(&mut self, id: &str, grant: &Grant, on: bool) -> Result<Agent, CmdError> {
        self.agents_load();
        if id == ASSISTANT_ID {
            return Err(CmdError::Disabled("the Assistant may use what AI settings allow: change them there".into()));
        }
        let (list, next) = (self.ai.assistant.agents.list.clone(), self.ai.assistant.agents.next);
        let old = list.iter().find(|a| a.id == id).cloned().ok_or_else(|| no_agent(id))?;
        let (folders, secrets, servers) = self.grantable();
        let held = |only: &Only<String>, name: &str, known: BTreeSet<String>, what: &str| -> Result<Only<String>, CmdError> {
            if !on {
                return Ok(only.without(name, known));
            }
            if !known.contains(name) {
                return Err(CmdError::Params(format!(
                    "no {what} {}: AI settings hold the ones there are",
                    name.chars().take(40).collect::<String>()
                )));
            }
            blueprints::checked_names(only.with(name)).map_err(CmdError::Params)
        };
        let g = &old.grants;
        let grants = match grant {
            Grant::Folder(name) => Grants { folders: held(&g.folders, name, folders, "folder granted with id")?, ..g.clone() },
            Grant::Secret(name) => Grants { secrets: held(&g.secrets, name, secrets, "secret named")?, ..g.clone() },
            Grant::Mcp(name) => Grants { mcp: held(&g.mcp, name, servers, "MCP server named")?, ..g.clone() },
            Grant::Web => Grants { web: on, ..g.clone() },
        };
        if grants == old.grants {
            return Ok(old);
        }
        let was = match grant {
            Grant::Folder(_) => GrantPart::Folders(g.folders.clone()),
            Grant::Secret(_) => GrantPart::Secrets(g.secrets.clone()),
            Grant::Mcp(_) => GrantPart::Mcp(g.mcp.clone()),
            Grant::Web => GrantPart::Web(g.web),
        };
        let new = Agent { grants, ..old };
        self.agents_put(list.into_iter().map(|a| if a.id == new.id { new.clone() } else { a }).collect(), next)?;
        if !on {
            self.remember(Undo::AgentGrant { agent: id.to_string(), was });
        }
        Ok(new)
    }

    /// Agent `id` no longer always allowed `action`, in its own conversations or (`trigger`) in
    /// the runs of that trigger of it: the rule forgotten, which Undo puts back. Whether there
    /// was one.
    pub(in crate::session::ai::assistant) fn agent_forget_always(
        &mut self,
        id: &str,
        action: &Allowable,
        trigger: Option<&str>,
    ) -> Result<bool, CmdError> {
        self.agents_load();
        if self.agent(id).is_none_or(|a| a.built_in()) {
            return Err(no_agent(id));
        }
        let source = match trigger {
            None => AllowSource::Agent { id: id.to_string() },
            Some(name) => {
                let its = self.ai.assistant.automations.list().iter().any(|a| a.name == name && a.agent.as_deref() == Some(id));
                if !its {
                    return Err(CmdError::Params(format!("no trigger named {} of that agent", name.chars().take(60).collect::<String>())));
                }
                AllowSource::Automation { name: name.to_string() }
            }
        };
        let rules = self.prefs.ai.always.clone();
        let Some(rule) = rules.iter().find(|r| r.action == *action && r.source == source).cloned() else { return Ok(false) };
        self.prefs.ai.always = rules.into_iter().filter(|r| *r != rule).collect();
        self.remember(Undo::AgentGrant { agent: id.to_string(), was: GrantPart::Always(Box::new(rule)) });
        Ok(true)
    }

    /// What was taken from agent `agent` put back (Undo): that kind of grant as it `was`, where
    /// the agent is still kept.
    pub(crate) fn agent_grant_back(&mut self, agent: &str, was: GrantPart) -> CmdResult {
        self.agents_load();
        let gone = || CmdError::Failed("the agent isn't kept any more, so its grant can't be put back".into());
        if let GrantPart::Always(rule) = was {
            let AllowRule { action, accounts, source, since } = *rule;
            if self.agent(agent).is_none() {
                return Err(gone());
            }
            self.prefs.ai.always = allowing::with_allowed(&self.prefs.ai.always, &action, &accounts, &source, since).map_err(CmdError::Failed)?;
            return Ok(json!({"undone": "agent", "agent": agent}));
        }
        let (list, next) = (self.ai.assistant.agents.list.clone(), self.ai.assistant.agents.next);
        let old = list.iter().find(|a| a.id == agent).cloned().ok_or_else(gone)?;
        let g = old.grants.clone();
        let grants = match was {
            GrantPart::Folders(folders) => Grants { folders, ..g },
            GrantPart::Secrets(secrets) => Grants { secrets, ..g },
            GrantPart::Mcp(mcp) => Grants { mcp, ..g },
            GrantPart::Web(web) => Grants { web, ..g },
            GrantPart::Always(_) => g,
        };
        let new = Agent { grants, ..old };
        self.agents_put(list.into_iter().map(|a| if a.id == new.id { new.clone() } else { a }).collect(), next)?;
        Ok(json!({"undone": "agent", "agent": agent}))
    }
}
