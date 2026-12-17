//! The commitments ledger as the session keeps it: who promised what to whom, and by when,
//! found by the model for quick decisions in the mail of the accounts the person turned it on
//! for, where that account's mail may go to that model (`extract.rs`), each linked to its
//! message. They're kept in `ai-commitments.json`, sealed with the chats' key as the loops are
//! (plain where there's no keychain), read as hostile: a damaged file is set aside, one sealed
//! with a key this keychain hasn't is left as it is and the ledger isn't changed while it's
//! locked. The newest [`COMMITMENTS_KEPT`] are kept, those done or dismissed for
//! [`COMMITMENT_CLOSED_DAYS`]. Which questions about mail wait, and which goes next, is the
//! ledger's own (`mailcraft_model::loops::Ledger`). Each commitment is the person's to confirm,
//! mark done, dismiss or chase with an open loop (`commands.rs`); `loops.open` lists the open
//! ones, the person's and others', and a chat reads only those of accounts whose mail may go to
//! its model ([`Session::commitments_for`]).

mod commands;
mod extract;

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{COMMITMENT_CLOSED_DAYS, COMMITMENTS_DOC, COMMITMENTS_KEPT, Commitment, LEDGER_LOOKED_MOST, Owes, commitment_id_from};
use crate::{AiProfile, CmdError, Session};

/// Open commitments `loops.open` lists of each side, at most.
const OPENED_MOST: usize = 200;
const DAY: i64 = 86_400;

/// The file as read: each commitment on its own, so one that isn't one leaves the rest.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Read {
    commitments: Vec<Value>,
    looked: Vec<Value>,
}

/// The file as written.
#[derive(Serialize)]
struct Written<'a> {
    commitments: &'a [Commitment],
    looked: &'a VecDeque<String>,
}

/// The commitments a file holds, each made sound; those that can't be one, and a second of one
/// id, left out; the newest [`COMMITMENTS_KEPT`].
fn sound(values: Vec<Value>) -> Vec<Commitment> {
    let skip = values.len().saturating_sub(COMMITMENTS_KEPT);
    let mut out: Vec<Commitment> = Vec::new();
    for value in values.into_iter().skip(skip) {
        let Some(c) = serde_json::from_value::<Commitment>(value).ok().and_then(Commitment::sound) else { continue };
        if !out.iter().any(|o| o.id == c.id) {
            out.push(c);
        }
    }
    out
}

/// `items` as kept at `now`: those done or dismissed past [`COMMITMENT_CLOSED_DAYS`] dropped,
/// then the oldest found while there are more than [`COMMITMENTS_KEPT`].
fn pruned(items: Vec<Commitment>, now: i64) -> Vec<Commitment> {
    let cutoff = now.saturating_sub(COMMITMENT_CLOSED_DAYS.saturating_mul(DAY));
    let mut kept: Vec<Commitment> = items.into_iter().filter(|c| !c.state.closed() || c.changed >= cutoff).collect();
    kept.sort_by_key(|c| c.found);
    let over = kept.len().saturating_sub(COMMITMENTS_KEPT);
    kept.drain(..over);
    kept
}

/// Open commitments as `loops.open` lists them: due first, the soonest first, then the newest
/// found.
pub(super) fn opened<'a>(items: impl Iterator<Item = &'a Commitment>) -> Vec<Value> {
    open_ones(items).into_iter().map(shown).collect()
}

/// The open ones of `items`, due first, the soonest first, then the newest found; at most
/// [`OPENED_MOST`] of each side.
pub(super) fn open_ones<'a>(items: impl Iterator<Item = &'a Commitment>) -> Vec<&'a Commitment> {
    let mut open: Vec<&Commitment> = items.filter(|c| !c.state.closed()).collect();
    open.sort_by(|a, b| match (&a.due, &b.due) {
        (Some(x), Some(y)) => x.cmp(y).then(b.found.cmp(&a.found)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.found.cmp(&a.found),
    });
    let (mut mine, mut theirs) = (0usize, 0usize);
    open.retain(|c| {
        let n = if c.who == Owes::Me { &mut mine } else { &mut theirs };
        *n = n.saturating_add(1);
        *n <= OPENED_MOST
    });
    open
}

/// A commitment as commands show it: as kept, its state named.
pub(crate) fn shown(c: &Commitment) -> Value {
    let mut v = json!(c);
    v["state"] = json!(c.state.name());
    if let super::CommitmentState::Done { by_mail, .. } = &c.state {
        v["doneBy"] = json!(if by_mail.is_some() { "mail" } else { "you" });
        v["doneByMessage"] = json!(by_mail);
    }
    v
}

impl Session {
    /// The ledger, read from its file the first time.
    fn commitments_load(&mut self) {
        let c = &mut self.loops.commitments;
        if c.read {
            return;
        }
        c.read = true;
        match self.sealed_doc::<Read>(COMMITMENTS_DOC) {
            Ok(Some(read)) => {
                let c = &mut self.loops.commitments;
                c.items = sound(read.commitments);
                let skip = read.looked.len().saturating_sub(LEDGER_LOOKED_MOST);
                c.looked = read.looked.iter().skip(skip).filter_map(|id| super::message_id(id.as_str()?)).collect();
            }
            Ok(None) => self.loops.commitments.locked = true,
            Err(e) => {
                log::warn!("the commitments couldn't be read: {e}");
                self.loops.commitments.unread = true;
            }
        }
    }

