//! Whose instance a chat is. Conversations point at their agent, never the other way round, and
//! one kept before there were agents names none, so it's found each time:
//!
//! 1. the agent the chat names, where there's still one of that id;
//! 2. a helper's: its parent chat's;
//! 3. an automation's run (the automation lists it, or the chat names the automation): that
//!    automation's;
//! 4. a chat an open loop woke the agent in: the loop's ([`Session::agent_of_loop`]);
//! 5. else the Assistant's: every chat begun by hand, and what's left when an agent or an
//!    automation is gone.
//!
//! No chat's file is ever written for this. An old run the automation no longer lists is found
//! by the automation its chat names once that chat is read, which is noted in the list of chats.

use std::collections::HashMap;

use mailcraft_model::loops::{CreatedBy, LoopItem};

use super::super::super::{AutomationOrigin, ChatHead};
use crate::Session;
use crate::blueprints::ASSISTANT_ID;

/// How many helpers deep a chat's agent is looked for through its parents: helpers start none.
const PARENTS_MOST: u8 = 4;

impl Session {
    /// The chats the automations list as their runs, each with the agent of its automation.
    pub(super) fn run_agents(&self) -> HashMap<&str, &str> {
        let mut out = HashMap::new();
        for a in self.ai.assistant.automations.list() {
            let Some(agent) = a.agent.as_deref() else { continue };
            for chat in a.last.iter().chain(&a.history).filter_map(|run| run.chat.as_deref()) {
                out.entry(chat).or_insert(agent);
            }
        }
        out
    }

    /// The agent chat `chat` is an instance of, by id: the Assistant's where nothing says
    /// otherwise, or the chat isn't kept.
    pub fn agent_of_chat(&self, chat: &str) -> String {
        let runs = self.run_agents();
        match self.ai.assistant.heads.iter().find(|h| h.id == chat) {
            Some(head) => self.agent_of_head(head, &runs, PARENTS_MOST),
            None => ASSISTANT_ID.to_string(),
        }
    }

    /// [`Session::agent_of_chat`], for the chat listed as `head`, `runs` being
    /// [`Session::run_agents`].
    pub(super) fn agent_of_head(&self, head: &ChatHead, runs: &HashMap<&str, &str>, parents: u8) -> String {
        let kept = |id: &str| self.ai.assistant.agents.list.iter().any(|a| a.id == id);
        if let Some(id) = head.agent.as_deref().filter(|id| kept(id)) {
            return id.to_string();
        }
        if let Some(parent) = head.parent.as_deref() {
            let up = self.ai.assistant.heads.iter().find(|h| h.id == parent).filter(|_| parents > 0);
            return up.map_or_else(|| ASSISTANT_ID.to_string(), |h| self.agent_of_head(h, runs, parents.saturating_sub(1)));
        }
        if let Some(id) = runs.get(head.id.as_str()).filter(|id| kept(id)) {
            return (*id).to_string();
        }
        let named = self.ai.assistant.chats.get(&head.id).and_then(|c| c.automation.as_deref());
        let theirs = named.and_then(|name| self.ai.assistant.automations.list().iter().find(|a| a.name == name)?.agent.as_deref());
        if let Some(id) = theirs.filter(|id| kept(id)) {
            return id.to_string();
        }
        if head.automation_origin == Some(AutomationOrigin::Loop)
            && let Some(l) = self.loops.items.iter().find(|l| l.chats.contains(&head.id))
        {
            return self.agent_of_loop(l).unwrap_or_else(|| ASSISTANT_ID.to_string());
        }
        ASSISTANT_ID.to_string()
    }

    /// The agent open loop `item` is work of, by id: the one it names, else the agent of the
    /// chat that started it, or of the automation that did (the Assistant's once that's gone).
    /// None for a loop the person tracks alone: no agent works on it.
    pub fn agent_of_loop(&self, item: &LoopItem) -> Option<String> {
        let kept = |id: &str| id == ASSISTANT_ID || self.ai.assistant.agents.list.iter().any(|a| a.id == id);
        if let Some(id) = item.agent.as_deref().filter(|id| kept(id)) {
            return Some(id.to_string());
        }
        match &item.created_by {
            CreatedBy::Person => None,
            CreatedBy::Chat { id } => Some(self.agent_of_chat(id)),
            CreatedBy::Automation { name } => {
                let theirs = self.ai.assistant.automations.list().iter().find(|a| &a.name == name).and_then(|a| a.agent.as_deref());
                Some(theirs.filter(|id| kept(id)).unwrap_or(ASSISTANT_ID).to_string())
            }
        }
    }

    /// Chat `id` was read: where its list row names no agent and the chat names one, or the
    /// automation it ran has one, the row does from now on. The list alone is written.
    pub(in crate::session::ai::assistant) fn agent_head_filled(&mut self, id: &str) {
        let a = &self.ai.assistant;
        let Some(chat) = a.chats.get(id) else { return };
        if a.heads.iter().find(|h| h.id == id).is_none_or(|h| h.agent.is_some()) {
            return;
        }
        let named = chat.automation.as_deref().and_then(|name| a.automations.list().iter().find(|x| x.name == name)?.agent.clone());
        let Some(agent) = chat.agent.clone().or(named) else { return };
        if let Some(h) = self.ai.assistant.heads.iter_mut().find(|h| h.id == id) {
            h.agent = Some(agent);
            self.ai.assistant.heads_changed = true;
        }
    }

    /// A reply of chat `id` begins: the chat notes the `rev` its agent has now, the definition
    /// the reply goes by.
    pub(in crate::session::ai::assistant) fn agent_rev_noted(&mut self, id: &str) {
        let rev = self.agent(&self.agent_of_chat(id)).map_or(0, |a| a.rev);
        if let Some(c) = self.ai.assistant.chats.get_mut(id) {
            c.agent_rev = rev;
        }
    }

    /// The agent a chat begun by chat `parent` (a helper) is an instance of, as its chat keeps
    /// it: none for the Assistant's, which a chat naming no agent is.
    pub(in crate::session::ai::assistant) fn agent_to_keep(&self, parent: &str) -> Option<String> {
        Some(self.agent_of_chat(parent)).filter(|id| id != ASSISTANT_ID)
    }
}
