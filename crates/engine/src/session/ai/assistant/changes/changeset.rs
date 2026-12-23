//! What a run of MailCraft's AI changed: each change it made, approved by the person or under
//! their Always allow, kept with the chat (sealed with it, never in the record of what went where
//! nor the log) with the Undo records that put it back. So one change, or all a run made, can be
//! undone later, after a restart too, and from the command line. A change made under Always
//! allow stays off the window's Undo list, so Ctrl+Z still undoes the person's own last action;
//! one they approved stays on it, as before, and is undone once only.
//!
//! Undo is best effort: a message a sync or the person moved since isn't forced back, and each
//! record that couldn't be put back is said, with why.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::session::Undo;
use crate::{CmdError, CmdResult};

/// The most runs a chat keeps what they changed for.
const CHANGESETS_MOST: usize = 50;
/// The most changes one run keeps.
const MADE_MOST: usize = 200;
/// What the model is told of a change made under Always allow, in place of "Approved."
pub(in crate::session::ai::assistant) const MADE_BY_ALWAYS: &str = "Made under the person's Always allow (they can undo it).";

/// What one run changed: begun by the person's turn `turn`, said at `said`, at `at` (Unix
/// seconds). What they said, changed and sent again, is another turn at the same place, said
/// later: a run of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Changeset {
    pub turn: usize,
    pub said: i64,
    pub at: i64,
    pub made: Vec<Made>,
}

/// One change made: its call, its card's line, how it came to be made, how many messages it
/// touched, and the Undo records that put it back (as JSON: one a later or earlier version can't
/// read is said so when it's undone, never fatal).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Made {
    pub call: String,
    pub what: String,
    pub by: MadeBy,
    pub messages: usize,
    pub undo: Vec<Value>,
    pub undone: bool,
    /// Made under Always allow: the rule that let it be, as it was then (fork issue 188), for
    /// its card to say and lead to where the rule is forgotten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<MadeUnder>,
}

/// The Always allow rule a change was made under: its kind of change and where it applies.
/// Its accounts are the rule's own, which the person may have changed since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MadeUnder {
    pub action: crate::allowing::Allowable,
    pub source: crate::allowing::AllowSource,
}

/// How a change came to be made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MadeBy {
    /// The person approved it.
    #[default]
    Approved,
    /// Under one of the person's Always allow rules, unasked.
    Always,
}

/// Whether a record read back from a chat is one of those its changes leave, and puts back
/// nothing that lasts: a chat kept as a plain file (gap 41) could be changed by anything on this
/// computer, and a record that deleted mail for good, or added a rule, would be obeyed.
fn kept_safe(u: &Undo) -> bool {
    use mailcraft_model::{Flag, Op};
    // Read and flagged alone: a message marked \Deleted goes for good at the next expunge.
    let marks = |ops: &[(String, Vec<Op>)]| {
        ops.iter().flat_map(|(_, ops)| ops).all(|op| {
            matches!(
                op,
                Op::SetFlag { flag: Flag::Seen | Flag::Flagged, .. } | Op::SetKeyword { .. } | Op::SetFollowUp { .. } | Op::SetReminder { .. }
            )
        })
    };
    match u {
        Undo::Ops { ops } | Undo::FollowUp { ops, .. } => marks(ops),
        // A subject put back (`mail.editSubject`, which `run_command` may run): only words change.
        Undo::Move { .. } | Undo::DraftSaved { .. } | Undo::TaskMade { .. } | Undo::TaskWas { .. } | Undo::Subject { .. } => true,
        // Deletes only what MailCraft's own list says it filed, whatever the record names.
        Undo::Filed { .. } => true,
        _ => false,
    }
}

/// The person's turn the run going on now began with: the last thing they said, by its place
/// and when it was said.
fn run_turn(chat: &Chat) -> (usize, i64) {
    let said = chat.turns.iter().rposition(|t| t.turn.role == AiRole::User && !t.turn.text.trim().is_empty());
    said.and_then(|n| chat.turns.get(n).map(|t| (n, t.at))).unwrap_or((0, 0))
}

impl Changeset {
    /// Whether it's what the run begun by the person's turn `run` changed.
    fn of(&self, run: (usize, i64)) -> bool {
        (self.turn, self.said) == run
    }
}

impl Chat {
    /// What the run going on now made unasked so far: since the person last spoke.
    pub(in crate::session::ai::assistant) fn made_unasked(&self) -> crate::allowing::RunSoFar {
        let turn = run_turn(self);
        let made = self.changesets.iter().filter(|c| c.of(turn)).flat_map(|c| &c.made).filter(|m| m.by == MadeBy::Always);
        made.fold(crate::allowing::RunSoFar::default(), |so_far, m| crate::allowing::RunSoFar {
            changes: so_far.changes.saturating_add(1),
            messages: so_far.messages.saturating_add(m.messages),
        })
    }

    /// The Always allow rule call `call`'s change was made under, where one was (the newest
    /// made by that call: a call's id comes again in another version of the chat).
    pub fn allowed_under(&self, call: &str) -> Option<&MadeUnder> {
        self.changesets.iter().rev().flat_map(|set| set.made.iter().rev()).find(|m| m.call == call).and_then(|m| m.under.as_ref())
    }