    /// Every commitment, oldest found first.
    pub fn commitment_items(&mut self) -> &[Commitment] {
        self.commitments_load();
        &self.loops.commitments.items
    }

    /// Whether the ledger is sealed with a key this computer's keychain hasn't.
    pub fn commitments_locked(&mut self) -> bool {
        self.commitments_load();
        self.loops.commitments.locked
    }

    /// The open commitments the person owes, and those owed them, as `loops.open` lists them.
    pub(crate) fn commitments_opened(&mut self) -> Value {
        let items = self.commitment_items();
        json!({
            "mine": opened(items.iter().filter(|c| c.who == Owes::Me)),
            "theirs": opened(items.iter().filter(|c| c.who == Owes::Them)),
        })
    }

    /// The commitments a chat asked of `profile` may read: those of the accounts whose mail may
    /// go to it (owner decision 3's rule, as for what's remembered), oldest found first.
    pub fn commitments_for(&mut self, profile: &AiProfile) -> Vec<Commitment> {
        self.commitments_load();
        let allowed = |c: &&Commitment| self.prefs.ai.allows(profile, Some(&c.account));
        self.loops.commitments.items.iter().filter(allowed).cloned().collect()
    }

    /// Whether the ledger can be changed now: read, and not sealed with a key this keychain
    /// hasn't.
    fn commitments_writable(&mut self) -> Result<(), CmdError> {
        self.commitments_load();
        if self.loops.commitments.locked {
            return Err(CmdError::Disabled("the commitments are locked: their key isn't in this computer's keychain".into()));
        }
        // Written now, the commitments this run couldn't read would be lost.
        if self.loops.commitments.unread {
            return Err(CmdError::Failed(
                "the commitments couldn't be read, so they aren't saved over: try again once MailCraft starts again".into(),
            ));
        }
        Ok(())
    }

    /// `items` made the ledger (pruned), and written.
    fn commitments_keep(&mut self, items: Vec<Commitment>) -> Result<(), CmdError> {
        self.commitments_writable()?;
        let items = pruned(items, self.clock.now);
        let looked = self.loops.commitments.looked.clone();
        self.keep_sealed_doc(COMMITMENTS_DOC, &Written { commitments: &items, looked: &looked }).map_err(|e| CmdError::Failed(e.to_string()))?;
        self.loops.commitments.items = items;
        Ok(())
    }

    /// Commitment `id`, as it is now.
    pub(crate) fn commitment(&mut self, id: &str) -> Result<Commitment, CmdError> {
        self.commitments_load();
        let known = self.loops.commitments.items.iter().find(|c| c.id == id).cloned();
        known.ok_or_else(|| CmdError::Params(format!("no commitment {}", super::cut(id, 40))))
    }

    /// Commitment `id` changed by `change`, kept.
    fn commitment_update(&mut self, id: &str, change: impl FnOnce(&mut Commitment)) -> Result<Commitment, CmdError> {
        let mut c = self.commitment(id)?;
        change(&mut c);
        c.changed = self.clock.now;
        let items = self.loops.commitments.items.iter().map(|o| if o.id == c.id { c.clone() } else { o.clone() }).collect();
        self.commitments_keep(items)?;
        Ok(c)
    }

    /// A fresh commitment id: none of `taken` has it.
    fn commitment_id(&mut self, taken: &[Commitment]) -> Result<String, CmdError> {
        for _ in 0..16 {
            let id = commitment_id_from(self.random());
            if !taken.iter().any(|c| c.id == id) {
                return Ok(id);
            }
        }
        Err(CmdError::Failed("no fresh id for a commitment".into()))
    }

    /// A removed account's commitments deleted, and its mail no longer read for them: what its
    /// mail said goes with it, as its loops do.
    pub(crate) fn commitments_forget_account(&mut self, account: &str) {
        self.prefs.ai.commitments.remove(account);
        self.loops.commitments.let_go(account);
        self.commitments_load();
        if !self.loops.commitments.items.iter().any(|c| c.account == account) {
            return;
        }
        let items = self.loops.commitments.items.iter().filter(|c| c.account != account).cloned().collect();
        if let Err(e) = self.commitments_keep(items) {
            log::warn!("a removed account's commitments couldn't be deleted: {e}");
        }
    }

    /// `n` questions asked today already, as if they were (the day's limit tested without asking
    /// them all).
    #[cfg(test)]
    pub(crate) fn commitments_asked_today(&mut self, n: u32) {
        self.loops.commitments.day = self.clock.local_day(self.clock.now);
        self.loops.commitments.asked = n;
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Session {
    /// `c` kept in the ledger, as it is: for the tests of the crates over the engine (the
    /// window's), which have no model to find one with.
    pub fn commitment_keep_for_tests(&mut self, c: Commitment) -> Result<(), CmdError> {
        self.commitments_load();
        let items = self.loops.commitments.items.iter().cloned().chain([c]).collect();
        self.commitments_keep(items)
    }
}
