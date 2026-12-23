//! Open loops: durable pieces of work, each of which owns an email conversation until its goal
//! is met ("get Dana's signed contract back by Friday"). A loop names its goal, the account and
//! address it writes from, the conversation it follows, who's on the other side, where it
//! stands ([`LoopState`]), when it wakes next, and what the person approved it to send
//! ([`ThreadApproval`], owner decision 1: the first message and its recipients, then a count of
//! follow-ups in that conversation).
//!
//! This is the pure part, for the engine (`mailcraft_engine::loops`, which keeps them and runs
//! their commands) and anything that shows them. How a loop moves from state to state is one
//! function ([`next`], `state.rs`); whether the agent may send without asking is another
//! ([`gate()`], `gate.rs`). A loop read back from its file is hostile: every field is cut to its
//! cap ([`LoopItem::sound`]), and one that can't be a loop is none. The commitments the model
//! finds in mail, and how its answer is read, are `commitments.rs`'s; which question about them
//! goes next is `ledger.rs`'s. What a loop says in MailCraft's own words, for the window to
//! translate, is `reasons.rs`'s.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

mod commitments;
mod gate;
mod ledger;
pub mod reasons;
mod standing;
mod state;
mod tools;
mod wake;

pub use commitments::{
    ANSWER_BYTES_MOST, COMMITMENT_CLOSED_DAYS, COMMITMENTS_DOC, COMMITMENTS_KEPT, Commitment, CommitmentKind, CommitmentState, FOUND_A_MESSAGE,
    Found, Owes, WHAT_MOST, among, commitment_id_from, commitment_id_ok, commitment_people, due_days, found_from, found_schema, fulfilled_from,
    fulfilled_schema,
};
pub use gate::{Context, Limits, Outgoing, Run, Used, Verdict, Why, gate, inside_approval, read_outside, used};
pub use ledger::{LEDGER_A_DAY, LEDGER_AT_ONCE, LEDGER_LOOKED_MOST, LEDGER_WAITING_MOST, Ledger, LedgerAsk};
pub use standing::{DeliveryKnown, NextActor};
pub use state::{PersonAct, Refused, Step, Trigger, WITHDRAWN, next};
pub use tools::{
    APPROVED_ALONE, ESCALATE_LOOP, FINISH_LOOP, LOOP_NOTE, LOOP_STATUS, START_LOOP, WAIT_IN_LOOP, acts_at_once, chat_tools, is_loop_tool, wake_tools,
};
pub use wake::{
    Over, TOOLS_TOLD, WAKE_MESSAGES_MOST, WAKES_A_DAY, WAKES_A_DAY_PER_LOOP, WAKES_AT_ONCE, WAKES_WAITING_MOST, WORK_LOOKED_AHEAD, WakeAsk,
    WakeCause, Wakes, chaser_at, wake_text,
};

/// What's said of a write to an open loop, or of its chat's reply asked again, while it isn't
/// known whether the loop's message went.
pub const CHECK_SEND_FIRST: &str = "it isn't known whether its message went: check its sending status first";

