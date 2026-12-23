//! What the person does with the agent's messages in a loop: approve the one it proposed, and
//! with it what more the loop may send in that conversation without asking (owner decision 1: a
//! count of follow-ups, for some days; read receipts only if they ask, decision 8); decline it;
//! or cancel one held in the Outbox before it goes. And the settings over all of them: how long
//! they're held, and the switch that has every one asked. None opens a dialog.

use std::ops::RangeInclusive;

use serde_json::{Value, json};

use super::open::brief;
use super::{
    APPROVAL_DAYS, APPROVAL_DAYS_DEFAULT, Asked, EventKind, FOLLOW_UPS_DEFAULT, FOLLOW_UPS_MOST, HOLD_MINS, LoopEvent, LoopItem, LoopState,
    PEOPLE_MOST, ThreadApproval, Trigger, Why, address, addresses,
};
use crate::{CmdError, CmdResult, Session, p};

const DAY: i64 = 86_400;

/// The proposal loop `item` waits on: its chat and call.
fn waiting(item: &LoopItem) -> Result<(String, String), CmdError> {
    match &item.state {
        LoopState::AwaitingApproval { chat, call } => Ok((chat.clone(), call.clone())),
        _ => Err(CmdError::Disabled("nothing of the loop waits for approval".into())),
    }
}

/// Param `name`, a whole number in `range`; `default` when it isn't given.
fn number(v: &Value, name: &str, default: i64, range: RangeInclusive<i64>) -> Result<i64, CmdError> {
    match v.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(n) => {
            n.as_i64().filter(|n| range.contains(n)).ok_or_else(|| CmdError::Params(format!("`{name}`: {} to {}", range.start(), range.end())))
        }
    }
}

/// Refused when the message the person read (`revision`, as the loop's card had it) isn't the
/// one that waits now: the agent proposed another since, or it was revised elsewhere. An
/// approval is for what was read, never for what took its place. None given, what waits now is
/// approved, as a command run by hand does.
fn read_as_shown(item: &LoopItem, call: &str, v: &Value) -> Result<(), CmdError> {
    let Some(read) = p::str(v, "revision") else { return Ok(()) };
    let waits = item.asked.as_ref().map(|a| a.revision(call));
    if waits.as_deref() == Some(read) {
        return Ok(());
    }
    Err(CmdError::Disabled("the message changed since you read it: read it as it is now, then approve it".into()))
}

/// The message of loop `id` (proposed as `call`), revised by the person and made ready as
/// `prepared`, checked again: what the loop shows of it is the revision as it would go, with
/// what the checks before sending find in it. A check that found nothing in the message they
/// read holds the revision back: it isn't queued, the loop goes on waiting, and approving it is
/// approving the revision (its own [`Asked::revision`]). What's answered then; none when
/// nothing new was found, and it goes.
fn rechecked(s: &mut Session, id: &str, call: &str, prepared: &super::sending::Prepared) -> Result<Option<Value>, CmdError> {
    let seen = s.loop_item(id)?.asked.map(|a| a.checks).unwrap_or_default();
    let found = prepared.checks.clone();
    let new: Vec<String> = found.iter().filter(|c| !seen.contains(c)).cloned().collect();
    let after = s.loop_update(id, |l| {
        if let Some(a) = l.asked.take() {
            let why = if new.is_empty() { a.why.clone() } else { Why::Checks(found.clone()).said() };
            let (to, cc, bcc) = (prepared.outgoing.to.clone(), prepared.outgoing.cc.clone(), prepared.outgoing.bcc.clone());
            let (subject, signature) = (prepared.compose.subject.clone(), prepared.compose.signature.clone());
            l.asked = Some(Asked { to, cc, bcc, subject, signature, checks: found.clone(), why, ..a }.sound());
        }
    })?;
    if new.is_empty() {
        return Ok(None);
    }
    let revision = after.asked.as_ref().map(|a| a.revision(call));
    Ok(Some(json!({"loop": brief(&after), "queued": false, "checks": new, "revision": revision})))
}

