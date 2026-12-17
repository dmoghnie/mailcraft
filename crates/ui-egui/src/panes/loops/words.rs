//! What Open loops says of a loop: where it stands and what comes next, what happened to it,
//! and what the delivery reports said of its mail, in the window's language.

use mailcraft_engine::loops::{Delivery, EventKind, LoopItem, LoopState, RcptState, WakeWhy};
use mailcraft_engine::model::dates::{self, Clock};

/// A moment as the list writes it.
pub(super) fn when(at: i64, clock: &Clock) -> String {
    crate::i18n::date(&dates::when_text(at, clock))
}

/// Where a loop stands, in a word or two.
pub(super) fn state(s: &LoopState) -> &'static str {
    match s {
        LoopState::Drafting => tl!("Writing"),
        LoopState::AwaitingApproval { .. } => tl!("Waiting for your approval"),
        LoopState::Sending { .. } => tl!("Held in the Outbox"),
        LoopState::Sent => tl!("Message sent"),
        LoopState::Delivered => tl!("Delivered"),
        LoopState::Read => tl!("Read by them"),
        LoopState::Replied => tl!("Reply came"),
        LoopState::Waiting => tl!("Waiting"),
        LoopState::Escalated { .. } => tl!("Needs you"),
        LoopState::Done { .. } => tl!("Done"),
        LoopState::Failed { .. } => tl!("Failed"),
    }
}

/// What comes next for `l`: what it waits for, and until when.
pub(super) fn next_step(l: &LoopItem, clock: &Clock) -> String {
    if l.paused && !l.state.closed() {
        return tl!("Paused: nothing is sent and MailCraft's AI doesn't work on it").to_string();
    }
    match &l.state {
        LoopState::Drafting if l.agent_works() => tl!("MailCraft's AI is writing the next message").to_string(),
        LoopState::AwaitingApproval { .. } => tl!("Its message goes once you approve it").to_string(),
        LoopState::Sending { until, .. } => tf!("Goes {when} unless you cancel it", when = when(*until, clock)),
        LoopState::Replied => tl!("MailCraft's AI is reading the reply").to_string(),
        LoopState::Escalated { why } => crate::i18n::error(why),
        LoopState::Done { summary } if !summary.trim().is_empty() => summary.clone(),
        LoopState::Failed { why } => crate::i18n::error(why),
        LoopState::Done { .. } => String::new(),
        _ => match l.wake {
            Some(w) if w.why == WakeWhy::NoReplyBy => tf!("Waits for a reply until {when}", when = when(w.at, clock)),
            Some(w) if w.why == WakeWhy::Retry => tf!("MailCraft's AI tries again {when}", when = when(w.at, clock)),
            Some(w) => tf!("MailCraft's AI looks at it again {when}", when = when(w.at, clock)),
            None => tl!("Waits for a reply").to_string(),
        },
    }
}

/// What happened, as its timeline says it.
pub(super) fn event(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Created => tl!("Started"),
        EventKind::Asked => tl!("Asked for your approval"),
        EventKind::Approved => tl!("You approved it"),
        EventKind::Declined => tl!("You declined it"),
        EventKind::Queued => tl!("Held in the Outbox"),
        EventKind::Sent => tl!("Message sent"),
        EventKind::SendFailed => tl!("Couldn't be sent"),
        EventKind::Cancelled => tl!("You cancelled it"),
        EventKind::Delivered => tl!("Delivered"),
        EventKind::Delayed => tl!("Delivery delayed"),
        EventKind::DeliveryFailed => tl!("Delivery failed"),
        EventKind::NoReports => tl!("The server sends no delivery reports"),
        EventKind::Read => tl!("Read by them"),
        EventKind::Disposition => tl!("Read receipt came back"),
        EventKind::Reply => tl!("Reply came"),
        EventKind::Stranger => tl!("Someone else wrote"),
        EventKind::Waiting => tl!("Waiting"),
        EventKind::Woke => tl!("MailCraft's AI worked on it"),
        EventKind::WakeFailed => tl!("MailCraft's AI couldn't work on it"),
        EventKind::Escalated => tl!("Needs you"),
        EventKind::Done => tl!("Done"),
        EventKind::Failed => tl!("Failed"),
        EventKind::Reopened => tl!("Reopened"),
        EventKind::Paused => tl!("Paused"),
        EventKind::Resumed => tl!("Resumed"),
        EventKind::ApprovalRevoked => tl!("Approval taken back"),
    }
}

/// Whether an event is a report on the loop's mail: a delivery report or a read receipt.
pub(super) fn is_report(kind: EventKind) -> bool {
    matches!(kind, EventKind::Delivered | EventKind::Delayed | EventKind::DeliveryFailed | EventKind::Read | EventKind::Disposition)
}

/// What's known of a message to one recipient: delivered, read, answered.
pub(super) fn recipient(r: &RcptState, clock: &Clock) -> String {
    let delivery = match &r.delivery {
        Delivery::Unknown => tl!("No report yet").to_string(),
        Delivery::Delivered => tl!("Delivered").to_string(),
        Delivery::Relayed => tl!("Passed on: no report comes").to_string(),
        Delivery::Delayed => tl!("Delivery delayed").to_string(),
        Delivery::Failed { diag, status } => {
            let why = if diag.trim().is_empty() { status } else { diag };
            tf!("Delivery failed: {why}", why = why.as_str())
        }
    };
    let mut said = vec![delivery];
    if let Some(at) = r.read_at {
        said.push(tf!("read {when}", when = when(at, clock)));
    }
    if let Some(at) = r.replied_at {
        said.push(tf!("answered {when}", when = when(at, clock)));
    }
    said.join(" · ")
}