/// The document open loops are kept in.
pub const LOOPS_DOC: &str = "loops.json";
/// The longest goal, in characters.
pub const GOAL_MOST: usize = 2_000;
/// The agent's working notes on a loop, at most, in characters.
pub const NOTES_MOST: usize = 4_000;
/// The conversations a loop follows, at most.
pub const THREADS_MOST: usize = 10;
/// The Message-IDs kept of one conversation (and approved in one), at most.
pub const THREAD_IDS_MOST: usize = 200;
/// The people on the other side of a loop (and recipients approved), at most.
pub const PEOPLE_MOST: usize = 50;
/// The sends a loop records, at most: the newest are kept.
pub const SENDS_MOST: usize = 50;
/// The timeline's entries, at most: the oldest go first.
pub const TIMELINE_MOST: usize = 200;
/// A timeline entry's text, at most, in characters.
pub const EVENT_TEXT_MOST: usize = 300;
/// The wake chats a loop keeps, at most: the newest are kept.
pub const CHATS_MOST: usize = 50;
/// Follow-ups a thread approval may allow, at most, and allows unless told otherwise.
pub const FOLLOW_UPS_MOST: u8 = 10;
pub const FOLLOW_UPS_DEFAULT: u8 = 3;
/// How long a thread approval may last, in days, and lasts unless told otherwise.
pub const APPROVAL_DAYS: std::ops::RangeInclusive<i64> = 1..=90;
pub const APPROVAL_DAYS_DEFAULT: i64 = 30;
/// Wakes that fail in a row before a loop waits for the person whatever comes.
pub const FAILED_WAKES_MOST: u8 = 3;
/// The tool the agent sends a loop's message with: its proposal's name when the person is asked.
pub const SEND_IN_LOOP: &str = "send_in_loop";
/// Minutes the agent's messages wait in the Outbox, to be cancelled, before they go: 1 to 60,
/// and 5 unless the person chose.
pub const HOLD_MINS: std::ops::RangeInclusive<u32> = 1..=60;
pub const HOLD_MINS_DEFAULT: u32 = 5;
/// The longest message the agent writes in a loop, in bytes.
pub const LOOP_BODY_MOST: usize = 64 << 10;
/// The longest subject it gives one, in characters.
pub const LOOP_SUBJECT_MOST: usize = 500;
/// The most of a message waiting for approval a loop keeps to show, in characters: all a
/// message may hold, since the person approves what they've read, all of it.
pub const ASKED_BODY_MOST: usize = LOOP_BODY_MOST;

/// An address as long as one may be (RFC 5321's path).
const ADDRESS_MOST: usize = 256;
/// A Message-ID, an account's id, a chat's or a tool call's, at most, in bytes.
const ID_MOST: usize = 300;
/// A why, a summary, a delivery status, at most, in characters.
const REASON_MOST: usize = 1_000;
/// A subject as compared, at most, in bytes.
const SUBJECT_KEY_MOST: usize = 200;
/// The digits after the `l` of a loop's id.
const ID_DIGITS: usize = 10;
const DAY: i64 = 86_400;

/// One piece of work that owns an email conversation until its goal is met.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoopItem {
    /// `l` and ten hex digits.
    pub id: String,
    /// What it's for, as the person or the agent said it.
    pub goal: String,
    /// The account it writes from.
    pub account: String,
    /// The address it writes as, in lower case.
    pub from: String,
    /// The conversations it follows (the first is its own).
    pub threads: Vec<ThreadRef>,
    /// Who's on the other side, in lower case.
    pub people: Vec<String>,
    pub state: LoopState,
    /// When it wakes next, and why.
    pub wake: Option<Wake>,
    /// What the person approved it to send without asking again.
    pub approval: Option<ThreadApproval>,
    /// What it sent, oldest first; the outbound limits are counted from these.
    pub sends: Vec<LoopSend>,
    /// What happened, oldest first.
    pub timeline: Vec<LoopEvent>,
    /// The agent's working notes.
    pub notes: String,
    /// The chats it woke the agent in, oldest first.
    pub chats: Vec<String>,
    pub created_by: CreatedBy,
    /// Started by a run that incoming mail began, or written into by one (its notes, what it
    /// waits for, why it was handed on or closed): every wake of it is taken as begun by mail,
    /// since what it's told may be mail's (owner decisions 2, 5, 6 and 11's care applies).
    pub started_by_mail: bool,
    /// The person paused it: the agent isn't woken, and sends nothing without asking.
    pub paused: bool,
    /// Wakes that failed in a row ([`FAILED_WAKES_MOST`]).
    pub failed_wakes: u8,
    /// Replies from someone it waits on that came while its message was held in the Outbox, or
    /// waited for the person's approval: their keys' ids (or Message-IDs), worked on once that's
    /// settled (at most [`WAKE_MESSAGES_MOST`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replies_waiting: Vec<String>,
    /// When it was made and last changed (Unix seconds).
    pub created: i64,
    pub updated: i64,
    /// The hub's deal it belongs to.
    pub deal: Option<i64>,
    /// The task it belongs to (the one task system).
    pub task: Option<String>,
    /// The agent it's work of, by id, where the chat that started it was one's: none for a
    /// loop kept before there were agents (found from who made it) and one the person tracks
    /// alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The message waiting for the person's approval, as it would go: while the loop is
    /// [`LoopState::AwaitingApproval`], for the window to show without the chat it's in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<Asked>,
}

