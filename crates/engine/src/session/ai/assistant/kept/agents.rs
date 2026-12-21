//! The agents kept (issue #236, `crate::blueprints`): one document, `ai-agents.json`, sealed
//! with the chats' key where the session has the keychain (it holds instructions and, in send
//! grants, people's addresses), read the first time it's wanted, as hostile. The Assistant is
//! never in it: it always answers, from code.
//!
//! Reading them the first time is the migration: each automation kept before there were agents
//! is given one of its name, as wide as automations always were, and names it. Nothing else is
//! written: not one chat, loop or Always allow rule. A chat's agent is found each time
//! (`resolving.rs`), and what the Agents board says of each agent is read from what's kept
//! (`reading.rs`).
//!
//! What can go wrong, and what's done:
//! - The automations couldn't be read: no agent is made this run and nothing is written, so it's
//!   tried again when MailCraft next starts.
//! - The file is damaged: set aside as `.bad`, and the agents made again from the automations
//!   with nothing granted, which the person is told. Made again wide, one they had narrowed would
//!   be widened silently. A file gone after agents were first made is taken the same way.
//! - The file is sealed with a key this keychain hasn't, or can't be read at all: left as it
//!   is and never written over; the agents shown this run are made from the automations, with
//!   nothing granted, and kept nowhere.
//! - An older MailCraft kept an automation without its agent's id: it's given back the agent
//!   made for its name.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::automations::Automation;
use crate::blueprints::{self, AGENTS_DOC, ASSISTANT_ID, Agent, Trigger, adopt};
use crate::{CmdError, Session};

mod commands;
mod reading;
mod resolving;

pub use reading::{AgentBox, AgentInstance, AgentRun, AgentState, AgentTrigger, InstanceStanding, RunSaid};
pub(in crate::session::ai::assistant) use commands::agent_commands;

/// What the person is told when the agents' file was lost and they were made again.
const RESET_SAID: &str = "Agents' settings couldn't be read: their grants were reset";

/// The agents as this run has them.
#[derive(Debug, Default)]
pub(in crate::session::ai::assistant) struct Agents {
    /// Those kept: every one but the Assistant.
    list: Vec<Agent>,
    /// The number the next one made takes.
    next: u32,
    read: bool,
    /// Sealed with a key this keychain hasn't: neither changed nor written over.
    locked: bool,
    /// Their file couldn't be read (the disk, its permissions): not written over this run.
    unread: bool,
    /// How many were made again with nothing granted, their record lost: said on the board.
    narrowed: usize,
}

/// The file as read: each agent on its own, so one that isn't one leaves the rest.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Read {
    agents: Vec<Value>,
    next: u32,
}

/// The file as written.
#[derive(Serialize)]
struct Written<'a> {
    agents: &'a [Agent],
    next: u32,
}

impl Session {
    /// The agents read from their file, the first time they're wanted, and each automation
    /// that has none given one: the module's words say how, and what's done when something is
    /// wrong.
    pub fn agents_load(&mut self) {
        if std::mem::replace(&mut self.ai.assistant.agents.read, true) {
            return;
        }
        self.automations_load();
        let store = self.store.clone();
        let there = |store: &Option<mailcraft_store::Store>| store.as_ref().is_some_and(|s| matches!(s.doc_start(AGENTS_DOC, 1), Ok(Some(_))));
        let existed = there(&store);
        let read = match self.sealed_doc::<Read>(AGENTS_DOC) {
            Ok(Some(read)) => read,
            Ok(None) => {
                self.ai.assistant.agents.locked = true;
                Read::default()
            }
            Err(e) => {
                log::warn!("the agents kept couldn't be read: {e}");
                self.ai.assistant.agents.unread = true;
                Read::default()
            }
        };
        let writable = !self.ai.assistant.agents.locked && !self.ai.assistant.agents.unread;
        // Set aside as damaged just now, or gone since agents were first made.
        let lost = writable && store.is_some() && !there(&store) && (existed || self.prefs.ai.agents_migrated);
        let triggers = self.automation_triggers(self.ai.assistant.automations.list());
        let adopted = adopt(blueprints::sound_agents(read.agents), read.next, &triggers, lost || !writable, self.clock.now);
        if adopted.left > 0 {
            log::warn!("{} automations have no agent: there are as many agents as are kept", adopted.left);
        }
        let agents = &mut self.ai.assistant.agents;
        (agents.list, agents.next) = (adopted.agents, adopted.next);
        // The automations unread: what they'd need isn't known, so nothing is settled this run.
        if !writable || self.ai.assistant.automations.unread() {
            return;
        }
        if lost {
            log::warn!("the agents kept were lost: they're made again from the automations");
        }
        // The whole file lost, or one automation's agent alone.
        if adopted.narrowed > 0 {
            self.ai.assistant.agents.narrowed = adopted.narrowed;
            self.notice(RESET_SAID, true);
        }
        let first = store.is_some() && !self.prefs.ai.agents_migrated;
        if adopted.made == 0 && adopted.links.is_empty() && !first && !lost {
            return;
        }
        let kept = self.agents_write().and_then(|()| self.automations_linked(&adopted.links));
        match kept {
            Ok(()) if store.is_some() => self.prefs.ai.agents_migrated = true,
            Ok(()) => {}
            Err(e) => log::warn!("the automations' agents couldn't be kept: {e}"),
        }
    }

