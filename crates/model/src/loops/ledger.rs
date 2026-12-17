//! The commitments ledger as a run has it: the commitments kept, the messages already read for
//! them, and the questions about mail waiting their turn or on their way. Which question goes
//! next is decided here, purely: the newest mail first, [`LEDGER_AT_ONCE`] at once and
//! [`LEDGER_A_DAY`] a local day, a burst past [`LEDGER_WAITING_MOST`] losing its oldest.

use std::collections::{HashMap, VecDeque};

use super::Commitment;
use crate::MessageKey;

/// Questions about commitments on their way at once.
pub const LEDGER_AT_ONCE: usize = 2;
/// Questions about commitments asked a local day at most, of both kinds.
pub const LEDGER_A_DAY: u32 = 200;
/// Messages waiting their turn at most.
pub const LEDGER_WAITING_MOST: usize = 200;
/// The messages read for commitments remembered, by Message-ID, at most.
pub const LEDGER_LOOKED_MOST: usize = 2_000;

/// A message waiting to be asked about: for the commitments in it (`commitment` none), or
/// whether it does what commitment `commitment` owed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerAsk {
    pub key: MessageKey,
    /// When it was sent: the newest is asked first.
    pub date: i64,
    pub commitment: Option<String>,
}

/// The ledger of this run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    /// The commitments, oldest found first.
    pub items: Vec<Commitment>,
    /// The Message-IDs of the messages read for commitments, oldest first.
    pub looked: VecDeque<String>,
    /// Read from its file.
    pub read: bool,
    /// Sealed with a key this keychain hasn't: neither changed nor written over.
    pub locked: bool,
    /// Its file couldn't be read: not written over this run.
    pub unread: bool,
    /// Messages waiting their turn, and questions on their way by id.
    pub queue: Vec<LedgerAsk>,
    pub asking: HashMap<u64, LedgerAsk>,
    /// The local day questions are counted on, and how many were asked on it.
    pub day: i64,
    pub asked: u32,
}

impl Ledger {
    /// `ask` waiting its turn, unless it waits or is asked already: the oldest waiting dropped
    /// for it when there are [`LEDGER_WAITING_MOST`], or it, when it's older than them all.
    pub fn wait(&mut self, ask: LedgerAsk) {
        if self.pending(&ask.key, ask.commitment.as_deref()) {
            return;
        }
        if self.queue.len() >= LEDGER_WAITING_MOST {
            let Some((oldest, o)) = self.queue.iter().enumerate().min_by_key(|(_, a)| a.date) else { return };
            if o.date > ask.date {
                return;
            }
            self.queue.remove(oldest);
        }
        self.queue.push(ask);
    }

    /// Whether message `key` waits, or is asked about, for `commitment` (none: for the
    /// commitments in it).
    pub fn pending(&self, key: &MessageKey, commitment: Option<&str>) -> bool {
        self.queue.iter().chain(self.asking.values()).any(|a| a.key == *key && a.commitment.as_deref() == commitment)
    }

    /// The next to ask on local day `day`, newest first: none while [`LEDGER_AT_ONCE`] are on
    /// their way, once [`LEDGER_A_DAY`] were asked that day, or when none waits.
    pub fn next(&mut self, day: i64) -> Option<LedgerAsk> {
        if self.day != day {
            self.day = day;
            self.asked = 0;
        }
        if self.asking.len() >= LEDGER_AT_ONCE || self.asked >= LEDGER_A_DAY {
            return None;
        }
        let (newest, _) = self.queue.iter().enumerate().max_by_key(|(_, a)| a.date)?;
        Some(self.queue.remove(newest))
    }

    /// `ask` asked, as question `id`: counted against the day's.
    pub fn asked(&mut self, id: u64, ask: LedgerAsk) {
        self.asked = self.asked.saturating_add(1);
        self.asking.insert(id, ask);
    }

    /// Message `id` read for commitments: not read again.
    pub fn look(&mut self, id: &str) {
        if self.seen(id) {
            return;
        }
        self.looked.push_back(id.to_string());
        while self.looked.len() > LEDGER_LOOKED_MOST {
            self.looked.pop_front();
        }
    }

    /// Whether message `id` was read for commitments.
    pub fn seen(&self, id: &str) -> bool {
        self.looked.iter().any(|l| l == id)
    }

    /// `account`'s messages waiting let go.
    pub fn let_go(&mut self, account: &str) {
        self.queue.retain(|a| a.key.account != account);
    }
}
