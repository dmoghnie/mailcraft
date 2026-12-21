//! The session: Undo, what each change the user made remembers to put it back, and putting it
//! back. A record can be kept as JSON (`Serialize`), so a run of MailCraft's AI can keep what
//! it changed with its chat and put it all back later, after a restart too: every variant must
//! stay serializable, and one a later or earlier version can't read is said so, never fatal.

use std::collections::VecDeque;

use super::*;

/// A change the user made that Undo can put back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "undo", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Undo {
    /// Messages moved (deleted to Deleted Items, archived, moved), by account: where they went,
    /// and each one's Message-ID (a move gives them new keys, so they're found again in that
    /// folder by it) with the folder it's moved back to. One action over several accounts (All
    /// Inboxes) is one entry.
    Move { moves: Vec<(String, String, Vec<(String, String)>)> },
    /// Flags or keywords changed: the changes that put them back, by account.
    Ops { ops: Vec<(String, Vec<Op>)> },
    /// Follow-ups changed (flagged, cleared, marked complete, a reminder given): the flag,
    /// keyword and reminder changes that put them back, by account, and each message's due and
    /// done days and reminder as MailCraft kept them.
    FollowUp { ops: Vec<(String, Vec<Op>)>, days: Vec<FollowUpWas> },
    /// A folder deleted into Deleted Items: its account, where it went (`from`) and where it was
    /// (`to`).
    Folder { account: String, from: String, to: String },
    /// A message's subject changed (issue #392): the message, and the subject it had.
    Subject { key: MessageKey, subject: String },
    /// An event dragged to another time, or its edge to another start or end (`event.move`): it
    /// (that occurrence alone, when given) moved back as far.
    EventMove { uid: String, by: i64, occurrence: Option<i64>, edge: Option<crate::session::pim::Edge> },
    /// An event moved to another calendar of its account alone (`event.update`'s `calendar`,
    /// issue #279): its account (a meeting can be in two under one uid), it, and the calendar it
    /// was in, to move it back to.
    EventCalendar { account: String, uid: String, calendar: String },
    /// A rule MailCraft's AI deleted (`now` none: put back at its place `at`) or changed (to
    /// `now`: put back as it `was`).
    Rule { at: usize, was: Box<mailcraft_model::organize::Rule>, now: Option<Box<mailcraft_model::organize::Rule>> },
    /// A deal changed by hand (`hub.save`): the changes that put its fields and links back, and
    /// how many times the store had been restored then ([`crate::hub::Hub::restores`]).
    Deal { writes: Vec<crate::hub::HubWrite>, restores: u32 },
    /// The words ignored everywhere, cleared (`spelling.ignoreAll`'s `clear`): ignored again.
    IgnoredWords { words: BTreeSet<String> },
    /// A contact group made, changed or deleted (gap 25): its account and UID, and its card as
    /// it was (`None`: it was made, and goes again).
    ContactGroup { account: String, uid: String, was: Option<Box<mailcraft_model::pim::StoredCard>> },
    /// A task added (an approved proposal of MailCraft's AI): its account and UID, deleted again,
    /// and the task as it was added (`left`): the person's own edits to a task aren't on Undo's
    /// list, so one they edited since is left as it is.
    TaskMade { account: String, uid: String, left: Box<mailcraft_model::pim::Task> },
    /// A task changed (an approved proposal of MailCraft's AI): its account and UID, the task as
    /// it was, the done copy marking a repeating one done made (`copy`), which goes again, and
    /// the task as the change left it (`left`): edited since, it's left as it is.
    TaskWas { account: String, uid: String, was: Box<mailcraft_model::pim::Task>, left: Box<mailcraft_model::pim::Task>, copy: Option<String> },
    /// A draft filed in Drafts with nothing open (MailCraft's AI's): its account, Message-ID and
    /// when it was filed. Put back by deleting it, only while a draft with that Message-ID is
    /// there: saved again since, it's the person's.
    DraftSaved { account: String, message_id: String, at: i64 },
    /// Documents MailCraft's AI filed in a folder as messages: its account, the folder, their
    /// Message-IDs and when. Put back by deleting them, only those its own list says it filed
    /// there (`ai/assistant/changes/filing/ledger.rs`): naming any other message deletes nothing.
    Filed { account: String, folder: String, message_ids: Vec<String>, at: i64 },
    /// A memory the person added, changed, kept or deleted: the change in the memory book's
    /// journal, undone while the memory is still as it left it.
    Memory { change: u64 },
    /// Something taken off Favorites (issue #408).
    Favorite(Favorite),
    /// A grant taken away from one of MailCraft's own agents (`agent.revoke`, issue #236): the
    /// agent, by id, and that kind of grant as it was. Putting it back widens what the agent
    /// may use, so only the person's Undo does: never an AI agent's.
    AgentGrant { agent: String, was: crate::blueprints::GrantPart },
}