/// The message loop `loop` proposed, approved and sent (held in the Outbox), and what more the
/// loop may send in its conversation without asking: up to `followUps` (0 to 10, 3 unless
/// said) to its recipients, for `days` (1 to 90, 30 unless said), asking for read receipts when
/// `receipts`. Revised first where `to`, `cc`, `subject` or `body` is given (the person changed
/// it), and a revision is checked again before it goes ([`rechecked`]). Bound to the message
/// the person read where `revision` says which that was ([`read_as_shown`]). Approved again, a
/// conversation's approval takes in the new recipients.
fn approve(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "loop")?;
    let item = s.loop_item(id)?;
    let (chat, call) = waiting(&item)?;
    // Every param checked before anything changes: one refused leaves the message as it was.
    read_as_shown(&item, &call, v)?;
    let follow_ups = number(v, "followUps", FOLLOW_UPS_DEFAULT.into(), 0..=FOLLOW_UPS_MOST.into())?;
    let days = number(v, "days", APPROVAL_DAYS_DEFAULT, APPROVAL_DAYS)?;
    let receipts = p::bool(v, "receipts").unwrap_or(false);
    let revised = s.loop_proposal_revised(&chat, &call, v)?;
    if revised.any() {
        // What the window shows of it is the message as it now is, should it not go now.
        let r = revised.clone();
        s.loop_update(id, |l| {
            if let Some(a) = l.asked.take() {
                let asked = Asked {
                    to: r.to.unwrap_or(a.to),
                    cc: r.cc.unwrap_or(a.cc),
                    subject: r.subject.unwrap_or(a.subject),
                    body: r.body.unwrap_or(a.body),
                    ..a
                };
                l.asked = Some(asked.sound());
            }
        })?;
    }
    let out = s.loop_send_proposed(&chat, &call)?;
    let prepared = s.loop_prepare(&item, &out, receipts)?;
    if revised.any()
        && let Some(held_back) = rechecked(s, id, &call, &prepared)?
    {
        return Ok(held_back);
    }
    let now = s.clock.now;
    let from = address(&prepared.outgoing.from).unwrap_or_default();
    let was = item.approval.clone();
    let same = was.clone().filter(|a| a.account == item.account && a.from == from).unwrap_or_default();
    let to = prepared.outgoing.to.iter().chain(&prepared.outgoing.cc);
    let recipients = addresses(same.recipients.iter().chain(to).map(String::as_str), PEOPLE_MOST).into_iter().collect();
    let thread = item.threads.iter().flat_map(|t| std::iter::once(&t.root_id).chain(&t.ids));
    let thread_ids = same.thread_ids.iter().chain(thread).chain(&prepared.answers).filter(|i| !i.is_empty()).cloned().collect();
    let approval = ThreadApproval {
        account: item.account.clone(),
        from,
        recipients,
        thread_ids,
        subject_key: prepared.subject_key.clone(),
        sends_left: u8::try_from(follow_ups).unwrap_or(FOLLOW_UPS_DEFAULT),
        approved_at: now,
        expires_at: now.saturating_add(days.saturating_mul(DAY)),
        receipts,
    }
    .sound();
    s.loop_update(id, |l| l.approval = Some(approval))?;
    let decided = s.assistant_decide(&chat, Some(&call), true, false);
    let after = s.loop_item(id)?;
    if decided.is_ok() && matches!(after.state, LoopState::Sending { .. } | LoopState::Sent) {
        // The message approved begins (or goes on) the conversation approved: its follow-ups
        // answer it.
        let sent = after.sends.last().map(|x| x.message_id.clone()).filter(|m| !m.is_empty());
        let after = s.loop_update(id, |l| {
            if let (Some(a), Some(m)) = (l.approval.as_mut(), sent) {
                a.thread_ids.insert(m);
                *a = std::mem::take(a).sound();
            }
        })?;
        return Ok(json!({"loop": brief(&after), "queued": true}));
    }
    // It didn't go: what was approved before stands.
    s.loop_update(id, |l| l.approval = was)?;
    Err(match decided {
        Err(e) => e,
        Ok(_) => CmdError::Failed(s.assistant_call_said(&chat, &call).unwrap_or_else(|| "the message couldn't be sent".into())),
    })
}

