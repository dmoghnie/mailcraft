//! Retained activity for the person using this desktop. Store tool names and outcomes only.
use super::*;
use crate::agent_catalog::AGENT_TOOLS;

const ACTIVITY_DOC: &str = "agent-activity.json";

/// Old ai-log files contain just the flattened entry. Assign these rows IDs in their original order.
#[derive(Deserialize)]
pub(super) struct SavedEntry {
    #[serde(default)]
    pub(super) sequence: Option<u64>,
    #[serde(flatten)]
    pub(super) entry: AiLogEntry,
}

#[derive(Serialize)]
pub(super) struct EntryRef<'a> {
    pub(super) sequence: u64,
    #[serde(flatten)]
    pub(super) entry: &'a AiLogEntry,
}

pub(super) fn sequence(saved: Option<u64>, next: u64) -> u64 {
    saved.filter(|id| *id >= next && *id < i64::MAX as u64).unwrap_or(next)
}

impl Session {
    pub fn record_agent_activity(&mut self, what: &str, outcome: &str) {
        let code = match outcome {
            "read" | "ran" | "denied" | "failed" => outcome,
            _ => return,
        };
        let safe = if self.registry().get(what).is_some()
            || AGENT_TOOLS.iter().any(|tool| tool.name == what)
            || matches!(
                what,
                "inspect"
                    | "screenshot"
                    | "agents.conversationCreate"
                    | "agents.sessionCreate"
                    | "agents.sessionEnd"
                    | "agents.messageSend"
                    | "agents.messageAcknowledge"
                    | "agents.memberSet"
                    | "agents.channelCreate"
                    | "agents.channelSubscribe"
                    | "agents.channelUnsubscribe"
                    | "agents.channelPublish"
                    | "agents.channelAcknowledge"
                    | "agents.scriptWrite"
                    | "agents.scriptShare"
                    | "agents.scriptReview"
                    | "agents.scriptPropose"
                    | "agents.sqlExecute"
                    | "agents.sqlShare"
                    | "agents.sqlUnshare"
            )
            || crate::agent_catalog::TASK_CHANGES.contains(&what)
            || crate::agent_catalog::DEAL_CHANGES.contains(&what)
        {
            what
        } else if what.strip_prefix("agent.event.").and_then(|id| id.parse::<i64>().ok()).is_some() {
            "agent.event"
        } else if what.strip_prefix("agent.message.").and_then(|id| id.parse::<i64>().ok()).is_some() {
            "agent.message"
        } else if what
            .strip_prefix("agent.channel.")
            .and_then(|ids| ids.split_once('.'))
            .is_some_and(|(channel, message)| channel.parse::<i64>().is_ok() && message.parse::<i64>().is_ok())
        {
            "agent.channel"
        } else {
            "request"
        };
        let id = self.ai.agent_history.back().map_or(0, |(id, _)| id.saturating_add(1));
        self.ai.agent_history.push_back((id, AiLogEntry { at: self.clock.now, purpose: safe.into(), outcome: code.into(), ..AiLogEntry::default() }));
        if self.ai.agent_history.len() > AI_LOG_KEPT {
            self.ai.agent_history.pop_front();
        }
        self.ai.agent_history_changed = true;
    }

    pub(crate) fn load_agent_history(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc::<Vec<SavedEntry>>(ACTIVITY_DOC) {
            Ok(entries) => {
                let skip = entries.len().saturating_sub(AI_LOG_KEPT);
                let mut next = 0;
                for row in entries.into_iter().skip(skip) {
                    let id = sequence(row.sequence, next);
                    next = id.saturating_add(1);
                    self.ai.agent_history.push_back((id, row.entry));
                }
            }
            Err(_) => self.ai.agent_history_unread = true,
        }
    }

    pub(crate) fn save_agent_history(&mut self) {
        if !self.ai.agent_history_changed || self.ai.agent_history_unread {
            return;
        }
        let Some(store) = &self.store else { return };
        let entries: Vec<_> = self.ai.agent_history.iter().map(|(id, e)| EntryRef { sequence: *id, entry: e }).collect();
        if store.save_doc(ACTIVITY_DOC, &entries).is_ok() {
            self.ai.agent_history_changed = false;
        }
    }
}