    /// `list` as [`adopt`] sees it: each automation's name, the agent it names, and the plugin
    /// that brought it.
    fn automation_triggers(&self, list: &[Automation]) -> Vec<Trigger> {
        list.iter()
            .map(|a| {
                let scope = self.plugin_scope(mailcraft_store::plugins::Resources::Automations, &a.name).ok().flatten();
                Trigger { name: a.name.clone(), agent: a.agent.clone(), plugin: scope.map(|s| s.plugin().to_string()) }
            })
            .collect()
    }

    /// The agents written as they are now.
    fn agents_write(&mut self) -> Result<(), CmdError> {
        let a = &self.ai.assistant.agents;
        if a.locked {
            return Err(CmdError::Disabled("the agents are locked: their key isn't in this computer's keychain".into()));
        }
        // Written now, the agents this run couldn't read would be lost.
        if a.unread {
            return Err(CmdError::Failed("the agents kept couldn't be read, so they aren't saved over: try again once MailCraft starts again".into()));
        }
        let (list, next) = (a.list.clone(), a.next);
        self.keep_sealed_doc(AGENTS_DOC, &Written { agents: &list, next }).map_err(|e| CmdError::Failed(format!("the agents couldn't be kept: {e}")))
    }

    /// Each automation of `links` (its name, an agent's id) naming that agent, kept.
    fn automations_linked(&mut self, links: &[(String, String)]) -> Result<(), CmdError> {
        if links.is_empty() {
            return Ok(());
        }
        let linked = |a: &Automation| links.iter().find(|(name, _)| *name == a.name).map(|(_, id)| id.clone());
        let list = self.ai.assistant.automations.list().iter().map(|a| a.clone().of_agent(linked(a))).collect();
        self.automations_put(list)
    }

    /// `list`, the automations about to be kept, each with an agent: one that has none (a new
    /// one) is given an agent of its name, as wide as automations always were. Where the agents
    /// can't be written, `list` as it was: its agent is made when they next can.
    pub(in crate::session::ai::assistant) fn agents_adopting(&mut self, list: Vec<Automation>) -> Vec<Automation> {
        self.agents_load();
        let triggers = self.automation_triggers(&list);
        let a = &self.ai.assistant.agents;
        let adopted = adopt(a.list.clone(), a.next, &triggers, false, self.clock.now);
        if adopted.made == 0 && adopted.links.is_empty() {
            return list;
        }
        let before = (a.list.clone(), a.next);
        let agents = &mut self.ai.assistant.agents;
        (agents.list, agents.next) = (adopted.agents, adopted.next);
        if let Err(e) = self.agents_write() {
            log::info!("an automation's agent isn't kept yet: {e}");
            let agents = &mut self.ai.assistant.agents;
            (agents.list, agents.next) = before;
            return list;
        }
        let linked = |a: &Automation| adopted.links.iter().find(|(name, _)| *name == a.name).map(|(_, id)| id.clone());
        list.into_iter().map(|a| {
            let agent = linked(&a);
            a.of_agent(agent)
        })
        .collect()
    }

