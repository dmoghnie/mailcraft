//! How a loop moves from state to state: one pure function, [`next`], of the loop, what
//! happened ([`Trigger`]) and the time. It answers the loop as it is after it, and whether to
//! wake the agent; or refuses what can't happen now (a send that isn't held, a wait while a send
//! waits for approval), leaving the loop as it was.
//!
//! What the agent, the person and the sending do is refused when it can't happen in the state
//! the loop is in. What mail says (a reply, a report, someone else in the conversation) happened
//! whatever the loop's state: where it changes nothing it's only noted in the timeline. Replies
//! and reports can be forged, so they only change a loop's state or ask the person; only a reply
//! from someone the loop waits on wakes the agent, and someone else writing in the conversation
//! never does (an injection guard).

use super::reasons::{DATE_CAME, NO_REPLY_BY, NOT_DELIVERED, SEND_CANCELLED, STRANGER, WAKES_FAILED, fill};
use super::{CreatedBy, EventKind, FAILED_WAKES_MOST, LoopEvent, LoopItem, LoopState, REASON_MOST, Wake, WakeWhy, cut};

/// How long after a failed wake it's tried again, times the failures so far.
const RETRY_AFTER: i64 = 3_600;
/// What the timeline says of a held message MailCraft took back for a reply.
pub const WITHDRAWN: &str = "taken back before it went: a reply came while it was held";

/// What happened to a loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// The gate asked the person about the agent's send: its proposal is `call` in `chat`.
    Asked { chat: String, call: String },
    /// The send went to the Outbox, held until `until` (the gate let it through, or the person
    /// approved it).
    Queued { outbox: Option<u64>, until: i64 },
    /// The person declined the send: the agent is told, and drafts again.
    Declined,
    /// The held send went.
    Sent,
    /// The server refused it for good.
    SendFailed { why: String },
    /// The person cancelled it while it was held.
    SendCancelled,
    /// MailCraft took the agent's held message back before it went, because a reply came that
    /// it was written without: the agent works on the reply instead.
    Withdrawn,
    /// Delivery reports: delivered (or relayed) to `every_recipient` or only some.
    Delivered { every_recipient: bool },
    /// A delivery report said it failed for a recipient.
    DeliveryFailed { why: String },
    /// A delivery report said it's delayed.
    DeliveryDelayed,
    /// A read receipt: `displayed`, or another disposition (deleted, dispatched, processed).
    Disposition { displayed: bool },
    /// A reply in the conversation from someone it waits on (an approved recipient, or one of
    /// the people in it): its Message-ID, and its key's id where it's known (what the agent is
    /// pointed at when it's woken for it).
    Reply { message: String, key: Option<String> },
    /// A message in the conversation from anyone else.
    Stranger { message: String },
    /// Its wake time came.
    WakeDue,
    /// The agent waits: for a reply, and until `wake` when there's one.
    Wait { wake: Option<Wake>, note: String },
    /// The agent finished it: done, or failed.
    Finish { done: bool, summary: String },
    /// The agent asks the person.
    Escalate { why: String },
    /// A wake of the agent ran.
    WakeRan { chat: String },
    /// A wake of the agent failed (the model, the budget, privacy): `by_mail`, incoming mail
    /// began it, and so does the wake that tries it again.
    WakeFailed { why: String, by_mail: bool },
    /// What the person did.
    Person(PersonAct),
}

/// What the person does to a loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersonAct {
    Done {
        summary: String,
    },
    /// Done, failed or escalated: back to work.
    Reopen,
    Pause,
    Resume,
    /// The thread approval taken back: every send is asked again.
    RevokeApproval,
}

/// A loop after what happened, and whether the agent is woken for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub item: LoopItem,
    pub wake_agent: bool,
}

