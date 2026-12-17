//! Where open loops are kept: one document, `loops.json`, sealed with the chats' key where the
//! session has the keychain, plain where it hasn't (the CLI, a portable copy, the browser, the
//! phones: gap 41's rule). It's read the first time it's wanted, as hostile: a damaged file is
//! set aside as `.bad` and never written over, one that can't be read at all (the disk, its
//! permissions) isn't written over that run either, one sealed with a key this keychain hasn't is
//! left as it is (and loops can't change while it's locked), and each loop in it is made sound
//! or left out. Writes go through the store's later writes, as the chats' do.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{LOOPS_DOC, LoopItem, Step, Trigger, next};
use crate::{CmdError, Session};

/// Open loops at most: a new one past this is refused.
pub const OPEN_MOST: usize = 200;
/// Loops kept at most, open and closed: the oldest closed go first.
pub const KEPT_MOST: usize = 500;
/// Days a done or failed loop is kept after it last changed.
pub const CLOSED_KEPT_DAYS: i64 = 90;
const DAY: i64 = 86_400;

/// The file as read: each loop on its own, so one that isn't one leaves the rest.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Read {
    loops: Vec<Value>,
}

/// The file as written.
#[derive(Serialize)]
struct Written<'a> {
    loops: &'a [LoopItem],
}

/// The loops a file holds, each made sound; those that can't be one, and a second of one id,
/// left out; the first [`KEPT_MOST`].
pub(crate) fn sound_loops(values: Vec<Value>) -> Vec<LoopItem> {
    let mut out: Vec<LoopItem> = Vec::new();
    for value in values {
        if out.len() >= KEPT_MOST {
            break;
        }
        let Some(item) = serde_json::from_value::<LoopItem>(value).ok().and_then(LoopItem::sound) else { continue };
        if !out.iter().any(|o| o.id == item.id) {
            out.push(item);
        }
    }
    out
}

/// `items` as kept at `now`: done or failed ones past [`CLOSED_KEPT_DAYS`] dropped, then the
/// oldest closed ones while there are more than [`KEPT_MOST`].
pub(crate) fn pruned(items: Vec<LoopItem>, now: i64) -> Vec<LoopItem> {
    let cutoff = now.saturating_sub(CLOSED_KEPT_DAYS.saturating_mul(DAY));
    let mut kept: Vec<LoopItem> = items.into_iter().filter(|l| !l.state.closed() || l.updated >= cutoff).collect();
    while kept.len() > KEPT_MOST {
        let oldest = kept.iter().enumerate().filter(|(_, l)| l.state.closed()).min_by_key(|(_, l)| l.updated).map(|(i, _)| i);
        match oldest {
            Some(i) => {
                kept.remove(i);
            }
            None => kept.truncate(KEPT_MOST),
        }
    }
    kept
}

impl Session {
    /// The loops, read from their file the first time.
    fn loops_load(&mut self) {
        if self.loops.read {
            return;
        }
        self.loops.read = true;
        match self.sealed_doc::<Read>(LOOPS_DOC) {
            Ok(Some(read)) => self.loops.items = sound_loops(read.loops),
            Ok(None) => self.loops.locked = true,
            Err(e) => {
                log::warn!("the open loops couldn't be read: {e}");
                self.loops.unread = true;
            }
        }
    }

    /// Every loop, oldest first.
    pub fn loop_items(&mut self) -> &[LoopItem] {
        self.loops_load();
        &self.loops.items
    }

    /// Whether the loops are sealed with a key this computer's keychain hasn't.
    pub fn loops_locked(&mut self) -> bool {
        self.loops_load();
        self.loops.locked
    }

    /// Loop `id`, as it is now.
    pub(crate) fn loop_item(&mut self, id: &str) -> Result<LoopItem, CmdError> {
        self.loops_load();
        self.loops.items.iter().find(|l| l.id == id).cloned().ok_or_else(|| no_loop(id))
    }

    /// Whether the loops can be changed now: read, and not sealed with a key this keychain hasn't.
    pub(crate) fn loops_writable(&mut self) -> Result<(), CmdError> {
        self.loops_load();
        if self.loops.locked {
            return Err(CmdError::Disabled("the open loops are locked: their key isn't in this computer's keychain".into()));
        }
        // Written now, the loops this run couldn't read would be lost.
        if self.loops.unread {
            return Err(CmdError::Failed("the open loops couldn't be read, so they aren't saved over: try again once MailCraft starts again".into()));
        }
        Ok(())
    }

