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

use mailcraft_model::SharedSummary;

use super::{Commitment, LoopItem, LoopState};
use crate::Session;

/// How far back `recentlyDone` goes, and how many it lists at most.
pub(super) const RECENT_DAYS: i64 = 7;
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
    // What's known of its last message's delivery: "unknown" until a report says more.
    if !l.sends.is_empty() {
        v["delivery"] = json!(l.delivery().name());
    }
    // What an approval of the message that waits is bound to (`loop.approve`'s `revision`).
    if let (LoopState::AwaitingApproval { call, .. }, Some(a)) = (&l.state, &l.asked) {
        v["revision"] = json!(a.revision(call));
    }
    v
}

/// The loops newest change first.
fn newest_first(mut items: Vec<LoopItem>) -> Vec<LoopItem> {
    items.sort_by_key(|l| std::cmp::Reverse(l.updated));
    items
}

/// The loops by what they wait for, and the mail the person waits on without a loop: what
/// `loops.open` answers, and the window's Open loops shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopsView {
    /// A send to approve, or escalated: oldest change first.
    pub needs_you: Vec<LoopItem>,
    /// The agent drafts, a send is held, or a reply came: newest change first.
    pub working: Vec<LoopItem>,
    /// Sent, delivered, read, or waiting for a reply or a date: newest change first.
    pub waiting: Vec<LoopItem>,
    pub waiting_on: Vec<WaitingOn>,
    /// The open commitments, the person's and others': due first, the soonest first, then the
    /// newest found.
    pub commitments: Vec<Commitment>,
    /// Done or failed in the last week, newest first.
    pub recently_done: Vec<LoopItem>,
    /// Their file is sealed with a key this keychain hasn't.
    pub locked: bool,
}

/// Mail the person waits on that no open loop follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitingOn {
    /// Sent mail nobody answered (No answer yet).
    NoAnswer(SharedSummary),
    /// Sent mail watched for a reply (a follow-up flag).
    ReplyWatch {
        account: String,
        message_id: String,
        /// As replies are compared: in lower case, without its `Re:`.
        subject: String,
        to: Vec<String>,
        since: i64,
        /// The local day it's due (days since the epoch).
        due: Option<i64>,
    },
}

impl WaitingOn {
    pub(super) fn json(&self) -> Value {
        match self {
            WaitingOn::NoAnswer(m) => json!({
                "kind": "noAnswer",
                "key": m.key.to_id(),
                "subject": m.subject,
                "to": m.to.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(),
                "date": m.date,
            }),
            WaitingOn::ReplyWatch { account, message_id, subject, to, since, due } => {
                let mut v = json!({"kind": "replyWatch", "account": account, "messageId": message_id, "subject": subject, "to": to, "since": since});
                if let Some(due) = due {
                    v["due"] = json!(due);
                }
                v
            }
        }
    }
}

impl Session {
    /// What `loops.open` answers (this module's doc): No answer yet worked out to the end.
    pub(crate) fn loops_opened(&mut self) -> Value {
        let no_answer = self.no_answer_known();
        let v = self.loops_grouped(no_answer);
        let list = |l: &[LoopItem]| l.iter().map(brief).collect::<Vec<_>>();
        json!({
            "needsYou": list(&v.needs_you),
            "working": list(&v.working),
            "waiting": list(&v.waiting),
            "waitingOn": v.waiting_on.iter().map(WaitingOn::json).collect::<Vec<_>>(),
            "commitments": self.commitments_opened(),
            "recentlyDone": list(&v.recently_done),
            "locked": v.locked,
        })
    }

    /// What the window's Open loops shows: No answer yet as found so far (it's worked out a
    /// little each tick while the view is open, never all at once in a frame).
    pub fn loops_view(&mut self) -> LoopsView {
        let no_answer = self.no_answer_found();
        self.loops_grouped(no_answer)
    }

    /// The loops by what they wait for, and the mail waited on: `no_answer` and the reply
    /// watches that no open loop follows.
    pub(super) fn loops_grouped(&mut self, no_answer: Vec<SharedSummary>) -> LoopsView {
        let now = self.clock.now;
        let locked = self.loops_locked();
        let items = self.loop_items().to_vec();
        let open = |f: fn(&LoopState) -> bool| -> Vec<LoopItem> { items.iter().filter(|l| !l.state.closed() && f(&l.state)).cloned().collect() };
        let mut needs_you = open(LoopState::needs_person);
        needs_you.sort_by_key(|l| l.updated);
        let working = newest_first(open(|s| matches!(s, LoopState::Drafting | LoopState::Sending { .. } | LoopState::Replied)));
        let waiting = newest_first(open(|s| matches!(s, LoopState::Sent | LoopState::Delivered | LoopState::Read | LoopState::Waiting)));
        let since = now.saturating_sub(RECENT_DAYS.saturating_mul(DAY));
        let mut recently_done = newest_first(items.iter().filter(|l| l.state.closed() && l.updated >= since).cloned().collect());
        recently_done.truncate(RECENT_MOST);
        let waiting_on = self.waiting_on(&items, no_answer);
        let commitments = super::commitments::open_ones(self.commitment_items().iter()).into_iter().cloned().collect();
        LoopsView { needs_you, working, waiting, waiting_on, commitments, recently_done, locked }
    }

    /// `no_answer` (No answer yet), and sent mail watched for a reply (a follow-up flag), that
    /// no open loop follows.
    fn waiting_on(&self, items: &[LoopItem], no_answer: Vec<SharedSummary>) -> Vec<WaitingOn> {
        let followed = |id: &str| items.iter().any(|l| !l.state.closed() && l.follows(id));
        let no_answer = no_answer.into_iter().filter(|m| !followed(&m.message_id)).take(WAITING_ON_MOST).map(WaitingOn::NoAnswer);
        let watched = self.reply_watches.iter().filter(|w| !followed(&w.message_id)).take(WAITING_ON_MOST).map(|w| WaitingOn::ReplyWatch {
            account: w.account.clone(),
            message_id: w.message_id.clone(),
            subject: w.subject.clone(),
            to: w.to.clone(),
            since: w.since,
            due: w.follow_up.due,
        });
        no_answer.chain(watched).collect()
    }
}