/// Why something can't happen to a loop now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Closed,
    Paused,
    NotWhile(&'static str),
    NotDue,
    Already(&'static str),
    Held,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Closed => f.write_str("the loop is closed: reopen it first"),
            Refused::Paused => f.write_str("the loop is paused: resume it first"),
            Refused::NotWhile(state) => write!(f, "that can't happen while the loop is {state}"),
            Refused::NotDue => f.write_str("its wake time hasn't come"),
            Refused::Already(state) => write!(f, "the loop is already {state}"),
            Refused::Held => f.write_str("its message is still held in the Outbox: cancel the send first"),
        }
    }
}

impl std::error::Error for Refused {}

/// The loop after `trigger` at `now`, or why it can't happen.
pub fn next(item: &LoopItem, trigger: Trigger, now: i64) -> Result<Step, Refused> {
    let mut to = item.clone();
    to.updated = now;
    let wake = match trigger {
        Trigger::Person(act) => person(&mut to, act, now)?,
        Trigger::Asked { .. }
        | Trigger::Queued { .. }
        | Trigger::Declined
        | Trigger::Sent
        | Trigger::SendFailed { .. }
        | Trigger::SendCancelled
        | Trigger::Withdrawn => sending(&mut to, trigger, now)?,
        Trigger::Delivered { .. }
        | Trigger::DeliveryFailed { .. }
        | Trigger::DeliveryDelayed
        | Trigger::Disposition { .. }
        | Trigger::Reply { .. }
        | Trigger::Stranger { .. } => mail(&mut to, trigger, now),
        Trigger::WakeDue => wake_due(&mut to, now)?,
        Trigger::Wait { .. } | Trigger::Finish { .. } | Trigger::Escalate { .. } => agent(&mut to, trigger, now)?,
        Trigger::WakeRan { .. } | Trigger::WakeFailed { .. } => woke(&mut to, trigger, now)?,
    };
    // A paused loop, or one the person tracks alone, never wakes the agent.
    let wake_agent = wake && !to.paused && to.agent_works();
    Ok(Step { item: to, wake_agent })
}

/// An entry of `kind` at `now` saying `text`.
fn event(kind: EventKind, text: &str, now: i64) -> LoopEvent {
    LoopEvent { at: now, kind, text: text.to_string(), ..LoopEvent::default() }
}

/// An entry about `message`.
fn about(kind: EventKind, message: &str, now: i64) -> LoopEvent {
    LoopEvent { message: super::message_id(message), ..event(kind, "", now) }
}

/// It's open: neither done nor failed.
fn open(item: &LoopItem) -> Result<(), Refused> {
    if item.state.closed() { Err(Refused::Closed) } else { Ok(()) }
}

/// It's open and not paused: the agent and the sending may act on it.
fn running(item: &LoopItem) -> Result<(), Refused> {
    open(item)?;
    if item.paused { Err(Refused::Paused) } else { Ok(()) }
}

/// It asks the person. Whatever was retrying a failed wake stops: a reply or the retry time
/// mustn't take the loop past what it now asks (someone else writing in the conversation is an
/// injection guard). A failed wake sets its retry again after this ([`woke`]).
fn escalate(item: &mut LoopItem, why: &str, now: i64) {
    item.state = LoopState::Escalated { why: cut(why, REASON_MOST) };
    item.failed_wakes = 0;
    if item.wake.is_some_and(|w| w.why == WakeWhy::Retry) {
        item.wake = None;
    }
    item.noted(event(EventKind::Escalated, why, now));
}

/// The replies that came while its message was held or waited for approval, taken to be worked
/// on now: the loop is replied to, and the agent woken for them. Whether there were any.
fn replies_taken(to: &mut LoopItem) -> bool {
    if to.replies_waiting.is_empty() {
        return false;
    }
    to.replies_waiting.clear();
    to.state = LoopState::Replied;
    true
}

