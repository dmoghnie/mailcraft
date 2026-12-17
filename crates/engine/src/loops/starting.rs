//! An open loop the agent starts from a chat (`start_loop`): always a proposal, and approving it
//! is the person's thread approval (owner decision 1). With its first message, they approve
//! that message, its recipients, and a count of follow-ups to them in its conversation for some
//! days; with none, the conversation it follows, and the same count to whom it waits on. The
//! first message is held in the Outbox as the agent's others are, and uses none of the count.

use mailcraft_model::{MessageKey, SharedSummary};

use super::commands::followed;
use super::triggers::names;
use super::{
    CreatedBy, LoopItem, LoopOutgoing, LoopStart, LoopState, PEOPLE_MOST, ThreadApproval, Trigger, Wake, WakeCause, WakeWhy, address, addresses,
    message_id,
};
use crate::{CmdError, Session};

const DAY: i64 = 86_400;

impl Session {
    /// The message key `id` names, of `account`, still here.
    fn loop_start_message(&mut self, id: &str, account: &str) -> Result<SharedSummary, CmdError> {
        let key =
            MessageKey::from_id(id).filter(|k| k.account == account).ok_or_else(|| CmdError::Params("a message of the loop's account".into()))?;
        self.shared_of(&key).ok_or_else(|| CmdError::Params("there's no such message (any more)".into()))
    }

    /// Whom `start`'s approval lets the loop write to, as its card says: everyone its first
    /// message goes to, written as it will be once approved (To and Cc given, or whom what it
    /// answers needs answering where a field isn't given); with none, whom the conversation it
    /// follows waits on. Refused past [`PEOPLE_MOST`], as the approval keeps no more.
    pub(crate) fn loop_start_recipients(&mut self, start: &LoopStart) -> Result<Vec<String>, CmdError> {
        let Some(first) = &start.first else {
            let Some(id) = start.follows.clone() else { return Ok(Vec::new()) };
            let m = self.loop_start_message(&id, &start.account)?;
            let mid = message_id(&m.message_id).unwrap_or_default();
            return Ok(followed(self, &m, &mid).1);
        };
        let from = self.account(&start.account).map(|a| a.config.email.clone()).ok_or_else(|| CmdError::Params("no such account".into()))?;
        let new = LoopItem::new(String::new(), &start.goal, &start.account, &from, CreatedBy::Chat { id: start.chat.clone() }, self.clock.now);
        let prepared = self.loop_prepare(&new, first, false)?;
        let to = prepared.outgoing.to.iter().chain(&prepared.outgoing.cc).map(String::as_str);
        let all = addresses(to, usize::MAX);
        if all.len() > PEOPLE_MOST {
            return Err(CmdError::Params(format!("at most {PEOPLE_MOST} people")));
        }
        Ok(all)
    }

    /// `start`, approved: the loop made, its first message held in the Outbox, and what the person
    /// approved it to send after kept with it. What's said to the agent.
    pub(crate) fn loop_start_approved(&mut self, start: &LoopStart) -> Result<String, CmdError> {
        self.loops_writable()?;
        let now = self.clock.now;
        let from = self.account(&start.account).map(|a| a.config.email.clone()).ok_or_else(|| CmdError::Params("no such account".into()))?;
        let by = CreatedBy::Chat { id: start.chat.clone() };
        let new = LoopItem::new(self.loop_id()?, &start.goal, &start.account, &from, by, now);
        let new = LoopItem { started_by_mail: start.started_by_mail, ..new };
        let approval = |recipients: Vec<String>, thread_ids: Vec<String>, subject_key: String| {
            ThreadApproval {
                account: start.account.clone(),
                from: address(&from).unwrap_or_default(),
                recipients: recipients.into_iter().collect(),
                thread_ids: thread_ids.into_iter().filter(|i| !i.is_empty()).collect(),
                subject_key,
                sends_left: start.follow_ups.min(super::FOLLOW_UPS_MOST),
                approved_at: now,
                expires_at: now.saturating_add(start.days.saturating_mul(DAY)),
                receipts: false,
            }
            .sound()
        };
        let Some(first) = &start.first else {
            let id = start.follows.clone().ok_or_else(|| CmdError::Params("a first message, or the conversation it follows".into()))?;
            let m = self.loop_start_message(&id, &start.account)?;
            let mid = message_id(&m.message_id).ok_or_else(|| CmdError::Failed("the message has no Message-ID to follow its replies by".into()))?;
            self.loop_start_free(&mid)?;
            let (thread, people) = followed(self, &m, &mid);
            let wake = start.reply_by.map(|at| Wake { at, why: WakeWhy::NoReplyBy, by_mail: false });
            let item = LoopItem {
                approval: Some(approval(people.clone(), thread.ids.clone(), thread.subject_key.clone())),
                threads: vec![thread],
                people,
                state: LoopState::Waiting,
                wake,
                ..new
            };
            let id = item.id.clone();
            self.loop_add(item)?;
            return Ok(format!("Open loop {id} started: it waits for a reply in that conversation."));
        };
        if let Some(answers) = &first.reply_to {
            let m = self.loop_start_message(answers, &start.account)?;
            if let Some(mid) = message_id(&m.message_id) {
                self.loop_start_free(&mid)?;
            }
        }
        let out = LoopOutgoing { loop_id: new.id.clone(), ..first.clone() };
        let prepared = self.loop_prepare(&new, &out, false)?;
        let to = prepared.outgoing.to.iter().chain(&prepared.outgoing.cc).map(String::as_str);
        let recipients = addresses(to, PEOPLE_MOST);
        let item = LoopItem {
            approval: Some(approval(recipients.clone(), prepared.answers.clone(), prepared.subject_key.clone())),
            people: recipients,
            ..new
        };
        let id = item.id.clone();
        self.loop_add(item.clone())?;
        let (sent, until) = match self.loop_go(&item, prepared, false) {
            Ok(went) => went,
            Err(e) => {
                // Its first message couldn't go: no loop is left waiting on nothing.
                if let Err(gone) = self.loop_remove(&id) {
                    log::warn!("an open loop whose first message couldn't go couldn't be let go: {gone}");
                }
                return Err(e);
            }
        };
        // Its follow-ups answer the message approved.
        self.loop_update(&id, |l| {
            if let Some(a) = l.approval.as_mut() {
                a.thread_ids.insert(sent);
                *a = std::mem::take(a).sound();
            }
        })?;
        if let Some(at) = start.reply_by {
            let wait = Trigger::Wait { wake: Some(Wake { at, why: WakeWhy::NoReplyBy, by_mail: false }), note: String::new() };
            self.loop_trigger(&id, wait, WakeCause::NoReplyBy, Vec::new())?;
        }
        let when = mailcraft_model::dates::full_time(until, &self.clock);
        Ok(format!("Open loop {id} started: its first message is held in the Outbox until {when}, then goes unless the person cancels it."))
    }

    /// Refused when an open loop follows the conversation of Message-ID `id` already.
    fn loop_start_free(&mut self, id: &str) -> Result<(), CmdError> {
        match self.loop_items().iter().find(|l| !l.state.closed() && names(l, id)) {
            Some(l) => Err(CmdError::Disabled(format!("open loop {} follows that conversation already", l.id))),
            None => Ok(()),
        }
    }
}
