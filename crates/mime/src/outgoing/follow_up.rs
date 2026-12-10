//! A draft's follow-up, written in the draft's own copy (gap 29), as Outlook keeps the flag on
//! the draft: opened on another computer, the message is still flagged for its sender. Never in
//! what MailCraft sends: only a draft's copy carries it ([`Draft::keep_bcc`]), and a message is
//! built anew from what's written to be sent. A draft sent by another mail program that keeps
//! the fields it doesn't know (Exchange keeps a draft's `X-` fields) can take it to the
//! recipients: gap 29.
//!
//! The field is MailCraft's own: `X-MailCraft-Follow-Up: flag; due=2026-12-24;
//! reminder=1798102800`. `flag` alone is a flag with no day; the day due is a local day
//! (`YYYY-MM-DD`), the reminder a moment (Unix seconds). A field from anywhere could say
//! anything: one that doesn't read so, or names a day no follow-up has, says nothing.

use mailcraft_model::dates::{days_from_civil, month_len};
use mailcraft_model::organize::FOLLOW_UP_DAYS;

use super::*;

/// The header a draft's copy keeps its follow-up in.
pub const FOLLOW_UP_HEADER: &str = "X-MailCraft-Follow-Up";

/// The longest field read: what [`follow_up_field`] writes is far shorter.
const FIELD_MAX: usize = 200;

/// How much of a source is looked through for the field.
const HEAD_MAX: usize = 64 * 1024;

/// A follow-up as a draft's copy keeps it: the local day it's due (days since the epoch) and
/// when it reminds (Unix seconds), each if it has one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowUpField {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminder: Option<i64>,
}

/// The field's value for `f`.
pub fn follow_up_field(f: FollowUpField) -> String {
    let mut out = String::from("flag");
    if let Some(day) = f.due {
        out.push_str("; due=");
        out.push_str(&mailcraft_model::dates::day_string(day));
    }
    if let Some(at) = f.reminder {
        out.push_str(&format!("; reminder={at}"));
    }
    out
}

/// The follow-up a draft's copy `raw` keeps ([`FOLLOW_UP_HEADER`]), from its header alone.
pub fn draft_follow_up(raw: &[u8]) -> Option<FollowUpField> {
    let end = header_end(raw).map_or(raw.len(), |blank| blank.start).min(HEAD_MAX);
    let value = header_field(raw.get(..end).unwrap_or(raw), FOLLOW_UP_HEADER)?;
    read_follow_up(&value)
}

/// What a [`FOLLOW_UP_HEADER`] field's value says: `flag`, then a day due and a reminder, each
/// if it's given (others ignored). `None` for anything else, a day out of the follow-ups' days
/// or a piece given twice.
pub fn read_follow_up(value: &str) -> Option<FollowUpField> {
    if value.len() > FIELD_MAX {
        return None;
    }
    let mut pieces = value.split(';').map(str::trim);
    if !pieces.next()?.eq_ignore_ascii_case("flag") {
        return None;
    }
    let mut f = FollowUpField::default();
    for piece in pieces.filter(|p| !p.is_empty()) {
        let (name, v) = piece.split_once('=')?;
        let (name, v) = (name.trim(), v.trim());
        if name.eq_ignore_ascii_case("due") {
            (f.due.is_none()).then_some(())?;
            f.due = Some(read_day(v)?);
        } else if name.eq_ignore_ascii_case("reminder") {
            (f.reminder.is_none()).then_some(())?;
            let at: i64 = v.parse().ok()?;
            FOLLOW_UP_DAYS.contains(&at.div_euclid(86_400)).then_some(())?;
            f.reminder = Some(at);
        }
    }
    Some(f)
}

/// A `YYYY-MM-DD` day, within the follow-ups' days.
fn read_day(v: &str) -> Option<i64> {
    let mut parts = v.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if parts.next().is_some() || !digits(y, 4) || !digits(m, 2) || !digits(d, 2) {
        return None;
    }
    let (y, m, d): (i64, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    if !(1..=12).contains(&m) || d < 1 || i64::from(d) > month_len(y, m) {
        return None;
    }
    Some(days_from_civil(y, m, d)).filter(|day| FOLLOW_UP_DAYS.contains(day))
}