/// What's in Favorites: All Inboxes, All Sent, or a folder and its place there. Tagged in its
/// own field, so [`Undo::Favorite`] is kept as one JSON object as the other variants are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "favorite", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Favorite {
    AllInboxes,
    AllSent,
    Folder { folder: FolderRef, at: usize },
}

/// A message's follow-up as MailCraft kept it, for Undo: by its follow-up id, its due and done
/// days and when it reminded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowUpWas {
    pub id: String,
    pub due: Option<i64>,
    pub done: Option<i64>,
    pub reminder: Option<i64>,
}

/// Changes Undo remembers.
const UNDO_DEPTH: usize = 20;

impl Session {
    pub(crate) fn remember(&mut self, u: Undo) {
        self.undo.push(u);
        self.undo_given = self.undo_given.wrapping_add(1);
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
    }

    /// Put the last change back (Undo). An AI agent's puts back none in an account kept from
    /// agents, and leaves it to be undone (found in the twenty-fourth review: the user's own
    /// change there, put back by an agent's Undo).
    pub fn undo_last(&mut self) -> CmdResult {
        if let Some(u) = self.undo.last()
            && self.undo_accounts(u).iter().any(|a| !self.reaches(a))
        {
            return Err(CmdError::Disabled("the last change is in an account kept from AI agents".into()));
        }
        // A grant given back to one of MailCraft's own agents is the person's alone to give.
        if self.for_agent.get() && matches!(self.undo.last(), Some(Undo::AgentGrant { .. })) {
            return Err(CmdError::Disabled("the last change took a grant from one of MailCraft's agents: only the person gives it back".into()));
        }
        let u = self.undo.pop().ok_or_else(|| CmdError::Disabled("nothing to undo".into()))?;
        let (done, again) = self.undo_apply(u.clone());
        // An approved change of MailCraft's AI keeps it in its chat too: undone there no more.
        if done.is_ok() || again.is_some() {
            self.assistant_window_undid(&u, again.as_ref());
        }
        // What can't be put back yet is tried again at the next Undo.
        if let Some(again) = again {
            self.undo.push(again);
        }
        done
    }

    /// Put back the change `u` remembers: what was done, or why not; and what of it to try again
    /// (a move whose mail a server hasn't moved yet), which the caller keeps.
    pub(crate) fn undo_apply(&mut self, u: Undo) -> (CmdResult, Option<Undo>) {
        match u {
            Undo::Move { moves } => self.moves_back(moves),
            Undo::DraftSaved { account, message_id, at } => match self.draft_saved_back(&account, &message_id, at) {
                Ok(done) => (Ok(done), None),
                Err((e, keep)) => (Err(e), keep.then_some(Undo::DraftSaved { account, message_id, at })),
            },
            Undo::Filed { account, folder, message_ids, at } => match self.filed_back(&account, &folder, &message_ids, at) {
                Ok(done) => (Ok(done), None),
                Err((e, keep)) => (Err(e), keep.then_some(Undo::Filed { account, folder, message_ids, at })),
            },
            other => (self.undo_one(other), None),
        }
    }

