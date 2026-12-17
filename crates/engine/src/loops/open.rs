//! What `loops.open` answers: the loops by what they wait for, and the mail the person waits on
//! without a loop.
//!
//! ```text
//! {
//!   "needsYou":     [loop],   a send to approve, or escalated: oldest change first
//!   "working":      [loop],   the agent drafts, a send is held, or a reply came
//!   "waiting":      [loop],   sent, delivered, read, or waiting for a reply or a date
//!   "waitingOn":    [{"kind": "noAnswer", "key", "subject", "to", "date"}
//!                    | {"kind": "replyWatch", "account", "messageId", "subject", "to", "since", "due"?}],
//!   "commitments":  {"mine": [commitment], "theirs": [commitment]}, open ones, due soonest first
//!   "recentlyDone": [loop],   done or failed in the last 7 days, newest first
//!   "locked":       bool      their file is sealed with a key this keychain hasn't
//! }
//! ```
//!
//! A loop is as [`brief`] says it. Mail a loop follows isn't in `waitingOn` again.

use serde_json::{Value, json};

use super::{LoopItem, LoopState};
use crate::Session;

/// How far back `recentlyDone` goes, and how many it lists at most.
const RECENT_DAYS: i64 = 7;
const RECENT_MOST: usize = 20;
/// Mail waited on listed at most, of each kind.
const WAITING_ON_MOST: usize = 100;
const DAY: i64 = 86_400;

/// A loop as lists show it.
pub(crate) fn brief(l: &LoopItem) -> Value {
    let mut v = json!({
        "id": l.id,
        "goal": l.goal,
        "state": l.state.name(),
        "account": l.account,
        "people": l.people,
        "paused": l.paused,
        "updated": l.updated,
        "createdBy": l.created_by,
    });
    match &l.state {
        LoopState::Escalated { why } | LoopState::Failed { why } => v["why"] = json!(why),
        LoopState::Done { summary } => v["summary"] = json!(summary),
        LoopState::Sending { until, .. } => v["heldUntil"] = json!(until),
        _ => {}
    }
    if let Some(w) = &l.wake {
        v["wake"] = json!(w);
    }
    if let Some(a) = &l.approval {
        v["approval"] = json!({"sendsLeft": a.sends_left, "expiresAt": a.expires_at, "recipients": a.recipients});
    }
    v
}

/// The loops listed newest change first.
fn listed<'a>(items: impl Iterator<Item = &'a LoopItem>) -> Vec<Value> {
    let mut items: Vec<&LoopItem> = items.collect();
    items.sort_by_key(|l| std::cmp::Reverse(l.updated));
    items.into_iter().map(brief).collect()
}

impl Session {
    /// What `loops.open` answers (this module's doc).
    pub(crate) fn loops_opened(&mut self) -> Value {
        let now = self.clock.now;
        let locked = self.loops_locked();
        let items = self.loop_items().to_vec();
        let is = |l: &&LoopItem, f: fn(&LoopState) -> bool| !l.state.closed() && f(&l.state);
        let mut needs: Vec<&LoopItem> = items.iter().filter(|l| is(l, LoopState::needs_person)).collect();
        needs.sort_by_key(|l| l.updated);
        let working = |s: &LoopState| matches!(s, LoopState::Drafting | LoopState::Sending { .. } | LoopState::Replied);
        let waiting = |s: &LoopState| matches!(s, LoopState::Sent | LoopState::Delivered | LoopState::Read | LoopState::Waiting);
        let since = now.saturating_sub(RECENT_DAYS.saturating_mul(DAY));
        let mut recent = listed(items.iter().filter(|l| l.state.closed() && l.updated >= since));
        recent.truncate(RECENT_MOST);
        json!({
            "needsYou": needs.into_iter().map(brief).collect::<Vec<_>>(),
            "working": listed(items.iter().filter(|l| is(l, working))),
            "waiting": listed(items.iter().filter(|l| is(l, waiting))),
            "waitingOn": self.waiting_on(&items),
            "commitments": self.commitments_opened(),
            "recentlyDone": recent,
            "locked": locked,
        })
    }

    /// Sent mail nobody answered (No answer yet), and sent mail watched for a reply (a follow-up
    /// flag), that no open loop follows.
    fn waiting_on(&mut self, items: &[LoopItem]) -> Vec<Value> {
        let followed = |id: &str| items.iter().any(|l| !l.state.closed() && l.follows(id));
        let no_answer = self.no_answer_known().into_iter().filter(|m| !followed(&m.message_id)).take(WAITING_ON_MOST).map(|m| {
            json!({
                "kind": "noAnswer",
                "key": m.key.to_id(),
                "subject": m.subject,
                "to": m.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(),
                "date": m.date,
            })
        });
        let watched = self.reply_watches.iter().filter(|w| !followed(&w.message_id)).take(WAITING_ON_MOST).map(|w| {
            let mut v = json!({
                "kind": "replyWatch",
                "account": w.account,
                "messageId": w.message_id,
                "subject": w.subject,
                "to": w.to,
                "since": w.since,
            });
            if let Some(due) = w.follow_up.due {
                v["due"] = json!(due);
            }
            v
        });
        no_answer.collect::<Vec<_>>().into_iter().chain(watched).collect()
    }
}