    /// The change call `call` just made was made under rule `under`: kept with it.
    pub(in crate::session::ai::assistant) fn keep_under(&mut self, call: &str, under: MadeUnder) {
        if let Some(made) = self.changesets.iter_mut().rev().flat_map(|set| set.made.iter_mut().rev()).find(|m| m.call == call) {
            made.under = Some(under);
        }
    }

    /// Whether the run going on now has room to keep one more change.
    pub(in crate::session::ai::assistant) fn has_room(&self) -> bool {
        let turn = run_turn(self);
        self.changesets.iter().find(|c| c.of(turn)).is_none_or(|c| c.made.len() < MADE_MOST)
    }

    /// `made` kept with the run going on now (begun at `now` when it's the first).
    fn keep_made(&mut self, made: Made, now: i64) {
        let turn = run_turn(self);
        if !self.changesets.iter().any(|c| c.of(turn)) {
            self.changesets.push(Changeset { turn: turn.0, said: turn.1, at: now, made: Vec::new() });
            let over = self.changesets.len().saturating_sub(CHANGESETS_MOST);
            self.changesets.drain(..over);
        }
        if let Some(c) = self.changesets.iter_mut().find(|c| c.of(turn))
            && c.made.len() < MADE_MOST
        {
            c.made.push(made);
        }
    }

    /// The changes made of the run begun at turn `turn`, the newest (an earlier version of the
    /// chat may have one there too); none: the last run that made any.
    fn made_of(&self, turn: Option<usize>) -> Option<&Changeset> {
        match turn {
            Some(t) => self.changesets.iter().rev().find(|c| c.turn == t),
            None => self.changesets.iter().rev().find(|c| c.made.iter().any(|m| !m.undone)),
        }
    }
}

impl Session {
    /// `change`, for `chat`'s call `call` (its card's line `what`, touching `messages`
    /// messages), made by `by`, and kept with the run: the Undo records it left are kept with
    /// it. Made under Always allow, they're taken off the window's Undo list again.
    pub(in crate::session::ai::assistant) fn make_recorded(
        &mut self,
        chat: &mut Chat,
        call: &str,
        what: &str,
        messages: usize,
        by: MadeBy,
        change: Change,
    ) -> Result<(String, Vec<Found>), String> {
        let (stack, given) = (self.undo.clone(), self.undo_given);
        let done = self.apply_change(change);
        let added = usize::try_from(self.undo_given.wrapping_sub(given)).unwrap_or(usize::MAX).min(self.undo.len());
        let records: Vec<Value> = self.undo.iter().skip(self.undo.len().saturating_sub(added)).filter_map(|u| serde_json::to_value(u).ok()).collect();
        if by == MadeBy::Always {
            self.undo = stack;
            self.undo_given = given;
        }
        if done.is_ok() || !records.is_empty() {
            let made = Made { call: call.to_string(), what: what.to_string(), by, messages, undo: records, undone: false, under: None };
            chat.keep_made(made, self.clock.now);
        }
        done
    }

    /// Undo what chat `id`'s call `call` made, or (`call` none) all its run begun at `turn`
    /// made (none: its last that made any), newest first: what was put back, and what couldn't
    /// be, with why.
    pub(in crate::session::ai::assistant) fn assistant_undo_made(&mut self, id: &str, call: Option<&str>, turn: Option<usize>) -> CmdResult {
        let mut chat = self.take_chat(id)?;
        let calls: Vec<(usize, usize)> = match call {
            // The newest: a call's id comes again in another version of the chat.
            Some(c) => chat
                .changesets
                .iter()
                .enumerate()
                .flat_map(|(n, set)| set.made.iter().enumerate().filter(|(_, m)| m.call == c).map(move |(k, _)| (n, k)))
                .last()
                .into_iter()
                .collect(),
            None => match chat.made_of(turn).and_then(|set| chat.changesets.iter().position(|c| std::ptr::eq(c, set))) {
                Some(n) => chat.changesets.get(n).map(|set| (0..set.made.len()).map(|k| (n, k)).collect()).unwrap_or_default(),
                None => Vec::new(),
            },
        };
        let calls: Vec<(usize, usize)> =
            calls.into_iter().filter(|(n, k)| chat.changesets.get(*n).and_then(|s| s.made.get(*k)).is_some_and(|m| !m.undone)).collect();
        if calls.is_empty() {
            self.put_chat(chat);
            return Err(CmdError::Disabled("nothing it made is left to undo there".into()));
        }
        let (mut undone, mut failed) = (Vec::new(), Vec::new());
        for (n, k) in calls.into_iter().rev() {
            let Some(made) = chat.changesets.get(n).and_then(|s| s.made.get(k)).cloned() else { continue };
            let (why, left) = self.made_back(&made);
            if let Some(m) = chat.changesets.get_mut(n).and_then(|s| s.made.get_mut(k)) {
                m.undone = why.is_none();
                // What's left to try again; none of it: as it was, to say again why not.
                if why.is_none() || !left.is_empty() {
                    m.undo = left;
                }
            }
            match why {
                None => {
                    if let Some(r) = chat.run_mut(&made.call) {
                        r.undone = true;
                    }
                    undone.push(made.what.clone());
                }
                Some(why) => failed.push(json!({"what": made.what, "why": why})),
            }
        }
        if !undone.is_empty() {
            let mut note = chat.undone_note.take().map(|n| format!("{n}; ")).unwrap_or_default();
            note.push_str(&undone.join("; "));
            chat.undone_note = Some(note);
        }
        self.put_chat(chat);
        Ok(json!({"undone": undone, "failed": failed}))
    }