    /// `items` made the loops (pruned), and written.
    fn loops_keep(&mut self, items: Vec<LoopItem>) -> Result<(), CmdError> {
        self.loops_writable()?;
        let items: Vec<LoopItem> = pruned(items, self.clock.now).into_iter().map(super::attention::settled).collect();
        self.keep_sealed_doc(LOOPS_DOC, &Written { loops: &items }).map_err(|e| CmdError::Failed(e.to_string()))?;
        let told = super::attention::newly_needing(&self.loops.items, &items);
        self.loops.items = items;
        self.loops_tell(told);
        Ok(())
    }

    /// `item` added, unless there are [`OPEN_MOST`] open already.
    pub(crate) fn loop_add(&mut self, item: LoopItem) -> Result<(), CmdError> {
        self.loops_load();
        if self.loops.items.iter().filter(|l| !l.state.closed()).count() >= OPEN_MOST {
            return Err(CmdError::Failed(format!("there are {OPEN_MOST} open loops already: close some first")));
        }
        if self.loops.items.iter().any(|l| l.id == item.id) {
            return Err(CmdError::Failed("a loop of that id is kept already".into()));
        }
        let items = self.loops.items.iter().cloned().chain([item]).collect();
        self.loops_keep(items)
    }

    /// `trigger` happened to loop `id`: the loop after it kept, and whether the agent is woken.
    pub(crate) fn loop_step(&mut self, id: &str, trigger: Trigger) -> Result<Step, CmdError> {
        self.loop_step_then(id, trigger, |_| {})
    }

    /// `trigger` happened to loop `id`, and `then` changed the loop after it further: kept as one
    /// change.
    pub(crate) fn loop_step_then(&mut self, id: &str, trigger: Trigger, then: impl FnOnce(&mut LoopItem)) -> Result<Step, CmdError> {
        let item = self.loop_item(id)?;
        let mut step = next(&item, trigger, self.clock.now).map_err(|e| CmdError::Disabled(e.to_string()))?;
        then(&mut step.item);
        self.loop_put(step.item.clone())?;
        Ok(step)
    }

    /// Loop `id` changed by `change` (no trigger: what the state machine doesn't say), kept.
    pub(crate) fn loop_update(&mut self, id: &str, change: impl FnOnce(&mut LoopItem)) -> Result<LoopItem, CmdError> {
        let mut item = self.loop_item(id)?;
        change(&mut item);
        item.updated = self.clock.now;
        self.loop_put(item.clone())?;
        Ok(item)
    }

    /// `item` kept in place of the loop of its id, as it is (no state moved: [`Session::loop_step`]
    /// moves it).
    pub(crate) fn loop_put(&mut self, item: LoopItem) -> Result<(), CmdError> {
        self.loop_item(&item.id)?;
        let items = self.loops.items.iter().map(|l| if l.id == item.id { item.clone() } else { l.clone() }).collect();
        self.loops_keep(items)
    }

    /// Loop `id` deleted, and its wakes let go.
    pub(crate) fn loop_remove(&mut self, id: &str) -> Result<(), CmdError> {
        self.loop_item(id)?;
        let items = self.loops.items.iter().filter(|l| l.id != id).cloned().collect();
        self.loops_keep(items)?;
        self.loops.wakes.forget(id);
        Ok(())
    }

    /// A removed account's loops deleted: what its mail said goes with it, as its chats and
    /// standing instructions do.
    pub(crate) fn loops_forget_account(&mut self, account: &str) {
        self.commitments_forget_account(account);
        self.loops_load();
        if !self.loops.items.iter().any(|l| l.account == account) {
            return;
        }
        let gone: Vec<String> = self.loops.items.iter().filter(|l| l.account == account).map(|l| l.id.clone()).collect();
        for id in &gone {
            self.loops.wakes.forget(id);
        }
        let items = self.loops.items.iter().filter(|l| l.account != account).cloned().collect();
        if let Err(e) = self.loops_keep(items) {
            log::warn!("a removed account's open loops couldn't be deleted: {e}");
        }
    }

    /// A fresh loop id: none kept has it (40 random bits against at most [`KEPT_MOST`] kept: a
    /// second try is already rare).
    pub(crate) fn loop_id(&mut self) -> Result<String, CmdError> {
        self.loops_load();
        for _ in 0..16 {
            let id = super::id_from(self.random());
            if !self.loops.items.iter().any(|l| l.id == id) {
                return Ok(id);
            }
        }
        Err(CmdError::Failed("no fresh id for a loop".into()))
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Session {
    /// `item` kept as a loop, as it is: for the tests of the crates over the engine (the
    /// window's), which have no other way to make one the agent works on.
    pub fn loop_keep_for_tests(&mut self, item: LoopItem) -> Result<(), CmdError> {
        self.loop_add(item)
    }
}

/// The error for a loop that isn't kept.
fn no_loop(id: &str) -> CmdError {
    CmdError::Params(format!("no loop {}", super::cut(id, 40)))
}
