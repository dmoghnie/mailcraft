//! An agent's standing conversation: the one chat its triggers that run there are said in, run
//! after run, so it keeps what it learned. The agent names it ([`Agent::standing_chat`]); one
//! is begun the first time it's wanted, and another when that one is full, sealed with a key
//! this computer hasn't, or was deleted (by the person, or by how long chats are kept).
//! Naming it isn't part of what a reply goes by: the agent's `rev` stays.

use crate::blueprints::Agent;
use crate::{CmdError, Session};

impl Session {
    /// Agent `id`'s standing conversation, by chat id, and whether it was begun now in place
    /// of one it had: the one it names while that can still be said in, else a new one, named
    /// after the agent and kept as its own.
    pub(in crate::session::ai::assistant) fn agent_standing_chat(&mut self, id: &str) -> Result<(String, bool), CmdError> {
        self.agents_load();
        let agent: Agent = self
            .agent(id)
            .filter(|a| !a.built_in())
            .ok_or_else(|| CmdError::Params(format!("no agent {} to have a standing conversation", id.chars().take(40).collect::<String>())))?;
        if let Some(chat) = agent.standing_chat.as_deref()
            && self.assistant_chat(chat).is_ok_and(|c| !c.is_full())
        {
            return Ok((chat.to_string(), false));
        }
        let chat = self.assistant_new(&agent.name, None);
        self.assistant_chat(&chat)?.agent = Some(agent.id.clone());
        if let Some(kept) = self.ai.assistant.agents.list.iter_mut().find(|a| a.id == id) {
            kept.standing_chat = Some(chat.clone());
        }
        // Not written (the agents are locked, or their file unread): it's this run's alone, and
        // another is begun when MailCraft next starts.
        if let Err(e) = self.agents_write() {
            log::info!("an agent's standing conversation isn't kept with it yet: {e}");
        }
        Ok((chat, agent.standing_chat.is_some()))
    }
}