/// A loop's message waiting for the person's approval, as it would go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Asked {
    /// To and Cc, in lower case.
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    /// Its text, all of it (the first [`ASKED_BODY_MOST`] characters).
    pub body: String,
    /// Why the person is asked ([`Why::said`]).
    pub why: String,
    /// The names of the files it carries ([`LoopOutgoing::files`]), at most [`FILES_NAMED_MOST`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Its blind copies, in lower case: none the agent can ask for, so any here came from the
    /// account, and is why it's asked ([`Why::Bcc`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bcc: Vec<String>,
    /// The signature added under its text as it's sent (the account's own), the first
    /// [`SIGNATURE_SHOWN_MOST`] characters: the person approves all of what goes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub signature: String,
    /// What the checks before sending found in it as it would go, each in a check's words
    /// (`reasons::CHECK_*`), at most [`CHECKS_SHOWN_MOST`]: the person approves knowing them, and
    /// a revision that brings a new one isn't queued until they've seen it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
}

/// The most files an [`Asked`] names: as many as a message may forward or carry of its chat's.
pub const FILES_NAMED_MOST: usize = 40;
/// The most of a signature an [`Asked`] keeps to show, in characters.
pub const SIGNATURE_SHOWN_MOST: usize = 4_000;
/// The most findings of the checks before sending an [`Asked`] keeps.
pub const CHECKS_SHOWN_MOST: usize = 20;

/// A conversation a loop follows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThreadRef {
    /// The Message-ID it began with, as far as is known.
    pub root_id: String,
    /// Its subject as a reply's is compared ([`subject_key`]).
    pub subject_key: String,
    /// The Message-IDs known in it, at most [`THREAD_IDS_MOST`].
    pub ids: Vec<String>,
}

/// Where a loop stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoopState {
    /// The agent is working out what to send.
    #[default]
    Drafting,
    /// What the agent wants to send waits for the person: its proposal in `chat`.
    AwaitingApproval {
        chat: String,
        call: String,
    },
    /// Held in the Outbox until `until`, when it goes.
    Sending {
        outbox: Option<u64>,
        until: i64,
    },
    Sent,
    /// Every recipient's server said it was delivered.
    Delivered,
    /// A read receipt came back.
    Read,
    /// Someone it was waiting on answered.
    Replied,
    /// Nothing to do until a reply comes, or it wakes.
    Waiting,
    /// It needs the person.
    Escalated {
        why: String,
    },
    Done {
        summary: String,
    },
    Failed {
        why: String,
    },
}

impl LoopState {
    /// Its name, as the commands and the timeline say it.
    pub fn name(&self) -> &'static str {
        match self {
            LoopState::Drafting => "drafting",
            LoopState::AwaitingApproval { .. } => "awaitingApproval",
            LoopState::Sending { .. } => "sending",
            LoopState::Sent => "sent",
            LoopState::Delivered => "delivered",
            LoopState::Read => "read",
            LoopState::Replied => "replied",
            LoopState::Waiting => "waiting",
            LoopState::Escalated { .. } => "escalated",
            LoopState::Done { .. } => "done",
            LoopState::Failed { .. } => "failed",
        }
    }

    /// Done or failed: nothing more happens to it unless the person reopens it.
    pub fn closed(&self) -> bool {
        matches!(self, LoopState::Done { .. } | LoopState::Failed { .. })
    }

    /// It waits for the person: a send to approve, or something it can't go on without them.
    pub fn needs_person(&self) -> bool {
        matches!(self, LoopState::AwaitingApproval { .. } | LoopState::Escalated { .. })
    }

    /// It waits for a reply: its message gone, or the agent waiting; a wake time wakes it.
    pub fn waits_for_reply(&self) -> bool {
        matches!(self, LoopState::Sent | LoopState::Delivered | LoopState::Read | LoopState::Waiting)
    }
}

