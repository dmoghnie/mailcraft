//! The session: Undo, what each change the user made remembers to put it back, and putting it
//! back.

use std::collections::VecDeque;

use super::*;

/// A change the user made that Undo can put back.
#[derive(Clone, Debug, PartialEq, Eq)]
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
}

/// A message's follow-up as MailCraft kept it, for Undo: by its follow-up id, its due and done
/// days and when it reminded.
#[derive(Clone, Debug, PartialEq, Eq)]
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

    /// Put the last change back (Undo).
    pub fn undo_last(&mut self) -> CmdResult {
        let u = self.undo.pop().ok_or_else(|| CmdError::Disabled("nothing to undo".into()))?;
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
            Undo::Move { moves } => {
                // Each account's put back; one that can't be yet is kept to be tried again.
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
                if !again.is_empty() {
                    self.undo.push(Undo::Move { moves: again });
                }
                match failed {
                    Some(e) if n == 0 => Err(e),
                    _ => Ok(serde_json::json!({ "undone": "move", "count": n })),
                }
            }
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
        }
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