    /// Put back `u`, which is never tried again: moves and drafts can be, and
    /// [`Session::undo_apply`] takes them first.
    fn undo_one(&mut self, u: Undo) -> CmdResult {
        match u {
            Undo::Ops { ops } => {
                for (account, ops) in ops {
                    for op in ops {
                        self.apply_op(&account, op);
                    }
                }
                Ok(serde_json::json!({ "undone": "changes" }))
            }
            Undo::FollowUp { ops, days } => {
                for (account, ops) in ops {
                    for op in ops {
                        self.apply_op(&account, op);
                    }
                }
                self.follow_up_back(days);
                Ok(serde_json::json!({ "undone": "changes" }))
            }
            Undo::Move { moves } => self.moves_back(moves).0,
            Undo::Folder { account, from, to } => self.folder_back(&account, &from, &to),
            Undo::Subject { key, subject } => self.subject_back(key, subject),
            Undo::EventMove { uid, by, occurrence, edge } => {
                crate::cmd::move_and_tell(self, &uid, by.saturating_neg(), occurrence, edge)?;
                Ok(serde_json::json!({ "undone": "event", "uid": uid }))
            }
            Undo::EventCalendar { account, uid, calendar } => {
                self.move_event_to(Some(&account), &uid, &calendar)?;
                Ok(serde_json::json!({ "undone": "event", "uid": uid, "calendar": calendar }))
            }
            Undo::Rule { at, was, now } => self.rule_back(at, *was, now.map(|n| *n)),
            Undo::IgnoredWords { words } => self.ignored_back(words),
            Undo::ContactGroup { account, uid, was } => self.contact_group_back(&account, &uid, was),
            Undo::Memory { change } => self.memory_undo(change),
            Undo::Deal { writes, restores } => {
                // The store restored from a backup since: its old fields would be saved over the
                // backup's deal, or make again one the backup hasn't (`Hub::restored`).
                if restores != self.hub.restores() {
                    return Err(CmdError::Failed("the deals were restored from a backup since: that change can't be put back".into()));
                }
                let deal = writes.first().map(|w| match w {
                    crate::hub::HubWrite::Save { deal } => deal.uid.clone(),
                    crate::hub::HubWrite::Link { deal, .. }
                    | crate::hub::HubWrite::Unlink { deal, .. }
                    | crate::hub::HubWrite::Follow { deal, .. } => deal.clone(),
                });
                self.hub.write_all(writes).map_err(|why| CmdError::Failed(format!("the deal can't be put back: {why}")))?;
                Ok(serde_json::json!({ "undone": "deal", "deal": deal }))
            }
            Undo::TaskMade { account, uid, left } => self.task_made_back(&account, &uid, &left),
            Undo::TaskWas { account, uid, was, left, copy } => self.task_was_back(&account, &uid, *was, &left, copy.as_deref()),
            Undo::DraftSaved { account, message_id, at } => self.draft_saved_back(&account, &message_id, at).map_err(|(e, _)| e),
            Undo::Filed { account, folder, message_ids, at } => self.filed_back(&account, &folder, &message_ids, at).map_err(|(e, _)| e),
            Undo::Favorite(what) => self.favorite_back(what),
            Undo::AgentGrant { agent, was } => self.agent_grant_back(&agent, was),
        }
    }

    /// The accounts a change kept for Undo is in (none named: in no one account's mail).
    fn undo_accounts(&self, u: &Undo) -> Vec<String> {
        let one = |a: &str| vec![a.to_string()];
        match u {
            Undo::Move { moves } => moves.iter().map(|(a, ..)| a.clone()).collect(),
            Undo::Ops { ops } | Undo::FollowUp { ops, .. } => ops.iter().map(|(a, _)| a.clone()).collect(),
            Undo::Folder { account, .. }
            | Undo::EventCalendar { account, .. }
            | Undo::ContactGroup { account, .. }
            | Undo::TaskMade { account, .. }
            | Undo::TaskWas { account, .. }
            | Undo::DraftSaved { account, .. }
            | Undo::Filed { account, .. } => one(account),
            Undo::Subject { key, .. } => one(&key.account),
            Undo::Favorite(Favorite::Folder { folder, .. }) => one(&folder.account),
            Undo::EventMove { uid, .. } => self.find_event(uid).map(|(a, _)| one(a)).unwrap_or_default(),
            Undo::Rule { was, now, .. } => was.account.iter().chain(now.as_ref().and_then(|n| n.account.as_ref())).cloned().collect(),
            Undo::Favorite(_) | Undo::Deal { .. } | Undo::IgnoredWords { .. } | Undo::Memory { .. } | Undo::AgentGrant { .. } => Vec::new(),
        }
    }

    /// A task added, deleted again: not once it's gone, or changed since it was added (`left`).
    fn task_made_back(&mut self, account: &str, uid: &str, left: &mailcraft_model::pim::Task) -> CmdResult {
        let Some(now) = self.find_task_in(Some(account), uid) else {
            return Err(CmdError::Failed("the task isn't in the tasks any more, so it can't be taken away".into()));
        };
        task_left_as_it_was(&now.task, left)?;
        self.delete_task(Some(account), uid)?;
        Ok(serde_json::json!({ "undone": "task", "uid": uid }))
    }

    /// A task changed, given back what it had (`was`), and the done copy made of a repeating one
    /// (`copy`) deleted: not once the task is gone, or changed since the change left it (`left`).
    fn task_was_back(
        &mut self,
        account: &str,
        uid: &str,
        was: mailcraft_model::pim::Task,
        left: &mailcraft_model::pim::Task,
        copy: Option<&str>,
    ) -> CmdResult {
        let Some(now) = self.find_task_in(Some(account), uid) else {
            return Err(CmdError::Failed("the task isn't in the tasks any more, so it can't be put back".into()));
        };
        task_left_as_it_was(&now.task, left)?;
        self.update_task(Some(account), uid, |t| *t = was)?;
        if let Some(copy) = copy.filter(|c| self.find_task_in(Some(account), c).is_some()) {
            self.delete_task(Some(account), copy)?;
        }
        Ok(serde_json::json!({ "undone": "task", "uid": uid }))
    }