/// When a loop wakes, and why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wake {
    /// Unix seconds.
    pub at: i64,
    pub why: WakeWhy,
    /// A retry's: incoming mail began the wake that failed, so the one tried again is started by
    /// mail too (Always allow and the scripts' web stay off; owner decisions 2 and 5).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_mail: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WakeWhy {
    /// A date the agent or the person chose.
    #[default]
    Date,
    /// No reply came by then.
    NoReplyBy,
    /// A wake failed: it's tried again then.
    Retry,
}

/// What the person approved a loop to send without asking again (owner decision 1): from this
/// account and address, to these recipients, in this conversation, this many more times, until
/// it expires.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThreadApproval {
    pub account: String,
    /// In lower case.
    pub from: String,
    /// To and Cc as approved, in lower case.
    pub recipients: BTreeSet<String>,
    /// The conversation's Message-IDs: a send must answer one of them.
    pub thread_ids: BTreeSet<String>,
    pub subject_key: String,
    /// Sends left (0 to [`FOLLOW_UPS_MOST`]).
    pub sends_left: u8,
    pub approved_at: i64,
    /// 1 to 90 days after it was approved.
    pub expires_at: i64,
    /// Read receipts asked for (MDN), as the person chose.
    pub receipts: bool,
}

impl ThreadApproval {
    /// Whether `message_id` is in the approved conversation.
    pub fn holds(&self, message_id: &str) -> bool {
        let id = message_id.trim();
        !id.is_empty() && self.thread_ids.contains(id)
    }

    /// Whether it has run out by `now`: expired, or no sends left.
    pub fn spent(&self, now: i64) -> bool {
        self.sends_left == 0 || now >= self.expires_at
    }
}

/// A message a loop sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoopSend {
    pub compose_id: u64,
    pub outbox: Option<u64>,
    pub message_id: String,
    /// The delivery reports' envelope id it was sent with (random, never personal).
    pub envid: String,
    /// When it goes: held in the Outbox, the time it's held until, which the limits count it by
    /// ([`used`]).
    pub at: i64,
    pub by: SentBy,
    pub recipients: Vec<RcptState>,
    /// Its subject: a follow-up to it, before it's listed in Sent, answers with it.
    pub subject: String,
    /// It used one of the thread approval's follow-ups (sent without asking): given back if it's
    /// cancelled before it goes.
    pub counted: bool,
}

/// A message the agent asks to send in a loop: what it says, and what it gives of whom it goes to,
/// its subject and the message it answers; what it leaves out is the loop's (the message it
/// answers is the conversation's newest, its sender answered, its subject kept).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopOutgoing {
    pub loop_id: String,
    /// What it says (at most [`LOOP_BODY_MOST`] bytes).
    pub body: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    /// At most [`LOOP_SUBJECT_MOST`] characters.
    pub subject: Option<String>,
    /// The message it answers, by its key's id (`account:validity:uid:folder`).
    pub reply_to: Option<String>,
    /// The files it carries (one the agent made in its chat, or a message's it forwards): with
    /// any, it's always the person's to approve ([`Why::Attachments`]).
    pub files: Vec<LoopFile>,
}

/// A file a loop's message carries: its name, type and bytes.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LoopFile {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for LoopFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LoopFile({}, {} bytes)", self.mime, self.data.len())
    }
}

/// A loop the agent proposed to start (`start_loop`), as the person approves it: approving it is
/// the thread approval (owner decision 1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopStart {
    /// The chat it was proposed in, and whether arriving mail began that chat.
    pub chat: String,
    pub started_by_mail: bool,
    pub goal: String,
    pub account: String,
    /// Its first message (the loop's id left empty: it has none yet).
    pub first: Option<LoopOutgoing>,
    /// With no first message, the message whose conversation it follows (its key's id).
    pub follows: Option<String>,
    /// Messages it may send after the first without asking again, and for how many days.
    pub follow_ups: u8,
    pub days: i64,
    /// No reply by then: it chases.
    pub reply_by: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SentBy {
    #[default]
    Agent,
    Person,
}

