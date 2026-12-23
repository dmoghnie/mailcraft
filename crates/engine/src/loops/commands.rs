//! What the open loops' commands do (their table is `cmd/tasks/loops.rs`): list loops, read one,
//! track a conversation as one, and close, reopen, pause, resume or delete one, or take back what
//! it was approved to send. None opens a dialog; none sends mail. Tracking a conversation needs
//! no AI: such a loop waits for a reply, until its deadline when it has one.

use serde_json::{Value, json};

use super::open::brief;
use super::{CreatedBy, GOAL_MOST, LoopEvent, LoopItem, PersonAct, ThreadRef, Trigger, Wake, WakeCause, WakeWhy, addresses, message_id, subject_key};
use mailcraft_model::Summary;

use crate::{CmdError, CmdResult, Session, p};

const DAY: i64 = 86_400;

/// The loop the params name (`loop`).
fn loop_param(v: &Value) -> Result<&str, CmdError> {
    p::req_str(v, "loop")
}

/// `act` done to the loop named: the loop as it is after it.
fn act(s: &mut Session, v: &Value, act: PersonAct) -> CmdResult {
    // Reopened or resumed, the agent works on it again.
    let cause = if act == PersonAct::Reopen { WakeCause::Reopened } else { WakeCause::Resumed };
    let step = s.loop_trigger(loop_param(v)?, Trigger::Person(act), cause, Vec::new())?;
    Ok(json!({"loop": brief(&step.item)}))
}

/// The loops whose state is `which`: open (the default), closed, those that need the person, or
/// all.
fn list(s: &mut Session, v: &Value) -> CmdResult {
    let which = p::str(v, "state").unwrap_or("open");
    let keep: fn(&LoopItem) -> bool = match which {
        "open" => |l| !l.state.closed(),
        "closed" => |l| l.state.closed(),
        "needsYou" => |l| !l.state.closed() && l.state.needs_person(),
        "all" => |_| true,
        _ => return Err(CmdError::Params("`state`: open, closed, needsYou or all".into())),
    };
    let locked = s.loops_locked();
    let loops: Vec<Value> = s.loop_items().iter().filter(|l| keep(l)).map(brief).collect();
    Ok(json!({"loops": loops, "locked": locked}))
}

/// When a loop tracked with deadline `text` gives up waiting: a day by its end, or a time.
fn deadline(s: &Session, text: &str) -> Result<i64, CmdError> {
    let (at, all_day) =
        crate::parse_local(text, &s.clock).ok_or_else(|| CmdError::Params("`deadline`: a date (YYYY-MM-DD) or a time (YYYY-MM-DDTHH:MM)".into()))?;
    let at = if all_day { s.clock.utc(at.saturating_add(DAY - 1)) } else { at };
    if at <= s.clock.now {
        return Err(CmdError::Params("`deadline` has passed".into()));
    }
    Ok(at)
}

/// The message `key` names tracked as a loop, by the person: one they sent waits for its
/// recipients, one they got for its sender.
fn track(s: &mut Session, v: &Value) -> CmdResult {
    let key = crate::parse_key(v).ok_or_else(|| CmdError::Params("`key` is required (account:validity:uid:folder)".into()))?;
    let m = s.summary(&key).cloned().ok_or_else(|| CmdError::Params(format!("`{}` is not in the list", key.to_id())))?;
    let id = message_id(&m.message_id).ok_or_else(|| CmdError::Failed("the message has no Message-ID to follow its replies by".into()))?;
    if let Some(l) = s.loop_items().iter().find(|l| !l.state.closed() && l.follows(&id)) {
        return Ok(json!({"loop": brief(l), "already": true}));
    }
    let wake = p::str(v, "deadline").map(|d| deadline(s, d)).transpose()?.map(|at| Wake { at, why: WakeWhy::NoReplyBy, by_mail: false });
    let given = p::str(v, "goal").map(str::trim).filter(|g| !g.is_empty());
    if given.is_some_and(|g| g.chars().count() > GOAL_MOST) {
        return Err(CmdError::Params(format!("`goal`: at most {GOAL_MOST} characters")));
    }
    // A subject longer than a goal may be (it's the sender's) is cut to one.
    let goal = given.unwrap_or(&m.subject);
    let account = key.account.clone();
    let (thread, people) = followed(s, &m, &id);
    let from = s.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
    let now = s.clock.now;
    let new = LoopItem::new(s.loop_id()?, goal, &account, &from, CreatedBy::Person, now);
    let created = LoopEvent { message: Some(id), ..new.timeline.first().cloned().unwrap_or_default() };
    let item = LoopItem { threads: vec![thread], people, wake, timeline: vec![created], ..new };
    let shown = brief(&item);
    s.loop_add(item)?;
    Ok(json!({"loop": shown}))
}