    /// Messages moved, put back, each account's (`moves`) on its own: how many, or why none
    /// could be; and those that can't be yet, to try again.
    fn moves_back(&mut self, moves: Vec<(String, String, Vec<(String, String)>)>) -> (CmdResult, Option<Undo>) {
        let (mut n, mut again, mut failed) = (0, Vec::new(), None);
        for (account, to, back) in moves {
            match self.move_back(&account, &to, &back) {
                Ok(k) => n += k,
                Err((e, keep)) => {
                    if keep {
                        again.push((account, to, back));
                    }
                    failed.get_or_insert(e);
                }
            }
        }
        let again = (!again.is_empty()).then_some(Undo::Move { moves: again });
        let done = match failed {
            Some(e) if n == 0 => Err(e),
            _ => Ok(serde_json::json!({ "undone": "move", "count": n })),
        };
        (done, again)
    }

    /// A folder deleted into Deleted Items (now at `from`) put back where it was (`to`): not once
    /// it has gone from there, or something else has its place, or the folder it was in is gone.
    fn folder_back(&mut self, account: &str, from: &str, to: &str) -> CmdResult {
        let Some(f) = self.folder(account, from) else {
            return Err(CmdError::Failed("the folder isn't in Deleted Items any more, so it can't be put back".into()));
        };
        let d = f.delimiter.or(self.delimiter(account));
        if self.folder(account, to).is_some() {
            return Err(CmdError::Failed("another folder has its place now, so it can't be put back".into()));
        }
        if let Some((parent, _)) = d.and_then(|d| to.rsplit_once(d))
            && self.folder(account, parent).is_none()
        {
            return Err(CmdError::Failed("the folder it was in is gone, so it can't be put back".into()));
        }
        self.import_holds(account)?;
        self.apply_op(account, Op::RenameFolder { from: from.to_string(), to: to.to_string() });
        Ok(serde_json::json!({ "undone": "folder", "folder": to }))
    }

    /// The mail moved from `account`'s folders to `to` put back where each came from, found there
    /// by its Message-ID (`back`); how many. Refused, with whether to keep it to try again.
    fn move_back(&mut self, account: &str, to: &str, back: &[(String, String)]) -> Result<usize, (CmdError, bool)> {
        self.import_holds(account).map_err(|e| (e, true))?;
        self.folders_ready(&[(account.to_string(), to.to_string())]).map_err(|e| (e, true))?;
        // Where each one is now: the destination's messages with that Message-ID, by it (each
        // was looked for in the whole folder: 5,000 back from 55,000 took 0.4 s). Of two with
        // one id, each goes back once, the first listed first.
        let mut here: HashMap<String, VecDeque<MessageKey>> = HashMap::new();
        for m in &self.folder_state(account, to).messages {
            here.entry(m.message_id.clone()).or_default().push_back(m.key.clone());
        }
        let mut by_folder: std::collections::BTreeMap<String, Vec<MessageKey>> = std::collections::BTreeMap::new();
        let mut used = 0usize;
        for (id, from) in back {
            if let Some(k) = here.get_mut(id).and_then(VecDeque::pop_front) {
                used += 1;
                by_folder.entry(from.clone()).or_default().push(k);
            }
        }
        if by_folder.is_empty() {
            // Not there yet (the server is still moving them, and the folder they go to is read
            // after): try again in a moment. For a couple of minutes after the move; a server
            // account's, as a move on this computer is done at once.
            let server = self.account(account).is_some_and(|a| !a.is_local());
            if server && self.clock.now.saturating_sub(self.moved_at) < 120 {
                return Err((CmdError::Failed("still being moved; try Undo again in a moment".into()), true));
            }
            // Gone from there since (deleted for good, moved on, the folder emptied): nothing to
            // put back, and what was done before it can be undone. Kept to be tried again, it
            // stood in the way of every Undo after.
            return Err((CmdError::Failed("the mail isn't where it was moved to any more, so it can't be put back".into()), false));
        }
        let n = used;
        for (from, keys) in by_folder {
            self.apply_op(account, Op::Move { keys, to: from });
        }
        Ok(n)
    }
}

/// Whether task `now` is still as a change left it (`left`): when it was changed, and what
/// MailCraft keeps of the server's copy beside it (`source`), aside, as a sync writes them again
/// without anyone editing it. Edited since, it's the person's: refused.
fn task_left_as_it_was(now: &mailcraft_model::pim::Task, left: &mailcraft_model::pim::Task) -> Result<(), CmdError> {
    let seen = |t: &mailcraft_model::pim::Task| mailcraft_model::pim::Task { modified: 0, source: None, ..t.clone() };
    if seen(now) == seen(left) {
        return Ok(());
    }
    Err(CmdError::Failed("the task was changed since, so it's left as it is".into()))
}

#[cfg(test)]
mod tests;
