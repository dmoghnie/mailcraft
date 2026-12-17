//! What the commitments' commands do (their table is `cmd/tasks/commitments.rs`): list them,
//! confirm one, mark it done or open again (undoing the model's marking it done too), dismiss
//! it, chase what someone else owes with an open loop, and turn reading an account's mail for
//! them on or off. None opens a dialog; none sends mail.

use serde_json::{Value, json};

use super::super::{CommitmentState, CreatedBy, LoopEvent, LoopItem, Owes, ThreadRef, Wake, WakeWhy, subject_key};
use super::shown;
use crate::{CmdError, CmdResult, Session, p};

const DAY: i64 = 86_400;

/// The commitment the params name (`commitment`).
fn commitment_param(v: &Value) -> Result<&str, CmdError> {
    p::req_str(v, "commitment")
}

/// The commitments in state `state` (open, the default; done, dismissed or all), owed by `who`
/// (me or them; none: both) in `account` (none: every one), newest found first.
fn list(s: &mut Session, v: &Value) -> CmdResult {
    let state = p::str(v, "state").unwrap_or("open");
    if !matches!(state, "open" | "done" | "dismissed" | "all") {
        return Err(CmdError::Params("`state`: open, done, dismissed or all".into()));
    }
    let who = match p::str(v, "who") {
        None => None,
        Some("me") => Some(Owes::Me),
        Some("them") => Some(Owes::Them),
        Some(_) => return Err(CmdError::Params("`who`: me or them".into())),
    };
    let account = p::str(v, "account");
    let locked = s.commitments_locked();
    let listed: Vec<Value> = s
        .commitment_items()
        .iter()
        .rev()
        .filter(|c| state == "all" || c.state.name() == state)
        .filter(|c| who.is_none_or(|w| c.who == w))
        .filter(|c| account.is_none_or(|a| c.account == a))
        .map(shown)
        .collect();
    Ok(json!({"commitments": listed, "locked": locked}))
}

/// The commitment named, changed by `change`: as it is after it.
fn changed(s: &mut Session, v: &Value, change: impl FnOnce(&mut crate::loops::Commitment)) -> CmdResult {
    let c = s.commitment_update(commitment_param(v)?, change)?;
    Ok(json!({"commitment": shown(&c)}))
}

/// An open loop that waits for what the commitment named is owed, by the person: its message's
/// sender (or recipients) to answer, until its due day ends. One already following its message
/// is linked instead.
fn chase(s: &mut Session, v: &Value) -> CmdResult {
    let c = s.commitment(commitment_param(v)?)?;
    if c.who == Owes::Me {
        return Err(CmdError::Disabled("it's yours to do: mark it done once it is".into()));
    }
    if c.state.closed() {
        return Err(CmdError::Disabled("it's done or dismissed: open it again first".into()));
    }
    if let Some(l) = s.loop_items().iter().find(|l| !l.state.closed() && (Some(&l.id) == c.loop_id.as_ref() || l.follows(&c.message_id))) {
        let (id, shown_loop) = (l.id.clone(), crate::loops::open::brief(l));
        s.commitment_update(&c.id, |k| k.loop_id = Some(id))?;
        return Ok(json!({"loop": shown_loop, "already": true}));
    }
    let now = s.clock.now;
    let wake = c
        .due
        .as_deref()
        .and_then(super::super::due_days)
        .map(|day| s.clock.utc(day.saturating_mul(DAY).saturating_add(DAY - 1)))
        .filter(|at| *at > now)
        .map(|at| Wake { at, why: WakeWhy::NoReplyBy, by_mail: false });
    let from = s.account(&c.account).map(|a| a.config.email.clone()).unwrap_or_default();
    let ids = vec![c.root_id.clone(), c.message_id.clone()];
    let thread = ThreadRef { root_id: c.root_id.clone(), subject_key: subject_key(&c.subject), ids }.sound();
    let new = LoopItem::new(s.loop_id()?, &c.what, &c.account, &from, CreatedBy::Person, now);
    let created = LoopEvent { message: Some(c.message_id.clone()), ..new.timeline.first().cloned().unwrap_or_default() };
    let item = LoopItem { threads: vec![thread], people: c.people.clone(), wake, timeline: vec![created], ..new };
    let shown_loop = crate::loops::open::brief(&item);
    let id = item.id.clone();
    s.loop_add(item)?;
    s.commitment_update(&c.id, |k| k.loop_id = Some(id))?;
    Ok(json!({"loop": shown_loop}))
}

/// Reading `account`'s mail for commitments turned on or off (`on`; none: switched).
fn option(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?;
    if s.account(account).is_none() {
        return Err(CmdError::Params(format!("no account `{}`", super::super::cut(account, 40))));
    }
    let on = p::bool(v, "on").unwrap_or(!s.prefs.ai.commitments.contains(account));
    if on {
        s.prefs.ai.commitments.insert(account.to_string());
    } else {
        s.prefs.ai.commitments.remove(account);
        s.loops.commitments.let_go(account);
    }
    // Turned on, it reads only where the account's mail may go to the model for quick decisions.
    let reads = s.commitments_read_in(account);
    Ok(json!({"account": account, "on": on, "reads": reads}))
}

impl Session {
    /// `commitment.list`.
    pub(crate) fn commitments_listed(&mut self, v: &Value) -> CmdResult {
        list(self, v)
    }

    /// `commitment.confirm`: the person says it's right.
    pub(crate) fn commitment_confirm(&mut self, v: &Value) -> CmdResult {
        changed(self, v, |c| c.confirmed = true)
    }

    /// `commitment.done`: done, by the person.
    pub(crate) fn commitment_done(&mut self, v: &Value) -> CmdResult {
        let at = self.clock.now;
        changed(self, v, |c| {
            c.state = CommitmentState::Done { at, by_mail: None };
            c.confirmed = true;
        })
    }

    /// `commitment.reopen`: open again, whoever closed it (the model's marking it done undone).
    pub(crate) fn commitment_reopen(&mut self, v: &Value) -> CmdResult {
        changed(self, v, |c| c.state = CommitmentState::Open)
    }

    /// `commitment.dismiss`: the person says it isn't one, or isn't theirs to keep.
    pub(crate) fn commitment_dismiss(&mut self, v: &Value) -> CmdResult {
        let at = self.clock.now;
        changed(self, v, |c| c.state = CommitmentState::Dismissed { at })
    }

    /// `commitment.chase`.
    pub(crate) fn commitment_chase(&mut self, v: &Value) -> CmdResult {
        chase(self, v)
    }

    /// `options.commitments`.
    pub(crate) fn commitments_option(&mut self, v: &Value) -> CmdResult {
        option(self, v)
    }
}
