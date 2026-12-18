//! Follow-up flags and reminders the assistant proposes (`follow_up_messages`): messages
//! flagged for follow-up by a day, with a reminder, or marked complete, as Home › Follow Up does
//! the selection's. One Undo puts it all back ([`crate::session::Undo::FollowUp`]), so Always
//! allow may cover it.

use mailcraft_model::MessageKey;
use serde_json::Value;

use super::*;

/// The tool's name.
pub(in crate::session::ai::assistant) const FOLLOW_UP: &str = "follow_up_messages";

/// What a follow-up change does to its messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::session::ai::assistant) struct FollowUpHow {
    /// The day it's due (`Some(None)`: no day; `None`: each keeps its own).
    pub due: Option<Option<i64>>,
    /// When it reminds, Unix seconds (`Some(None)`: no reminder; `None`: each keeps its own).
    pub reminder: Option<Option<i64>>,
    /// Marked complete, its flag taken off.
    pub done: bool,
}

impl Session {
    /// `follow_up_messages`' change, checked.
    pub(super) fn follow_up_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        let keys = self.keys_of(chat, input)?;
        let done = input.get("done").and_then(Value::as_bool).unwrap_or(false);
        let due = match input.get("due").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => Some(crate::cmd::follow_up_day(self, d).map_err(|e| said(&e))?),
            None => None,
        };
        let reminder = crate::cmd::follow_up_reminder(self, input).map_err(|e| said(&e))?;
        if done && (due.is_some() || reminder.is_some()) {
            return Err("`done` marks them complete: give no `due` or `reminder` with it".into());
        }
        Ok(Change::FollowUp { keys, how: FollowUpHow { due, reminder, done } })
    }

    /// The follow-up `how` made on `keys`, those still there.
    pub(super) fn follow_up_made(&mut self, keys: &[MessageKey], how: FollowUpHow) -> Result<String, String> {
        let sel = self.shared_all(keys)?;
        if how.done {
            self.complete_messages(sel.clone()).map_err(|e| said(&e))?;
            return Ok(format!("Done: {} marked complete.", sel.len()));
        }
        self.follow_up_with(&sel, how.due, how.reminder).map_err(|e| said(&e))?;
        Ok(format!("Done: {} flagged for follow-up.", sel.len()))
    }
}

/// What it does, in a line for its card, after "Flag … for follow-up" or "Mark … complete".
pub(super) fn follow_up_line(s: &Session, which: Phrase, how: FollowUpHow) -> Phrase {
    if how.done {
        return phrase!("Mark {which} complete", which = which);
    }
    let due = match how.due {
        Some(Some(day)) => Part::Phrase(phrase!(", due {day}", day = Part::Date(mailcraft_model::dates::day_short(day, &s.clock)))),
        Some(None) => Part::Phrase(phrase!(", with no due day")),
        None => Part::Text(String::new()),
    };
    let reminder = match how.reminder {
        Some(Some(at)) => Part::Phrase(phrase!(", reminding {when}", when = Part::Date(mailcraft_model::dates::when_text(at, &s.clock)))),
        Some(None) => Part::Phrase(phrase!(", with no reminder")),
        None => Part::Text(String::new()),
    };
    phrase!("Flag {which} for follow-up{due}{reminder}", which = which, due = due, reminder = reminder)
}