/// What's known of a send to one recipient.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RcptState {
    /// In lower case.
    pub addr: String,
    pub delivery: Delivery,
    pub read_at: Option<i64>,
    pub replied_at: Option<i64>,
}

/// What delivery reports said of a send to one recipient.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Delivery {
    #[default]
    Unknown,
    Delivered,
    /// Passed on to a server that sends no reports.
    Relayed,
    Delayed,
    Failed {
        status: String,
        diag: String,
    },
}

/// Something that happened to a loop.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoopEvent {
    pub at: i64,
    pub kind: EventKind,
    /// What more there is to say: a why, a summary, a note (at most [`EVENT_TEXT_MOST`]).
    pub text: String,
    /// The message it's about.
    pub message: Option<String>,
    /// The chat it happened in.
    pub chat: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    #[default]
    Created,
    Asked,
    Approved,
    Declined,
    Queued,
    Sent,
    SendFailed,
    Cancelled,
    Delivered,
    Delayed,
    DeliveryFailed,
    /// The outgoing server doesn't send delivery reports: none will come.
    NoReports,
    Read,
    Disposition,
    Reply,
    Stranger,
    Waiting,
    Woke,
    WakeFailed,
    Escalated,
    Done,
    Failed,
    Reopened,
    Paused,
    Resumed,
    ApprovalRevoked,
}

/// Who made a loop.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CreatedBy {
    /// The person, tracking a conversation themselves: no AI is woken for it.
    #[default]
    Person,
    /// The assistant, in this chat.
    Chat { id: String },
    /// One of the person's automations.
    Automation { name: String },
}

impl LoopItem {
    /// A new loop, as `by` made it at `now`: tracked by the person, it waits (no AI works on
    /// it); made by the assistant or an automation, the agent starts drafting.
    pub fn new(id: String, goal: &str, account: &str, from: &str, by: CreatedBy, now: i64) -> LoopItem {
        let state = if by == CreatedBy::Person { LoopState::Waiting } else { LoopState::Drafting };
        LoopItem {
            id,
            goal: cut(goal.trim(), GOAL_MOST),
            account: cut_bytes(account.trim(), ID_MOST),
            from: address(from).unwrap_or_default(),
            state,
            timeline: vec![LoopEvent { at: now, kind: EventKind::Created, ..LoopEvent::default() }],
            created_by: by,
            created: now,
            updated: now,
            ..LoopItem::default()
        }
    }

    /// Whether the agent works on it: one the person tracks alone never wakes it.
    pub fn agent_works(&self) -> bool {
        self.created_by != CreatedBy::Person
    }

    /// `event` added to the timeline, the oldest dropped past [`TIMELINE_MOST`].
    pub fn noted(&mut self, event: LoopEvent) {
        self.timeline.push(LoopEvent { text: cut(&event.text, EVENT_TEXT_MOST), ..event });
        let over = self.timeline.len().saturating_sub(TIMELINE_MOST);
        self.timeline.drain(..over);
    }

    /// Whether a Message-ID is in a conversation the loop follows.
    pub fn follows(&self, message_id: &str) -> bool {
        let id = message_id.trim();
        !id.is_empty() && self.threads.iter().any(|t| t.root_id == id || t.ids.iter().any(|i| i == id))
    }