/// The send's way: asked, held, sent, refused, cancelled. Pausing doesn't stop a message
/// already held in the Outbox: what became of it is recorded paused or not, or the loop would
/// stay sending for good. Nor does it stop the person declining one: its proposal is gone, so
/// the loop mustn't wait on it. Replies that came meanwhile are worked on once the message has
/// gone, been declined or been taken back ([`replies_taken`]).
fn sending(to: &mut LoopItem, trigger: Trigger, now: i64) -> Result<bool, Refused> {
    if matches!(trigger, Trigger::Sent | Trigger::SendFailed { .. } | Trigger::SendCancelled | Trigger::Declined | Trigger::Withdrawn) {
        open(to)?;
    } else {
        running(to)?;
    }
    let state = to.state.name();
    // The agent sends, or proposes, in the states the gate lets a send through ([`super::gate`]).
    let free =
        matches!(to.state, LoopState::Drafting | LoopState::Replied | LoopState::Sent | LoopState::Delivered | LoopState::Read | LoopState::Waiting);
    match (&to.state, trigger) {
        (_, Trigger::Asked { chat, call }) if free => {
            to.noted(LoopEvent { chat: Some(chat.clone()), ..event(EventKind::Asked, "", now) });
            to.state = LoopState::AwaitingApproval { chat, call };
            Ok(false)
        }
        (_, Trigger::Queued { outbox, until }) if free || matches!(to.state, LoopState::AwaitingApproval { .. }) => {
            if matches!(to.state, LoopState::AwaitingApproval { .. }) {
                to.noted(event(EventKind::Approved, "", now));
            }
            to.state = LoopState::Sending { outbox, until };
            to.wake = None;
            to.noted(event(EventKind::Queued, "", now));
            Ok(false)
        }
        (LoopState::AwaitingApproval { .. }, Trigger::Declined) => {
            to.state = LoopState::Drafting;
            to.noted(event(EventKind::Declined, "", now));
            replies_taken(to);
            Ok(true)
        }
        (LoopState::Sending { .. }, Trigger::Sent) => {
            to.state = LoopState::Sent;
            to.noted(event(EventKind::Sent, "", now));
            Ok(replies_taken(to))
        }
        (LoopState::Sending { .. }, Trigger::Withdrawn) => {
            to.noted(event(EventKind::Cancelled, WITHDRAWN, now));
            to.state = LoopState::Replied;
            to.replies_waiting.clear();
            Ok(true)
        }
        (LoopState::Sending { .. }, Trigger::SendFailed { why }) => {
            to.noted(event(EventKind::SendFailed, &why, now));
            escalate(to, &why, now);
            Ok(false)
        }
        (LoopState::Sending { .. }, Trigger::SendCancelled) => {
            to.noted(event(EventKind::Cancelled, "", now));
            escalate(to, SEND_CANCELLED, now);
            Ok(false)
        }
        _ => Err(Refused::NotWhile(state)),
    }
}

/// What mail said: never refused, only noted where it changes nothing.
fn mail(to: &mut LoopItem, trigger: Trigger, now: i64) -> bool {
    let closed = to.state.closed();
    let after_send = matches!(to.state, LoopState::Sent | LoopState::Delivered | LoopState::Read);
    match trigger {
        Trigger::Delivered { every_recipient } => {
            to.noted(event(EventKind::Delivered, "", now));
            if every_recipient && to.state == LoopState::Sent {
                to.state = LoopState::Delivered;
            }
            false
        }
        Trigger::DeliveryFailed { why } => {
            to.noted(event(EventKind::DeliveryFailed, &why, now));
            if closed {
                return false;
            }
            escalate(to, &fill(NOT_DELIVERED, &[("why", &why)]), now);
            true
        }
        Trigger::DeliveryDelayed => {
            to.noted(event(EventKind::Delayed, "", now));
            false
        }
        Trigger::Disposition { displayed } => {
            to.noted(event(if displayed { EventKind::Read } else { EventKind::Disposition }, "", now));
            if displayed && matches!(to.state, LoopState::Sent | LoopState::Delivered) {
                to.state = LoopState::Read;
            }
            false
        }
        Trigger::Reply { message, key } => {
            to.noted(about(EventKind::Reply, &message, now));
            if after_send || to.state == LoopState::Waiting || retrying(to) {
                to.state = LoopState::Replied;
                to.wake = None;
                return true;
            }
            // Its message held, or waiting for the person: the reply is worked on once that's
            // settled, never left to the next deadline.
            if matches!(to.state, LoopState::Sending { .. } | LoopState::AwaitingApproval { .. }) {
                let waiting = key.filter(|k| !k.trim().is_empty()).unwrap_or(message);
                if !to.replies_waiting.contains(&waiting) {
                    to.replies_waiting.push(waiting);
                }
                let over = to.replies_waiting.len().saturating_sub(super::WAKE_MESSAGES_MOST);
                to.replies_waiting.drain(..over);
            }
            false
        }
        Trigger::Stranger { message } => {
            to.noted(about(EventKind::Stranger, &message, now));
            if !closed {
                escalate(to, STRANGER, now);
            }
            false
        }
        _ => false,
    }
}