    /// Chat `id`'s call `call`, a write to memory its card undid (`memory.undoCall`): its card
    /// says so, and the model is told with what the person says next, as of a change undone. A
    /// chat deleted since has nothing to say it in.
    pub(in crate::session::ai) fn assistant_memory_undone(&mut self, id: &str, call: &str) {
        let Ok(mut chat) = self.take_chat(id) else { return };
        if let Some(run) = chat.run_mut(call).filter(|r| !r.undone) {
            run.undone = true;
            let what = run.what.clone();
            let mut note = chat.undone_note.take().map(|n| format!("{n}; ")).unwrap_or_default();
            note.push_str(&what);
            chat.undone_note = Some(note);
        }
        self.put_chat(chat);
    }

    /// Undo in the window put back `u`, an entry of its list (`again`: what of it is left to
    /// try again): a change the person approved keeps it in its chat too, which keeps it no
    /// more, so Undo all doesn't put it back a second time over what was done since.
    pub(crate) fn assistant_window_undid(&mut self, u: &Undo, again: Option<&Undo>) {
        let Ok(record) = serde_json::to_value(u) else { return };
        let again = again.and_then(|a| serde_json::to_value(a).ok());
        let a = &mut self.ai.assistant;
        for (id, chat) in a.chats.iter_mut() {
            let found = chat.changesets.iter_mut().rev().flat_map(|set| set.made.iter_mut().rev()).find_map(|m| {
                let at = if m.undone || m.by != MadeBy::Approved { None } else { m.undo.iter().rposition(|r| *r == record) };
                at.map(|at| (m, at))
            });
            let Some((made, at)) = found else { continue };
            match (&again, made.undo.get_mut(at)) {
                (Some(again), Some(slot)) => *slot = again.clone(),
                _ => {
                    made.undo.remove(at);
                }
            }
            let call = (made.undo.is_empty()).then(|| {
                made.undone = true;
                made.call.clone()
            });
            if let Some(r) = call.and_then(|c| chat.run_mut(&c)) {
                r.undone = true;
            }
            a.changed.insert(id.clone());
            return;
        }
    }

    /// Whether `u` puts back marks on messages none of which is where it was any more (a sync,
    /// or the person, moved them on): put back, it would change nothing, and say it had. Looked
    /// for in their folders, not the list on view.
    fn marks_gone(&mut self, u: &Undo) -> bool {
        let ops = match u {
            Undo::Ops { ops } | Undo::FollowUp { ops, .. } => ops,
            _ => return false,
        };
        let keys: Vec<MessageKey> = ops.iter().flat_map(|(_, ops)| ops.iter().flat_map(mailcraft_model::Op::keys)).cloned().collect();
        !keys.is_empty() && keys.iter().all(|k| self.shared_of(k).is_none())
    }

    /// The Undo records `made` kept, put back newest first: one still on the window's Undo list
    /// is taken off it, so it isn't undone twice. Why not all of it (none: all of it), and the
    /// records left to try again (a server still moving the mail, or a record this version
    /// can't read).
    fn made_back(&mut self, made: &Made) -> (Option<String>, Vec<Value>) {
        // It changed nothing (marked as it was already): nothing to put back.
        let (mut why, mut left) = (None, Vec::new());
        for record in made.undo.iter().rev() {
            let Ok(u) = serde_json::from_value::<Undo>(record.clone()) else {
                why.get_or_insert_with(|| "it can't be undone in this version of MailCraft".to_string());
                left.insert(0, record.clone());
                continue;
            };
            if !kept_safe(&u) {
                why.get_or_insert_with(|| "it can't be undone from its chat: use Undo in the window".to_string());
                continue;
            }
            if let Some(at) = self.undo.iter().rposition(|w| *w == u) {
                self.undo.remove(at);
            }
            if self.marks_gone(&u) {
                why.get_or_insert_with(|| "the message has moved since, so its marks can't be put back here".to_string());
                continue;
            }
            let (done, again) = self.undo_apply(u);
            if let Some(again) = again {
                why.get_or_insert_with(|| "it's still being moved or saved: try again in a moment".to_string());
                if let Ok(v) = serde_json::to_value(&again) {
                    left.insert(0, v);
                }
            } else if let Err(e) = done {
                why.get_or_insert_with(|| said(&e));
            }
        }
        (why, left)
    }
}

#[cfg(test)]
mod tests;