/// The conversation message `m` (Message-ID `id`) is in, followed, and whom it waits on: one
/// of the person's own waits on its recipients, one they got on its sender.
pub(super) fn followed(s: &Session, m: &Summary, id: &str) -> (ThreadRef, Vec<String>) {
    let own = |a: &str| s.is_own_address(&m.key.account, a);
    let people = if own(&m.from.email) {
        addresses(m.to.iter().chain(&m.cc).map(|a| a.email.as_str()).filter(|a| !own(a)), super::PEOPLE_MOST)
    } else {
        addresses([m.from.email.as_str()].into_iter(), super::PEOPLE_MOST)
    };
    let root = m.references.first().filter(|r| !r.trim().is_empty()).or(Some(&m.in_reply_to).filter(|r| !r.trim().is_empty()));
    let ids = m.references.iter().chain([&m.in_reply_to]).cloned().chain([id.to_string()]).collect();
    let thread = ThreadRef { root_id: root.cloned().unwrap_or_else(|| id.to_string()), subject_key: subject_key(&m.subject), ids }.sound();
    (thread, people)
}

/// Loop `loop` deleted: only one done or failed.
fn delete(s: &mut Session, v: &Value) -> CmdResult {
    let id = loop_param(v)?;
    if !s.loop_item(id)?.state.closed() {
        return Err(CmdError::Disabled("only a done or failed loop is deleted: mark it done first".into()));
    }
    s.loop_remove(id)?;
    Ok(json!({"deleted": id}))
}

impl Session {
    /// `loop.list`.
    pub(crate) fn loops_listed(&mut self, v: &Value) -> CmdResult {
        list(self, v)
    }

    /// `loop.get`: the loop named, whole.
    pub(crate) fn loop_shown(&mut self, v: &Value) -> CmdResult {
        let item = self.loop_item(loop_param(v)?)?;
        Ok(json!({"loop": item}))
    }

    /// `loop.track`.
    pub(crate) fn loop_track(&mut self, v: &Value) -> CmdResult {
        track(self, v)
    }

    /// `loop.done`, with what it came to (`summary`).
    pub(crate) fn loop_done(&mut self, v: &Value) -> CmdResult {
        let summary = super::cut(p::str(v, "summary").unwrap_or_default().trim(), super::EVENT_TEXT_MOST);
        act(self, v, PersonAct::Done { summary })
    }

    /// `loop.reopen`. Not while it isn't known whether its message went: back at work it could
    /// send that message a second time, so its sending status is checked first
    /// (`loop.checkSend`, `unsettled.rs`).
    pub(crate) fn loop_reopen(&mut self, v: &Value) -> CmdResult {
        if self.loop_item(loop_param(v)?).is_ok_and(|l| super::unsettled::send_unsettled(&l)) {
            return Err(CmdError::Disabled(super::unsettled::CHECK_FIRST.into()));
        }
        act(self, v, PersonAct::Reopen)
    }

    /// `loop.pause`, or `loop.resume` when `on` is false.
    pub(crate) fn loop_pause(&mut self, v: &Value, on: bool) -> CmdResult {
        act(self, v, if on { PersonAct::Pause } else { PersonAct::Resume })
    }

    /// `loop.revokeApproval`.
    pub(crate) fn loop_revoke(&mut self, v: &Value) -> CmdResult {
        act(self, v, PersonAct::RevokeApproval)
    }

    /// `loop.delete`.
    pub(crate) fn loop_delete(&mut self, v: &Value) -> CmdResult {
        delete(self, v)
    }
}