/// Escalated by a wake that failed, fewer than [`FAILED_WAKES_MOST`] times in a row: a reply or
/// its retry time wakes it again.
fn retrying(item: &LoopItem) -> bool {
    matches!(item.state, LoopState::Escalated { .. }) && (1..FAILED_WAKES_MOST).contains(&item.failed_wakes)
}

/// Its wake time came: waiting (or its message sent, and no reply yet), the agent writes a
/// chaser (one the person tracks alone asks them: nobody replied by the deadline); a failed
/// wake is tried again.
fn wake_due(to: &mut LoopItem, now: i64) -> Result<bool, Refused> {
    running(to)?;
    if !to.state.waits_for_reply() && !retrying(to) {
        return Err(Refused::NotWhile(to.state.name()));
    }
    let wake = to.wake.ok_or(Refused::NotDue)?;
    if wake.at > now {
        return Err(Refused::NotDue);
    }
    to.wake = None;
    if !to.agent_works() {
        let why = if wake.why == WakeWhy::NoReplyBy { NO_REPLY_BY } else { DATE_CAME };
        escalate(to, why, now);
        return Ok(false);
    }
    to.state = LoopState::Drafting;
    to.noted(event(EventKind::Woke, "", now));
    Ok(true)
}

/// What the agent does: wait, finish, ask the person. With its message held, it may say when
/// to wake if no reply comes (the loop stays sending until it goes), or ask the person.
fn agent(to: &mut LoopItem, trigger: Trigger, now: i64) -> Result<bool, Refused> {
    running(to)?;
    let state = to.state.name();
    if matches!(to.state, LoopState::Sending { .. }) {
        return match trigger {
            Trigger::Wait { wake, note } => {
                to.wake = wake;
                to.noted(event(EventKind::Waiting, &note, now));
                Ok(false)
            }
            Trigger::Escalate { why } => {
                escalate(to, &why, now);
                Ok(false)
            }
            _ => Err(Refused::Held),
        };
    }
    // What waits for the person stays theirs to settle.
    if to.state.needs_person() && !matches!(trigger, Trigger::Escalate { .. }) {
        return Err(Refused::NotWhile(state));
    }
    match trigger {
        Trigger::Wait { wake, note } => {
            to.state = LoopState::Waiting;
            to.wake = wake;
            to.noted(event(EventKind::Waiting, &note, now));
        }
        Trigger::Finish { done: true, summary } => {
            to.noted(event(EventKind::Done, &summary, now));
            to.state = LoopState::Done { summary: cut(&summary, REASON_MOST) };
            to.wake = None;
        }
        Trigger::Finish { done: false, summary } => {
            to.noted(event(EventKind::Failed, &summary, now));
            to.state = LoopState::Failed { why: cut(&summary, REASON_MOST) };
            to.wake = None;
        }
        Trigger::Escalate { why } => {
            if matches!(to.state, LoopState::AwaitingApproval { .. }) {
                return Err(Refused::NotWhile(state));
            }
            escalate(to, &why, now);
        }
        _ => return Err(Refused::NotWhile(state)),
    }
    Ok(false)
}

