//! New mail in the Inboxes as outside agents are told of it (`mail_arrivals`, `crate::agents`):
//! the keys alone, numbered as they came, the newest kept. Filled where an Inbox's new mail is
//! handed to automations, so what blocked senders, ignored conversations and rules took isn't
//! in it.

use std::collections::VecDeque;

use mailcraft_model::summary::MessageKey;

/// The most arrivals kept: older ones go, and a cursor before them is answered `reset`.
const ARRIVALS_KEPT: usize = 1_000;

/// The Inboxes' new mail since the session started, by sequence number.
#[derive(Debug)]
pub(crate) struct ArrivalFeed {
    /// This session's own number: the time it started, with a random part, so two sessions
    /// started in the same second don't take each other's cursors.
    pub(crate) epoch: i64,
    /// The number the next arrival takes (from 1).
    pub(crate) next: u64,
    pub(crate) ring: VecDeque<(u64, MessageKey)>,
}

impl ArrivalFeed {
    /// A feed for a session started at `now` (the session clock's), `random` telling it apart.
    pub(crate) fn new(now: i64, random: u64) -> ArrivalFeed {
        let part = i64::try_from(random % 1000).unwrap_or(0);
        ArrivalFeed { epoch: now.max(0).saturating_mul(1000).saturating_add(part), next: 1, ring: VecDeque::new() }
    }

    /// Note `keys` as come in, oldest first.
    pub(crate) fn arrived<'a>(&mut self, keys: impl IntoIterator<Item = &'a MessageKey>) {
        for key in keys {
            self.ring.push_back((self.next, key.clone()));
            self.next = self.next.saturating_add(1);
        }
        let excess = self.ring.len().saturating_sub(ARRIVALS_KEPT);
        self.ring.drain(..excess);
    }

    /// The cursor after everything noted so far.
    pub(crate) fn head(&self) -> String {
        format!("{}.{}", self.epoch, self.next.saturating_sub(1))
    }
}