    /// The automation named `was` is called `name` now: the agent made for it is too, where
    /// the person hasn't called it something else.
    pub(in crate::session::ai::assistant) fn agent_follows_automation(&mut self, was: &str, name: &str) {
        self.agents_load();
        let Some(at) = self.ai.assistant.agents.list.iter().position(|a| a.origin.automation() == Some(was)) else { return };
        let before = self.ai.assistant.agents.list.clone();
        let now = self.clock.now;
        let free = !blueprints::name_taken(&before, name, before.get(at).map(|a| a.id.as_str()));
        if let Some(a) = self.ai.assistant.agents.list.get_mut(at) {
            a.origin = a.origin.clone().renamed(name);
            if a.name == was && free {
                a.name = name.to_string();
                a.rev = a.rev.saturating_add(1);
                a.updated = now;
            }
        }
        if let Err(e) = self.agents_write() {
            log::info!("a renamed automation's agent keeps its old name: {e}");
            self.ai.assistant.agents.list = before;
        }
    }

    /// The automation named `name` was deleted: the agent made for it goes too, once no
    /// automation is its trigger. Its chats are the Assistant's from then on.
    pub(in crate::session::ai::assistant) fn agent_forgets_automation(&mut self, name: &str) {
        self.agents_load();
        let held: Vec<&str> = self.ai.assistant.automations.list().iter().filter_map(|a| a.agent.as_deref()).collect();
        let gone = |a: &Agent| a.origin.automation() == Some(name) && !held.contains(&a.id.as_str());
        if !self.ai.assistant.agents.list.iter().any(gone) {
            return;
        }
        let before = self.ai.assistant.agents.list.clone();
        let left: Vec<Agent> = before.iter().filter(|a| !gone(a)).cloned().collect();
        self.ai.assistant.agents.list = left;
        if let Err(e) = self.agents_write() {
            log::info!("a deleted automation's agent is still kept: {e}");
            self.ai.assistant.agents.list = before;
        }
    }

    /// Agent `id`: the Assistant always, another once the agents are read.
    pub fn agent(&self, id: &str) -> Option<Agent> {
        if id == ASSISTANT_ID {
            return Some(Agent::assistant());
        }
        self.ai.assistant.agents.list.iter().find(|a| a.id == id).cloned()
    }

    /// Every agent, the Assistant first, then the rest in the order made.
    pub fn agents(&mut self) -> Vec<Agent> {
        self.agents_load();
        std::iter::once(Agent::assistant()).chain(self.ai.assistant.agents.list.iter().cloned()).collect()
    }

    /// Whether the agents are sealed with a key this computer's keychain hasn't.
    pub fn agents_locked(&mut self) -> bool {
        self.agents_load();
        self.ai.assistant.agents.locked
    }

    /// How many agents were made again with nothing granted this run, their record lost: the
    /// board says so until MailCraft starts again.
    pub fn agents_reset(&self) -> usize {
        self.ai.assistant.agents.narrowed
    }

    /// Agent `id` (not the Assistant) called `name`, for `about`, where each is given: kept,
    /// its `rev` one more. The agent as it is now.
    pub(in crate::session::ai::assistant) fn agent_save(&mut self, id: &str, name: Option<&str>, about: Option<&str>) -> Result<Agent, CmdError> {
        self.agents_load();
        if id == ASSISTANT_ID {
            return Err(CmdError::Disabled("the Assistant is built in: it keeps its name".into()));
        }
        let before = self.ai.assistant.agents.list.clone();
        let old = before.iter().find(|a| a.id == id).ok_or_else(|| CmdError::Params(format!("no agent {}", id.chars().take(40).collect::<String>())))?;
        let (name, about) = blueprints::checked(name.unwrap_or(&old.name), about.unwrap_or(&old.about)).map_err(CmdError::Params)?;
        if blueprints::name_taken(&before, &name, Some(id)) {
            return Err(CmdError::Params(format!("an agent named {name} is kept already")));
        }
        let new = Agent { name, about, rev: old.rev.saturating_add(1), updated: self.clock.now, ..old.clone() };
        self.ai.assistant.agents.list = before.iter().map(|a| if a.id == id { new.clone() } else { a.clone() }).collect();
        if let Err(e) = self.agents_write() {
            self.ai.assistant.agents.list = before;
            return Err(e);
        }
        Ok(new)
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Session {
    /// `agent` kept as it is, in place of the one of its id: for the tests of the crates over
    /// the engine (the window's), which have no other way to narrow one.
    pub fn agent_keep_for_tests(&mut self, agent: Agent) -> Result<(), CmdError> {
        self.agents_load();
        let list = &mut self.ai.assistant.agents.list;
        match list.iter_mut().find(|a| a.id == agent.id) {
            Some(old) => *old = agent,
            None => list.push(agent),
        }
        self.agents_write()
    }
}
