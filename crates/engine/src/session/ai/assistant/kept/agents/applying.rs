//! An agent's definition at work in its conversations (design 2.6): instances pick up a change
//! to their blueprint.
//!
//! - **What a reply goes by** is read as the reply begins and kept for its steps: the agent's
//!   instructions, model, tools and the accounts it reads ([`Session::agent_told`]). So one reply
//!   stays one thing, and the start of what its model is sent doesn't change between its steps.
//!   An edit applies at the conversation's next reply, whose chat then says, once, that its
//!   agent's instructions changed ([`ChatTurn::agent_changed`]).
//! - **What it's granted** is read as it is now, at every use ([`Session::agent_granted`],
//!   `granting.rs`): a grant taken away stops the next tool call, in the middle of a reply.
//!
//! Nothing is copied into a chat: it names its agent, which is looked up. What's kept for a
//! reply is kept for this run alone; MailCraft started again, a reply under way goes by the
//! agent as it is.
//!
//! Where the agents couldn't be read this run (sealed with a key this keychain hasn't, or the
//! disk), a chat naming one that isn't known is held to an agent with nothing granted: the
//! Assistant's reach is never given to a conversation that may have had less.

use std::collections::BTreeSet;

use mailcraft_model::AiRole;

use super::super::super::Chat;
use super::super::super::script::{CALL_MCP_TOOL, FIND_TOOLS};
use super::super::super::skills::{SkillTools, USE_SKILL};
use super::super::super::tools::reads;
use crate::blueprints::{Agent, AgentTools, Grants, Only};
use crate::session::ai::settings::BlueprintScope;
use crate::{CmdError, Session};

/// What an agent that couldn't be read is called, in a refusal.
const UNREAD_NAME: &str = "this conversation's agent (its settings couldn't be read)";

/// The tools an agent that only reads still has beside those that read: switching skill, and
/// finding and calling MCP tools (one that may change something is refused as it's called).
const READING_ALSO: [&str; 3] = [USE_SKILL, FIND_TOOLS, CALL_MCP_TOOL];

impl Session {
    /// The agent `chat` is an instance of, as it is now: the one it names, else its
    /// automation's, else the one found for it ([`Session::agent_of_chat`]), else the Assistant.
    pub(in crate::session::ai::assistant) fn agent_now(&self, chat: &Chat) -> Agent {
        let agents = &self.ai.assistant.agents;
        let kept = |id: &str| agents.list.iter().find(|a| a.id == id);
        if let Some(a) = chat.agent.as_deref().and_then(kept) {
            return a.clone();
        }
        if let Some(id) = chat.agent.as_deref().filter(|_| agents.locked || agents.unread) {
            return Agent { id: id.to_string(), name: UNREAD_NAME.into(), rev: 1, ..Agent::default() };
        }
        // Taken out to work on, the chat isn't among those read: its automation is asked here.
        let named = chat.automation.as_deref().and_then(|name| self.ai.assistant.automations.list().iter().find(|a| a.name == name));
        if let Some(a) = named.and_then(|a| a.agent.as_deref()).and_then(kept) {
            return a.clone();
        }
        self.agent(&self.agent_of_chat(&chat.id)).unwrap_or_else(Agent::assistant)
    }

    /// The definition `chat`'s reply goes by: the agent as it was when the reply began, else as
    /// it is now.
    pub(in crate::session::ai::assistant) fn agent_told(&self, chat: &Chat) -> Agent {
        self.ai.assistant.agents.told.get(&chat.id).cloned().unwrap_or_else(|| self.agent_now(chat))
    }

    /// What `chat`'s agent is granted now, and the agent's name. An agent deleted while a reply
    /// of its conversation is under way grants that reply nothing more.
    pub(in crate::session::ai::assistant) fn agent_granted(&self, chat: &Chat) -> (String, Grants) {
        let agents = &self.ai.assistant.agents;
        match agents.told.get(&chat.id) {
            Some(told) if !told.built_in() && !agents.list.iter().any(|a| a.id == told.id) => (told.name.clone(), Grants::default()),
            _ => {
                let now = self.agent_now(chat);
                (now.name, now.grants)
            }
        }
    }

    /// A reply of chat `id` is about to begin: the definition it goes by is its agent's as it
    /// is now, from here to the reply's end.
    pub(in crate::session::ai::assistant) fn agent_defined(&mut self, id: &str) {
        self.agents_load();
        let Some(chat) = self.ai.assistant.chats.get(id) else { return };
        let agent = self.agent_now(chat);
        self.ai.assistant.agents.told.insert(id.to_string(), agent);
    }