    /// The loop as read from its file, made sound: every field cut to its cap, addresses in
    /// lower case; `None` for one that can't be a loop (its id, its account).
    pub fn sound(self) -> Option<LoopItem> {
        if !id_ok(&self.id) || self.account.trim().is_empty() || self.account.len() > ID_MOST {
            return None;
        }
        let newest = |n: usize, most: usize| n.saturating_sub(most);
        let mut sends = self.sends;
        sends.drain(..newest(sends.len(), SENDS_MOST));
        let mut chats: Vec<String> = self.chats.into_iter().filter(|c| !c.is_empty() && c.len() <= ID_MOST).collect();
        chats.drain(..newest(chats.len(), CHATS_MOST));
        let mut replies_waiting: Vec<String> = self.replies_waiting.into_iter().filter(|r| !r.trim().is_empty() && r.len() <= ID_MOST).collect();
        replies_waiting.drain(..newest(replies_waiting.len(), WAKE_MESSAGES_MOST));
        let mut timeline = self.timeline;
        timeline.drain(..newest(timeline.len(), TIMELINE_MOST));
        Some(LoopItem {
            goal: cut(&self.goal, GOAL_MOST),
            from: address(&self.from).unwrap_or_default(),
            threads: self.threads.into_iter().take(THREADS_MOST).map(ThreadRef::sound).collect(),
            people: addresses(self.people.iter().map(String::as_str), PEOPLE_MOST),
            state: self.state.sound(),
            approval: self.approval.map(ThreadApproval::sound),
            sends: sends.into_iter().map(LoopSend::sound).collect(),
            timeline: timeline.into_iter().map(LoopEvent::sound).collect(),
            notes: cut(&self.notes, NOTES_MOST),
            chats,
            created_by: self.created_by.sound(),
            failed_wakes: self.failed_wakes.min(FAILED_WAKES_MOST),
            replies_waiting,
            task: self.task.filter(|t| !t.is_empty() && t.len() <= ID_MOST),
            agent: self.agent.filter(|a| !a.is_empty() && a.len() <= ID_MOST),
            asked: self.asked.map(Asked::sound),
            ..self
        })
    }
}

impl Asked {
    /// Made sound: its addresses as kept, each text within its cap.
    pub fn sound(self) -> Asked {
        Asked {
            to: addresses(self.to.iter().map(String::as_str), PEOPLE_MOST),
            cc: addresses(self.cc.iter().map(String::as_str), PEOPLE_MOST),
            subject: cut(&self.subject, LOOP_SUBJECT_MOST),
            body: cut(&self.body, ASKED_BODY_MOST),
            why: cut(&self.why, REASON_MOST),
            files: self.files.iter().take(FILES_NAMED_MOST).map(|f| cut(f, LOOP_SUBJECT_MOST)).collect(),
            checks: self.checks.iter().take(CHECKS_SHOWN_MOST).map(|c| cut(c, REASON_MOST)).collect(),
            bcc: addresses(self.bcc.iter().map(String::as_str), PEOPLE_MOST),
            signature: cut(self.signature.trim(), SIGNATURE_SHOWN_MOST),
        }
    }
}

impl ThreadRef {
    /// Made sound: its Message-IDs as kept, each once, the newest [`THREAD_IDS_MOST`]; its
    /// subject as compared.
    pub fn sound(self) -> ThreadRef {
        ThreadRef { root_id: message_id(&self.root_id).unwrap_or_default(), subject_key: subject_key(&self.subject_key), ids: ids(self.ids) }
    }
}

impl LoopState {
    fn sound(self) -> LoopState {
        match self {
            LoopState::AwaitingApproval { chat, call } => {
                LoopState::AwaitingApproval { chat: cut_bytes(&chat, ID_MOST), call: cut_bytes(&call, ID_MOST) }
            }
            LoopState::Escalated { why } => LoopState::Escalated { why: cut(&why, REASON_MOST) },
            LoopState::Done { summary } => LoopState::Done { summary: cut(&summary, REASON_MOST) },
            LoopState::Failed { why } => LoopState::Failed { why: cut(&why, REASON_MOST) },
            other => other,
        }
    }
}

impl ThreadApproval {
    /// Made sound: its addresses and Message-IDs as kept, each within its cap; its count at most
    /// [`FOLLOW_UPS_MOST`]; expiring at most [`APPROVAL_DAYS`] after it was approved.
    pub fn sound(self) -> ThreadApproval {
        let most = self.approved_at.saturating_add(APPROVAL_DAYS.end().saturating_mul(DAY));
        ThreadApproval {
            account: cut_bytes(&self.account, ID_MOST),
            from: address(&self.from).unwrap_or_default(),
            recipients: addresses(self.recipients.iter().map(String::as_str), PEOPLE_MOST).into_iter().collect(),
            thread_ids: ids(self.thread_ids.into_iter().collect()).into_iter().collect(),
            subject_key: subject_key(&self.subject_key),
            sends_left: self.sends_left.min(FOLLOW_UPS_MOST),
            expires_at: self.expires_at.min(most),
            ..self
        }
    }
}