/// A wake of the agent ran, or failed: a failure asks the person, and is tried again later until
/// [`FAILED_WAKES_MOST`] fail in a row; one after a send was held or asked about leaves that be.
fn woke(to: &mut LoopItem, trigger: Trigger, now: i64) -> Result<bool, Refused> {
    open(to)?;
    match trigger {
        Trigger::WakeRan { chat } => {
            to.failed_wakes = 0;
            if !chat.is_empty() && !to.chats.contains(&chat) {
                to.chats.push(chat);
                let over = to.chats.len().saturating_sub(super::CHATS_MOST);
                to.chats.drain(..over);
            }
        }
        Trigger::WakeFailed { why, by_mail } => {
            let failed = to.failed_wakes.saturating_add(1).min(FAILED_WAKES_MOST);
            to.noted(event(EventKind::WakeFailed, &why, now));
            if matches!(to.state, LoopState::Sending { .. } | LoopState::AwaitingApproval { .. }) {
                // The run failed after it held a message, or asked the person about one: that
                // stays as it is, for the send's outcome or the person's answer to move on.
                // Escalated, the held message's going would be refused, and a retry would draft
                // another as if none had gone.
                to.failed_wakes = failed;
            } else if failed < FAILED_WAKES_MOST {
                escalate(to, &why, now);
                let after = RETRY_AFTER.saturating_mul(i64::from(failed));
                to.wake = Some(Wake { at: now.saturating_add(after), why: WakeWhy::Retry, by_mail });
                to.failed_wakes = failed;
            } else {
                escalate(to, &fill(WAKES_FAILED, &[("n", &FAILED_WAKES_MOST.to_string()), ("why", &why)]), now);
                to.wake = None;
                to.failed_wakes = failed;
            }
        }
        _ => return Err(Refused::NotWhile(to.state.name())),
    }
    Ok(false)
}

/// What the person does.
fn person(to: &mut LoopItem, act: PersonAct, now: i64) -> Result<bool, Refused> {
    match act {
        PersonAct::Done { summary } => {
            open(to)?;
            if matches!(to.state, LoopState::Sending { .. }) {
                return Err(Refused::Held);
            }
            to.noted(event(EventKind::Done, &summary, now));
            to.state = LoopState::Done { summary: cut(&summary, REASON_MOST) };
            to.wake = None;
            Ok(false)
        }
        PersonAct::Reopen => {
            if !to.state.closed() && !matches!(to.state, LoopState::Escalated { .. }) {
                return Err(Refused::NotWhile(to.state.name()));
            }
            to.failed_wakes = 0;
            to.wake = None;
            to.noted(event(EventKind::Reopened, "", now));
            // One the person tracks alone waits again; the agent drafts again on its own, or
            // works on the replies that came while its message was held.
            let agent = to.created_by != CreatedBy::Person;
            to.state = if agent { LoopState::Drafting } else { LoopState::Waiting };
            if agent {
                replies_taken(to);
            }
            Ok(agent)
        }
        PersonAct::Pause => {
            open(to)?;
            if to.paused {
                return Err(Refused::Already("paused"));
            }
            to.paused = true;
            to.noted(event(EventKind::Paused, "", now));
            Ok(false)
        }
        PersonAct::Resume => {
            open(to)?;
            if !to.paused {
                return Err(Refused::Already("running"));
            }
            to.paused = false;
            to.noted(event(EventKind::Resumed, "", now));
            // What came while it was paused is worked on now.
            Ok(matches!(to.state, LoopState::Drafting | LoopState::Replied))
        }
        PersonAct::RevokeApproval => {
            if to.approval.take().is_none() {
                return Err(Refused::Already("without an approval"));
            }
            to.noted(event(EventKind::ApprovalRevoked, "", now));
            Ok(false)
        }
    }
}
