//! What the window is told of the loops: those that came to need the person (a message to
//! approve, or one escalated to them), taken as the reports of automations are, for a
//! notification; and how many need them now, for the folder pane and the Activity button.

use super::{LoopItem, LoopState};
use crate::Session;

/// Loops waiting to be told of, at most: past it the oldest go (the pane lists them all).
const ATTENTION_MOST: usize = 50;

/// A loop that came to need the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopAttention {
    pub id: String,
    pub goal: String,
    /// The account it writes from: one kept online only, its goal isn't shown in a notification.
    pub account: String,
    /// Its message waits for their approval; else the agent escalated it to them.
    pub approve: bool,
}

/// The loops of `now` that need the person and didn't as `was` had them (new to it, or asking
/// anew: another message to approve, another reason), by id.
pub(super) fn newly_needing(was: &[LoopItem], now: &[LoopItem]) -> Vec<String> {
    now.iter()
        .filter(|l| l.state.needs_person() && !l.state.closed())
        .filter(|l| was.iter().find(|w| w.id == l.id).is_none_or(|w| w.state != l.state))
        .map(|l| l.id.clone())
        .collect()
}

/// `l` as kept: what it asked about goes once it no longer waits for approval.
pub(super) fn settled(l: LoopItem) -> LoopItem {
    if matches!(l.state, LoopState::AwaitingApproval { .. }) { l } else { LoopItem { asked: None, ..l } }
}

impl Session {
    /// The loops that came to need the person since last asked and still do, for the window to
    /// tell of.
    pub fn take_loop_attention(&mut self) -> Vec<LoopAttention> {
        let ids = std::mem::take(&mut self.loops.attention);
        let items = &self.loops.items;
        ids.iter()
            .filter_map(|id| items.iter().find(|l| l.id == *id))
            .filter(|l| l.state.needs_person() && !l.state.closed())
            .map(|l| LoopAttention {
                id: l.id.clone(),
                goal: l.goal.clone(),
                account: l.account.clone(),
                approve: matches!(l.state, LoopState::AwaitingApproval { .. }),
            })
            .collect()
    }

    /// The loops `told` noted to be told of, the oldest let go past [`ATTENTION_MOST`].
    pub(super) fn loops_tell(&mut self, told: Vec<String>) {
        let list = &mut self.loops.attention;
        for id in told {
            list.retain(|a| *a != id);
            list.push(id);
        }
        let over = list.len().saturating_sub(ATTENTION_MOST);
        list.drain(..over);
    }

    /// How many open loops need the person now (none before their file is read).
    pub fn loops_need_you(&self) -> usize {
        self.loops_needing_you().count()
    }

    /// The open loops that need the person now (none before their file is read), for the one
    /// count of what waits for them: a loop whose message waits is the same decision as its
    /// chat's proposal ([`LoopState::AwaitingApproval`] names it), counted once.
    pub fn loops_needing_you(&self) -> impl Iterator<Item = &LoopItem> {
        self.loops.items.iter().filter(|l| !l.state.closed() && l.state.needs_person())
    }

    /// The loop whose message, proposed as call `call` of chat `chat`, waits for the person's
    /// approval (none before their file is read): for the chat's card to be the loop's.
    pub fn loop_awaiting(&self, chat: &str, call: &str) -> Option<&LoopItem> {
        self.loops.items.iter().find(|l| matches!(&l.state, LoopState::AwaitingApproval { chat: c, call: k } if c == chat && k == call))
    }

    /// Whether any loop is kept, open or closed (none before their file is read).
    pub fn loops_kept(&self) -> bool {
        !self.loops.items.is_empty()
    }
}