impl LoopSend {
    fn sound(self) -> LoopSend {
        let mut recipients: Vec<RcptState> = self.recipients.into_iter().filter_map(RcptState::sound).collect();
        recipients.truncate(PEOPLE_MOST);
        LoopSend {
            message_id: message_id(&self.message_id).unwrap_or_default(),
            envid: cut_bytes(&self.envid, ID_MOST),
            subject: cut(&self.subject, LOOP_SUBJECT_MOST),
            recipients,
            ..self
        }
    }
}

impl RcptState {
    fn sound(self) -> Option<RcptState> {
        let delivery = match self.delivery {
            Delivery::Failed { status, diag } => Delivery::Failed { status: cut(&status, REASON_MOST), diag: cut(&diag, REASON_MOST) },
            other => other,
        };
        Some(RcptState { addr: address(&self.addr)?, delivery, ..self })
    }
}

impl LoopEvent {
    fn sound(self) -> LoopEvent {
        LoopEvent {
            text: cut(&self.text, EVENT_TEXT_MOST),
            message: self.message.and_then(|m| message_id(&m)),
            chat: self.chat.filter(|c| !c.is_empty() && c.len() <= ID_MOST),
            ..self
        }
    }
}

impl CreatedBy {
    fn sound(self) -> CreatedBy {
        match self {
            CreatedBy::Chat { id } => CreatedBy::Chat { id: cut_bytes(&id, ID_MOST) },
            CreatedBy::Automation { name } => CreatedBy::Automation { name: cut(&name, REASON_MOST) },
            CreatedBy::Person => CreatedBy::Person,
        }
    }
}

/// Whether `id` is a loop's: `l` and ten lower-case hex digits.
pub fn id_ok(id: &str) -> bool {
    id.len() == 1 + ID_DIGITS && id.starts_with('l') && id.bytes().skip(1).all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A loop's id from random bits.
pub fn id_from(bits: u64) -> String {
    format!("l{:010x}", bits & 0xff_ffff_ffff)
}

/// `text` cut to `most` characters.
pub fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// `text` cut to `most` bytes, at a character's edge.
fn cut_bytes(text: &str, most: usize) -> String {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or_default().to_string()
}

/// An address as loops keep it: trimmed, in lower case; `None` for one that can't be one.
pub fn address(a: &str) -> Option<String> {
    let a = a.trim();
    (!a.is_empty() && a.len() <= ADDRESS_MOST && a.contains('@') && !a.contains(char::is_whitespace)).then(|| a.to_lowercase())
}

/// Addresses as loops keep them ([`address`]), each once, the first `most`.
pub fn addresses<'a>(list: impl Iterator<Item = &'a str>, most: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in list.filter_map(address) {
        if out.len() >= most {
            break;
        }
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// A Message-ID as loops keep it: trimmed, with its angle brackets as written; `None` for an
/// empty one or one too long to be one.
pub fn message_id(id: &str) -> Option<String> {
    let id = id.trim();
    (!id.is_empty() && id.len() <= ID_MOST && !id.contains(char::is_whitespace)).then(|| id.to_string())
}

/// Message-IDs as loops keep them, each once, the newest [`THREAD_IDS_MOST`].
fn ids(list: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in list.iter().filter_map(|i| message_id(i)) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    let over = out.len().saturating_sub(THREAD_IDS_MOST);
    out.drain(..over);
    out
}

/// A subject as a reply's is compared with the message it answers: without its `Re:`, `AW:`…
/// and `[tags]`, in lower case, at most [`SUBJECT_KEY_MOST`] bytes.
pub fn subject_key(subject: &str) -> String {
    cut_bytes(&crate::thread::base_subject(subject).to_lowercase(), SUBJECT_KEY_MOST)
}

#[cfg(test)]
mod tests;
