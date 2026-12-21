//! The loop and the commitments of one conversation, for where its mail is read: the reading
//! pane says where the work on a thread stands without the person opening Open loops or a chat.
//! A conversation is found by its Message-IDs alone (the message's own, what it answers, its
//! References), as a loop follows it.

use mailcraft_model::MessageKey;

use super::open::RECENT_DAYS;
use super::{Commitment, LoopItem};
use crate::Session;

const DAY: i64 = 86_400;
/// The commitments of one conversation shown at most.
const COMMITMENTS_MOST: usize = 5;

/// What's kept of the conversation a message is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnThread {
    /// The loop that follows it: the open one, else one closed in the last week (it can be
    /// reopened from there).
    pub item: Option<LoopItem>,
    /// The open commitments found in it that no loop chases yet, the newest found first.
    pub commitments: Vec<Commitment>,
}

impl OnThread {
    pub fn is_empty(&self) -> bool {
        self.item.is_none() && self.commitments.is_empty()
    }
}

impl Session {
    /// The loop and the open commitments of the conversation message `key` is in. Nothing for a
    /// message not known here, or with no Message-ID; no commitments unless an account's mail is
    /// read for them (their file isn't opened only to find there are none).
    pub fn loop_on_thread(&mut self, key: &MessageKey) -> OnThread {
        let Some(m) = self.known_summary(key) else { return OnThread::default() };
        let ids: Vec<String> =
            [&m.message_id, &m.in_reply_to].into_iter().chain(&m.references).map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).collect();
        if ids.is_empty() {
            return OnThread::default();
        }
        let account = key.account.clone();
        let since = self.clock.now.saturating_sub(RECENT_DAYS.saturating_mul(DAY));
        let follows = |l: &&LoopItem| l.account == account && ids.iter().any(|i| l.follows(i));
        let items = self.loop_items();
        let open = items.iter().filter(follows).find(|l| !l.state.closed());
        let closed = || items.iter().filter(follows).filter(|l| l.updated >= since).max_by_key(|l| l.updated);
        let item = open.or_else(closed).cloned();
        if self.prefs.ai.commitments.is_empty() && !self.loops.commitments.read {
            return OnThread { item, commitments: Vec::new() };
        }
        let within = |c: &&Commitment| c.account == account && !c.state.closed() && c.loop_id.is_none();
        let here = |c: &&Commitment| ids.contains(&c.message_id) || ids.contains(&c.root_id);
        let commitments = self.commitment_items().iter().rev().filter(within).filter(here).take(COMMITMENTS_MOST).cloned().collect();
        OnThread { item, commitments }
    }
}