    /// A reply of chat `id` begins: the chat notes the `rev` its agent has now, and, where its
    /// last reply went by another, what the person said to begin this one says the agent's
    /// instructions changed, and when.
    pub(in crate::session::ai::assistant) fn agent_rev_noted(&mut self, id: &str) {
        self.agent_defined(id);
        let Some(agent) = self.ai.assistant.agents.told.get(id).cloned() else { return };
        let Some(c) = self.ai.assistant.chats.get_mut(id) else { return };
        let changed = c.agent_rev != 0 && c.agent_rev != agent.rev && !agent.built_in();
        c.agent_rev = agent.rev;
        if changed && let Some(t) = c.turns.iter_mut().rev().find(|t| t.turn.role == AiRole::User && t.turn.results.is_empty()) {
            t.agent_changed = Some(agent.updated);
        }
    }

    /// Chat `id` is gone: what was kept of its agent for its reply goes too.
    pub(in crate::session::ai::assistant) fn agent_forgets_chat(&mut self, id: &str) {
        self.ai.assistant.agents.told.remove(id);
    }

    /// What `chat`'s model is told of its agent, after the rest: nothing for the Assistant, nor
    /// for an agent given no instructions (one made for an automation, whose job says it all).
    pub(in crate::session::ai::assistant) fn agent_said(&self, chat: &Chat) -> String {
        let a = self.agent_told(chat);
        if a.built_in() || a.instructions.is_empty() {
            return String::new();
        }
        let about = if a.about.is_empty() { String::new() } else { format!(" ({})", a.about) };
        format!("\n\nYou are working as the person's agent “{}”{about}. Do as its instructions say:\n{}", a.name, a.instructions)
    }

    /// Whether `chat` may only read: its skill says so, or its agent does.
    pub(in crate::session::ai::assistant) fn reads_only(&self, chat: &Chat) -> bool {
        let skill = chat.skill.as_deref().and_then(|s| self.skill_on(s)).is_some_and(|s| s.tools == SkillTools::Reads);
        skill || self.agent_told(chat).tools == AgentTools::Reads
    }

    /// Whose say it is that `chat` only reads, as a refusal begins: its skill's, else its
    /// agent's; none where it may do more.
    pub(in crate::session::ai::assistant) fn reads_only_whose(&self, chat: &Chat) -> Option<String> {
        if chat.skill.as_deref().and_then(|s| self.skill_on(s)).is_some_and(|s| s.tools == SkillTools::Reads) {
            return Some("this chat's skill only reads".into());
        }
        let a = self.agent_told(chat);
        (a.tools == AgentTools::Reads).then(|| format!("the agent {} only reads", a.name))
    }

    /// Why `chat` may not call tool `tool`, where its agent only reads: none when it may.
    pub(in crate::session::ai::assistant) fn agent_refuses(&self, chat: &Chat, tool: &str) -> Option<String> {
        let a = self.agent_told(chat);
        if a.tools != AgentTools::Reads || reads(tool) || READING_ALSO.contains(&tool) {
            return None;
        }
        Some(format!(
            "the agent {} only reads: {tool} isn't among its tools. The person changes that in the agent's settings (the Agents board)",
            a.name
        ))
    }

    /// What `chat`'s agent lets its model read and call, where that's less than the settings
    /// allow: the accounts of the definition its reply goes by, and the MCP servers it's granted
    /// now. An error where the chat already holds mail of an account the agent no longer reads.
    pub(in crate::session::ai::assistant) fn agent_scope(&self, chat: &Chat) -> Result<Option<BlueprintScope>, CmdError> {
        let told = self.agent_told(chat);
        let (name, grants) = self.agent_granted(chat);
        let accounts: Option<BTreeSet<String>> = match &told.accounts {
            Only::All => None,
            Only::These(ids) => Some(ids.clone()),
        };
        if let Some(ids) = &accounts
            && let Some(out) = chat.accounts.iter().find(|a| !ids.contains(*a))
        {
            let account = self.account(out).map_or_else(|| out.clone(), |a| a.config.name.clone());
            return Err(CmdError::Disabled(format!("the agent {} may no longer read {account}: start a new conversation", told.name)));
        }
        let mcp: Option<BTreeSet<String>> = match grants.mcp {
            Only::All => None,
            Only::These(names) => Some(names),
        };
        Ok((accounts.is_some() || mcp.is_some()).then_some(BlueprintScope { agent: name, accounts, mcp }))
    }
}
