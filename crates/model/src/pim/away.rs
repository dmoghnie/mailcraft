//! Away while automatic replies are on (gap 30): what Outlook on the web offers beside them,
//! "Block my calendar for this period" and "Decline new invitations for events that occur during
//! this period". Neither Exchange Web Services' `UserOofSettings` nor Microsoft Graph's
//! `automaticRepliesSetting` keeps them (Outlook on the web makes the event and sends the
//! declines itself), and a JMAP or Sieve server has nothing like them: MailCraft does it, for
//! the account's calendar, each only when the person chooses it.

use serde::{Deserialize, Serialize};

/// Most meetings remembered as waiting, or as declined, for one period.
pub const AWAY_UIDS_MAX: usize = 1000;

/// The person's choices for the period the automatic replies are sent in, and what MailCraft did
/// for them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwayPlan {
    /// The period: its first moment and the moment after its last (Unix seconds).
    pub starts: i64,
    pub ends: i64,
    /// Block the calendar: an event shown as away over the period.
    #[serde(default)]
    pub block: bool,
    /// That event, by its uid, once made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// Decline new invitations to meetings in the period as they arrive.
    #[serde(default)]
    pub decline: bool,
    /// Meetings already waiting for an answer when that was chosen: not new, so left to the
    /// person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
    /// The meetings declined for it, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declined: Vec<String>,
    /// When declining was chosen (Unix seconds), while the account's calendar on its server
    /// hasn't been read since: what it has then was waiting before, not new, though this
    /// computer didn't have it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settling: Option<i64>,
}

impl AwayPlan {
    /// Whether `[start, end)` falls in the period, any of it.
    pub fn overlaps(&self, start: i64, end: i64) -> bool {
        start < self.ends && end.max(start.saturating_add(1)) > self.starts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlaps() {
        let p = AwayPlan { starts: 100, ends: 200, ..Default::default() };
        for (s, e, want) in [(50, 100, false), (50, 101, true), (150, 160, true), (199, 300, true), (200, 300, false), (150, 150, true)] {
            assert_eq!(p.overlaps(s, e), want, "{s}..{e}");
        }
    }
}
