//! An open loop the agent starts from a chat (`start_loop`): always a proposal, and approving it
//! is the person's thread approval (owner decision 1). With its first message, they approve
//! that message, its recipients, and a count of follow-ups to them in its conversation for some
//! days; with none, the conversation it follows, and the same count to whom it waits on. The
//! first message is held in the Outbox as the agent's others are, and uses none of the count.
//! The person may change the count and the days before approving (`loop.approveStart`). What
//! approving would do is worked out for its card first ([`StartAudience`]): whether a message is
//! queued or the conversation only tracked, from whom, to whom, and who's new to it.

use mailcraft_model::{MessageKey, SharedSummary};
use serde_json::{Value, json};

use super::commands::followed;
use super::triggers::names;
use super::{
    CreatedBy, LoopItem, LoopOutgoing, LoopStart, LoopState, PEOPLE_MOST, ThreadApproval, Trigger, Wake, WakeCause, WakeWhy, address, addresses,
    message_id,
};
use crate::{CmdError, CmdResult, Session, p};

const DAY: i64 = 86_400;

/// What approving a proposed loop would do, for its card to say before the person approves it:
/// whether its first message is queued, and whom that message goes to as it would be written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartAudience {
    /// Its first message is held in the Outbox, then sent; else nothing is sent, and the loop
    /// only tracks the conversation it follows.
    pub sends: bool,
    /// The address it writes as.
    pub from: String,
    /// Whom the first message goes to, each field on its own, in lower case.
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    /// Those of To and Cc the conversation it answers doesn't give: people the agent added.
    /// None when it begins a conversation (everyone is new) or only tracks one.
    pub new: Vec<String>,
    /// Whom it waits on, when it only tracks: the conversation's other side. For one with a
    /// first message that answers a conversation, whom it would wait on were it tracked alone
    /// ([`StartAudience::can_track`]).
    pub waits_on: Vec<String>,
    /// The signature added under its first message as it's sent (the account's own).
    pub signature: String,
    /// Its first message answers a conversation already there, so the loop can be started
    /// without it (`loop.approveStart`'s `track`): the draft is dropped, nothing is sent, and
    /// the loop waits for a reply in that conversation.
    pub can_track: bool,
}

/// Param `name`, a whole number in `range`, if given.
fn number(v: &Value, name: &str, range: std::ops::RangeInclusive<i64>) -> Result<Option<i64>, CmdError> {
    match v.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(n) => n
            .as_i64()
            .filter(|n| range.contains(n))
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`{name}`: {} to {}", range.start(), range.end()))),
    }
}

impl Session {
    /// `loop.approveStart`: the open loop proposed as call `call` of chat `chat` approved, with up
    /// to `followUps` after its first message for `days` where the person changed them (as the
    /// agent proposed where not). With `track`, its first message is dropped: nothing is sent,
    /// and the loop waits for a reply in the conversation that message answered (only for one
    /// that answered one: a new conversation has nothing to wait in without its message). Every
    /// param checked before anything changes, and the call one proposing a loop: it approves
    /// nothing else.
    pub(crate) fn loop_approve_start(&mut self, v: &Value) -> CmdResult {
        let chat = p::req_str(v, "chat")?.to_string();
        let call = p::req_str(v, "call")?.to_string();
        let follow_ups = number(v, "followUps", 0..=super::FOLLOW_UPS_MOST.into())?;
        let days = number(v, "days", super::APPROVAL_DAYS)?;
        let track = p::bool(v, "track").unwrap_or(false);
        if track {
            let start = self.loop_start_proposed(&chat, &call)?;
            if start.first.as_ref().is_some_and(|f| f.reply_to.is_none()) {
                return Err(CmdError::Params("`track`: only a loop whose first message answers a conversation can follow it without sending".into()));
            }
        }
        self.loop_start_terms(&chat, &call, follow_ups, days, track)?;
        self.assistant_decide(&chat, Some(&call), true, false)?;
        let said = self.assistant_call_said(&chat, &call);
        let done = self.ai.assistant.chat(&chat).and_then(|c| c.run(&call)).is_some_and(|r| r.state == crate::RunState::Done);
        if !done {
            return Err(CmdError::Failed(said.unwrap_or_else(|| "the open loop couldn't be started".into())));
        }
        Ok(json!({"chat": chat, "call": call, "said": said}))
    }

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

    /// What approving the loop proposed as call `call` of chat `chat` would do ([`StartAudience`]);
    /// none once it no longer waits, or where it couldn't be made as proposed (approving it says
    /// why). Nothing changes: its message is written only to see whom it would go to.
    pub fn loop_start_audience(&mut self, chat: &str, call: &str) -> Option<StartAudience> {
        let start = self.loop_start_proposed(chat, call).ok()?;
        let from = self.account(&start.account).map(|a| a.config.email.clone())?;
        let Some(first) = &start.first else {
            let waits_on = self.loop_start_recipients(&start).ok()?;
            return Some(StartAudience { from: address(&from).unwrap_or_default(), waits_on, ..StartAudience::default() });
        };
        let new = LoopItem::new(String::new(), &start.goal, &start.account, &from, CreatedBy::Chat { id: start.chat.clone() }, self.clock.now);
        let p = self.loop_prepare(&new, first, false).ok()?;
        let lower = |list: &[String]| addresses(list.iter().map(String::as_str), PEOPLE_MOST);
        let (to, cc, bcc) = (lower(&p.outgoing.to), lower(&p.outgoing.cc), lower(&p.outgoing.bcc));
        let added = |a: &&String| p.outgoing.in_reply_to.is_some() && !p.inherited.contains(a);
        let new = to.iter().chain(&cc).filter(added).cloned().collect();
        // Tracked alone, it would follow the conversation its message answers.
        let alone = first.reply_to.clone().map(|follows| LoopStart { first: None, follows: Some(follows), ..start.clone() });
        let waits_on = alone.as_ref().and_then(|a| self.loop_start_recipients(a).ok()).unwrap_or_default();
        Some(StartAudience {
            sends: true,
            from: address(&p.outgoing.from).unwrap_or_default(),
            to,
            cc,
            bcc,
            new,
            can_track: alone.is_some() && !waits_on.is_empty(),
            waits_on,
            signature: p.compose.signature.trim().to_string(),
        })
    }

    /// When a first message approved now would leave the Outbox: after the hold AI settings
    /// give. It's never a chaser, so work hours don't move it.
    pub fn loop_start_release(&self) -> super::Release {
        self.loop_release(&LoopItem::default())
    }

    /// `start`, approved: the loop made, its first message held in the Outbox, and what the person
    /// approved it to send after kept with it. What's said to the agent.
    pub(crate) fn loop_start_approved(&mut self, start: &LoopStart) -> Result<String, CmdError> {
        self.loops_writable()?;
        let now = self.clock.now;
        let from = self.account(&start.account).map(|a| a.config.email.clone()).ok_or_else(|| CmdError::Params("no such account".into()))?;
        let by = CreatedBy::Chat { id: start.chat.clone() };
        let new = LoopItem::new(self.loop_id()?, &start.goal, &start.account, &from, by, now);
        let new = LoopItem { started_by_mail: start.started_by_mail, agent: Some(self.agent_of_chat(&start.chat)), ..new };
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
