//! What outside AI agents read of the open loops (`open_loops`, a tool of MailCraft's MCP
//! server, owner decision 12): the loops, the mail waited on and the commitments, as far as
//! their accounts are ones agents read. Those of an account kept from agents are left out, as if
//! they weren't there, and a command naming one of its loops or commitments finds none
//! ([`Session::agent_names_hidden`]). Nothing here changes anything: approving what the AI
//! sends stays the person's (`agents::PERSON_ONLY`), and the rest goes through the commands,
//! which the window asks the person about.

use serde_json::{Value, json};

use super::open::{WaitingOn, brief};
use super::{LoopItem, LoopState};
use crate::Session;

/// What happened to a loop, at most, newest last: in each loop listed, and in one asked for.
const EVENTS_LISTED: usize = 5;
const EVENTS_ONE: usize = 50;

/// The loops of a `state` (open, needsYou, closed or all), as `loop.list` takes it.
fn keep(state: &str) -> Result<fn(&LoopItem) -> bool, String> {
    Ok(match state {
        "open" => |l| !l.state.closed(),
        "needsYou" => |l| !l.state.closed() && l.state.needs_person(),
        "closed" => |l| l.state.closed(),
        "all" => |_| true,
        _ => return Err("`state`: open, needsYou, closed or all".into()),
    })
}

/// A loop as agents read it: as lists show it, what happened to it last (`events` at most), and
/// the message it waits to have approved (whom to, its subject; not its text).
fn read(l: &LoopItem, events: usize, clock: &mailcraft_model::dates::Clock) -> Value {
    let mut v = brief(l);
    let skip = l.timeline.len().saturating_sub(events);
    v["events"] = json!(
        l.timeline
            .iter()
            .skip(skip)
            .map(|e| json!({"at": e.at, "when": mailcraft_model::dates::full_time(e.at, clock), "kind": e.kind, "text": e.text}))
            .collect::<Vec<_>>()
    );
    if let (LoopState::AwaitingApproval { .. }, Some(a)) = (&l.state, &l.asked) {
        v["asked"] = json!({"to": a.to, "cc": a.cc, "subject": a.subject});
    }
    v
}

impl WaitingOn {
    /// The account whose mail it is.
    fn account(&self) -> &str {
        match self {
            WaitingOn::NoAnswer(m) => &m.key.account,
            WaitingOn::ReplyWatch { account, .. } => account,
        }
    }
}

impl Session {
    /// `open_loops`: one loop (`loop`), or those of `state` (open unless said) of `account` or
    /// of every account agents read; with them the mail waited on and the open commitments.
    pub(crate) fn agent_loops(&mut self, args: &Value) -> Result<Value, String> {
        let text = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let locked = self.loops_locked();
        if let Some(id) = text("loop") {
            let item = self.loop_item(id).ok().filter(|l| self.agent_sees(&l.account)).ok_or_else(|| format!("no loop `{}`", super::cut(id, 40)))?;
            return Ok(json!({"loop": read(&item, EVENTS_ONE, &self.clock), "locked": locked}));
        }
        let keep = keep(text("state").unwrap_or("open"))?;
        let account = match text("account") {
            Some(a) if self.account(a).is_some() && self.agent_sees(a) => Some(a.to_string()),
            Some(a) => return Err(format!("no account `{}`", super::cut(a, 64))),
            None => None,
        };
        let all = self.loop_items().to_vec();
        let no_answer = self.no_answer_known();
        let view = self.loops_grouped(no_answer);
        let commitments = self.commitment_items().to_vec();
        let shown = |a: &str| self.agent_sees(a) && account.as_deref().is_none_or(|x| x == a);
        let mut loops: Vec<&LoopItem> = all.iter().filter(|l| keep(l) && shown(&l.account)).collect();
        loops.sort_by_key(|l| std::cmp::Reverse(l.updated));
        let waiting_on: Vec<Value> = view.waiting_on.iter().filter(|w| shown(w.account())).map(WaitingOn::json).collect();
        let opened = |mine: bool| super::commitments::opened(commitments.iter().filter(|c| shown(&c.account) && (c.who == super::Owes::Me) == mine));
        Ok(json!({
            "loops": loops.iter().map(|l| read(l, EVENTS_LISTED, &self.clock)).collect::<Vec<_>>(),
            "waitingOn": waiting_on,
            "commitments": {"mine": opened(true), "theirs": opened(false)},
            "locked": locked,
        }))
    }

    /// Why an outside agent can't have `assistant.decide` approve with `params`: the call it
    /// names sends a loop's message or starts a proposed loop ([`super::APPROVED_ALONE`]), which
    /// only the person approves, on its card; or the chat isn't read yet to tell. None when it
    /// declines, approves all (the loops' are left out of that), or names another proposal.
    pub(crate) fn agent_decides_loop_send(&self, params: &Value) -> Option<String> {
        let named = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim);
        if params.get("approve").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let (Some(chat), Some(call)) = (named("chat"), named("call")) else { return None };
        let Some(c) = self.ai.assistant.chat(chat) else {
            return Some("that chat isn't read yet: assistant.chat reads it, then ask again".into());
        };
        let alone = |tool: &str| super::APPROVED_ALONE.contains(&tool);
        c.runs.iter().any(|r| r.call == call && alone(&r.tool)).then(|| crate::agents::LOOPS_PERSON_ONLY_SAID.to_string())
    }

    /// Why an outside agent can't run command `id` with `params` now, as far as the loops go:
    /// it names a loop or a commitment of an account kept from agents (found as there being
    /// none, as the reading tools leave that account out), or, with an account kept, the loops
    /// or the commitments aren't read yet to tell. None when it names neither.
    pub(crate) fn agent_names_hidden(&self, id: &str, params: &Value) -> Option<String> {
        let named = |k: &str| params.get(k).and_then(Value::as_str).map(str::trim);
        let kept = !self.agents_kept().is_empty();
        if id.starts_with("loop.")
            && let Some(l) = named("loop")
        {
            if kept && !self.loops.read {
                return Some("the open loops aren't read yet: ask again in a moment".into());
            }
            let hidden = self.loops.items.iter().any(|x| x.id == l && !self.agent_sees(&x.account));
            return hidden.then(|| format!("no loop `{}`", super::cut(l, 40)));
        }
        if id.starts_with("commitment.")
            && let Some(c) = named("commitment")
        {
            if kept && !self.loops.commitments.read {
                return Some("the commitments aren't read yet: ask again in a moment".into());
            }
            let hidden = self.loops.commitments.items.iter().any(|x| x.id == c && !self.agent_sees(&x.account));
            return hidden.then(|| format!("no commitment `{}`", super::cut(c, 40)));
        }
        None
    }
}
