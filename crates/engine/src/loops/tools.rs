//! What the agent's loop tools that act at once do to a loop (`wait_in_loop`, `finish_loop`,
//! `escalate_loop`, `loop_note`), and what `loop_status` reads. How they're said to the model is
//! the model's (`mailcraft_model::loops::tools`); which chat may act on which loop, `send_in_loop`
//! and `start_loop`'s proposal are the assistant's (`session/ai/assistant/tools/loops.rs`).

use serde_json::{Value, json};

use super::open::brief;
use super::{
    ESCALATE_LOOP, EVENT_TEXT_MOST, FINISH_LOOP, LOOP_NOTE, LOOP_STATUS, LoopItem, NOTES_MOST, Trigger, WAIT_IN_LOOP, Wake, WakeCause, WakeWhy, cut,
};
use crate::{CmdError, Session};

/// A summary or a why the agent gives, at most, in characters (as a loop keeps them).
const REASON_MOST: usize = 1_000;
/// How far ahead the agent may set a loop's wake.
const WAKE_AHEAD_MOST: i64 = 365 * DAY;
/// The timeline's latest entries `loop_status` gives.
const STATUS_TIMELINE: usize = 20;
/// The loops `loop_status` lists at most, with none named.
const STATUS_LIST_MOST: usize = 50;
const DAY: i64 = 86_400;

/// A time a tool gave (`name`), as Unix seconds: a day alone is its end for a deadline
/// (`end_of_day`), else its start; it must be to come, within a year.
fn time_param(s: &Session, input: &Value, name: &str, end_of_day: bool) -> Result<Option<i64>, CmdError> {
    let Some(text) = input.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else { return Ok(None) };
    let (at, all_day) = crate::parse_local(text, &s.clock)
        .ok_or_else(|| CmdError::Params(format!("`{name}`: a day (YYYY-MM-DD) or a day and a time (YYYY-MM-DDTHH:MM)")))?;
    let at = match (all_day, end_of_day) {
        (true, true) => s.clock.utc(at.saturating_add(DAY - 1)),
        (true, false) => s.clock.utc(at),
        (false, _) => at,
    };
    if at <= s.clock.now {
        return Err(CmdError::Params(format!("`{name}` has passed")));
    }
    if at > s.clock.now.saturating_add(WAKE_AHEAD_MOST) {
        return Err(CmdError::Params(format!("`{name}`: within a year")));
    }
    Ok(Some(at))
}

/// Param `name`, text that's needed, at most `most` characters.
fn text_param<'a>(input: &'a Value, name: &str, most: usize) -> Result<&'a str, CmdError> {
    let text = input.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
    let text = text.ok_or_else(|| CmdError::Params(format!("`{name}` is required")))?;
    if text.chars().count() > most {
        return Err(CmdError::Params(format!("`{name}`: at most {most} characters")));
    }
    Ok(text)
}

/// Loop `item` as `loop_status` gives it.
fn status(item: &LoopItem) -> Value {
    let mut v = brief(item);
    let start = item.timeline.len().saturating_sub(STATUS_TIMELINE);
    v["timeline"] = json!(item.timeline.get(start..).unwrap_or_default());
    v["notes"] = json!(item.notes);
    if let Some(a) = &item.approval {
        v["approval"]["threadIds"] = json!(a.thread_ids.len());
    }
    v
}

impl Session {
    /// Tool `name` (one that acts at once, or `loop_status`) on loop `id`, as the agent gave
    /// `input` in a run arriving mail began or not (`by_mail`): what it's told it came to. What
    /// such a run writes into the loop (its notes, what it waits for, why it hands the loop on or
    /// closes it) has the loop's later wakes taken as mail's ([`LoopItem::started_by_mail`]):
    /// they're told it, and mail could have written it.
    pub(crate) fn loop_tool_on(&mut self, id: &str, name: &str, input: &Value, by_mail: bool) -> Result<String, CmdError> {
        let mailed = |l: &mut LoopItem| l.started_by_mail |= by_mail;
        match name {
            WAIT_IN_LOOP => {
                let reply_by = time_param(self, input, "reply_by", true)?;
                let until = time_param(self, input, "until", false)?;
                let wake = match (reply_by, until) {
                    (Some(_), Some(_)) => return Err(CmdError::Params("`reply_by` or `until`, not both".into())),
                    (Some(at), None) => Some(Wake { at, why: WakeWhy::NoReplyBy, by_mail: false }),
                    (None, Some(at)) => Some(Wake { at, why: WakeWhy::Date, by_mail: false }),
                    (None, None) => None,
                };
                let note = cut(input.get("note").and_then(Value::as_str).unwrap_or_default().trim(), EVENT_TEXT_MOST);
                let wrote = !note.is_empty();
                self.loop_trigger_then(id, Trigger::Wait { wake, note }, WakeCause::Date, Vec::new(), |l| {
                    if wrote {
                        mailed(l);
                    }
                })?;
                Ok(match wake {
                    Some(w) => format!("Waiting: woken {} unless a reply comes first.", mailcraft_model::dates::full_time(w.at, &self.clock)),
                    None => "Waiting for a reply: woken when one comes.".into(),
                })
            }
            FINISH_LOOP => {
                let done = match input.get("outcome").and_then(Value::as_str) {
                    Some("done") => true,
                    Some("failed") => false,
                    _ => return Err(CmdError::Params("`outcome`: done or failed".into())),
                };
                let summary = text_param(input, "summary", REASON_MOST)?.to_string();
                self.loop_trigger_then(id, Trigger::Finish { done, summary }, WakeCause::Date, Vec::new(), mailed)?;
                Ok(if done { "Closed: done." } else { "Closed: failed." }.into())
            }
            ESCALATE_LOOP => {
                let why = text_param(input, "why", REASON_MOST)?.to_string();
                self.loop_trigger_then(id, Trigger::Escalate { why }, WakeCause::Date, Vec::new(), mailed)?;
                Ok("Handed to the person: the loop waits for them.".into())
            }
            LOOP_NOTE => {
                let text = input.get("text").and_then(Value::as_str).unwrap_or_default().trim().to_string();
                if text.chars().count() > NOTES_MOST {
                    return Err(CmdError::Params(format!("`text`: at most {NOTES_MOST} characters")));
                }
                if self.loop_item(id)?.state.closed() {
                    return Err(CmdError::Disabled("the loop is closed".into()));
                }
                self.loop_update(id, |l| {
                    l.notes = text;
                    mailed(l);
                })?;
                Ok("Notes kept.".into())
            }
            LOOP_STATUS => Ok(status(&self.loop_item(id)?).to_string()),
            other => Err(CmdError::Params(format!("`{}` isn't a loop's tool", cut(other, 64)))),
        }
    }

    /// The open loops of `accounts` (those a chat's model may read), as `loop_status` lists them.
    pub(crate) fn loops_status_list(&mut self, readable: impl Fn(&str) -> bool) -> String {
        let open: Vec<Value> =
            self.loop_items().iter().filter(|l| !l.state.closed() && readable(&l.account)).take(STATUS_LIST_MOST).map(brief).collect();
        json!({"loops": open}).to_string()
    }
}