/// The message loop `loop` proposed, declined: the loop drafts again, and the agent is told.
fn decline(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "loop")?;
    let item = s.loop_item(id)?;
    let (chat, call) = waiting(&item)?;
    // Declined on its card, the loop moves on with it; a chat gone, it moves on here.
    if let Err(e) = s.assistant_decide(&chat, Some(&call), false, false) {
        log::debug!("a loop's proposal couldn't be declined in its chat: {e}");
    }
    if waiting(&s.loop_item(id)?).is_ok_and(|w| w == (chat, call)) {
        s.loop_declined(id, false)?;
    }
    Ok(json!({"loop": brief(&s.loop_item(id)?)}))
}

/// The message loop `loop` holds in the Outbox, taken back before it goes: it never goes, and
/// what it used of the approval and the limits is given back.
fn cancel_send(s: &mut Session, v: &Value) -> CmdResult {
    let id = p::req_str(v, "loop")?;
    let item = s.loop_item(id)?;
    s.loops_writable()?;
    let held: Vec<u64> = s.store.as_ref().map(|st| st.outbox(&item.account).iter().map(|i| i.id).collect()).unwrap_or_default();
    let send = item.sends.iter().rev().find(|x| x.outbox.is_some_and(|o| held.contains(&o))).cloned();
    let send = send.ok_or_else(|| CmdError::Disabled("no message of the loop waits in the Outbox".into()))?;
    let Some(outbox) = send.outbox else { return Err(CmdError::Disabled("no message of the loop waits in the Outbox".into())) };
    s.unsend_tracked(&item.account, outbox)?;
    let forget = |l: &mut LoopItem| forget_send(l, &send);
    let now = s.clock.now;
    if matches!(item.state, LoopState::Sending { .. }) {
        s.loop_step_then(id, Trigger::SendCancelled, forget)?;
    } else {
        s.loop_update(id, |l| {
            forget(l);
            l.noted(LoopEvent { at: now, kind: EventKind::Cancelled, ..LoopEvent::default() });
        })?;
    }
    Ok(json!({"loop": brief(&s.loop_item(id)?), "cancelled": send.message_id}))
}

/// `send`, taken back before it went, forgotten by `l`: it counts against no limit, and the
/// follow-up it used of the approval is given back.
pub(super) fn forget_send(l: &mut LoopItem, send: &super::LoopSend) {
    l.sends.retain(|x| x.message_id != send.message_id);
    if let Some(a) = l.approval.as_mut().filter(|_| send.counted) {
        a.sends_left = a.sends_left.saturating_add(1).min(FOLLOW_UPS_MOST);
    }
}

impl Session {
    /// `loop.approve`.
    pub(crate) fn loop_approve(&mut self, v: &Value) -> CmdResult {
        approve(self, v)
    }

    /// `loop.decline`.
    pub(crate) fn loop_decline(&mut self, v: &Value) -> CmdResult {
        decline(self, v)
    }

    /// `loop.cancelSend`.
    pub(crate) fn loop_cancel_send(&mut self, v: &Value) -> CmdResult {
        cancel_send(self, v)
    }

    /// `options.agentSendHold`: the minutes the agent's messages wait in the Outbox (1 to 60).
    pub(crate) fn agent_send_hold_set(&mut self, v: &Value) -> CmdResult {
        if let Some(n) = v.get("minutes") {
            let range = i64::from(*HOLD_MINS.start())..=i64::from(*HOLD_MINS.end());
            let n = n.as_i64().filter(|n| range.contains(n)).and_then(|n| u32::try_from(n).ok());
            let n = n.ok_or_else(|| CmdError::Params(format!("`minutes`: {} to {}", HOLD_MINS.start(), HOLD_MINS.end())))?;
            self.prefs.ai.agent_send_hold_mins = n;
        }
        Ok(json!({"minutes": self.prefs.ai.agent_send_hold() / 60}))
    }

    /// `options.agentSendingPaused`: every message of the agent's asked (`on`), or not; none
    /// given, switched.
    pub(crate) fn agent_sending_pause(&mut self, v: &Value) -> CmdResult {
        self.prefs.ai.agent_sending_paused = p::bool(v, "on").unwrap_or(!self.prefs.ai.agent_sending_paused);
        Ok(json!({"paused": self.prefs.ai.agent_sending_paused}))
    }
}
