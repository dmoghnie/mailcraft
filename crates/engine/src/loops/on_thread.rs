//! The loop and the commitments of one conversation, for where its mail is read: the reading
//! pane says where the work on a thread stands without the person opening Open loops or a chat.
//! A conversation is found by its Message-IDs alone (the message's own, what it answers, its
//! References), as a loop follows it. From there a loop is shown in Open loops (`loop.show`).

use std::collections::HashSet;

use mailcraft_model::MessageKey;
use serde_json::Value;

use super::open::RECENT_DAYS;
use super::{Commitment, LoopItem};
use crate::{CmdError, Session, p};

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
        let ids: HashSet<String> =
            [&m.message_id, &m.in_reply_to].into_iter().chain(&m.references).map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).collect();
        if ids.is_empty() {
            return OnThread::default();
        }
        let account = key.account.clone();
        let since = self.clock.now.saturating_sub(RECENT_DAYS.saturating_mul(DAY));
        // Asked each frame a message is read: only the loops that could show are looked through,
        // each of their Message-IDs once.
        let shows = |l: &&LoopItem| l.account == account && (!l.state.closed() || l.updated >= since);
        let follows = |l: &&LoopItem| l.threads.iter().any(|t| ids.contains(&t.root_id) || t.ids.iter().any(|i| ids.contains(i)));
        let items = self.loop_items();
        let open = items.iter().filter(shows).filter(|l| !l.state.closed()).find(follows);
        let closed = || items.iter().filter(shows).filter(follows).max_by_key(|l| l.updated);
        let item = open.or_else(closed).cloned();
        if self.prefs.ai.commitments.is_empty() && !self.loops.commitments.read {
            return OnThread { item, commitments: Vec::new() };
        }
        let within = |c: &&Commitment| c.account == account && !c.state.closed() && c.loop_id.is_none();
        let here = |c: &&Commitment| ids.contains(&c.message_id) || ids.contains(&c.root_id);
        let commitments = self.commitment_items().iter().rev().filter(within).filter(here).take(COMMITMENTS_MOST).cloned().collect();
        OnThread { item, commitments }
    }

    /// `loop.show`: loop `loop` noted for the window's Open loops to bring into sight
    /// ([`Session::take_loop_shown`]). Its id.
    pub(crate) fn loop_show(&mut self, v: &Value) -> Result<String, CmdError> {
        let id = self.loop_item(p::req_str(v, "loop")?)?.id;
        self.loops.shown = Some(id.clone());
        Ok(id)
    }

    /// The loop `loop.show` asked to be brought into sight, once.
    pub fn take_loop_shown(&mut self) -> Option<String> {
        self.loops.shown.take()
    }
}
