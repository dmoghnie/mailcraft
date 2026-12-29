//! Where a loop stands for the person reading it, worked out from its record alone: who acts
//! next, what's known of its last message's delivery, and the revision of a message waiting for
//! approval that an approval is bound to. None of it is kept: each is read from the loop as it
//! is, so nothing here can say more than the loop's events do.

use super::{Asked, Delivery, EventKind, LoopItem, LoopState};

/// Who a loop waits on next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextActor {
    /// The person: a message to approve, a loop escalated to them, or one they paused.
    You,
    /// MailCraft's AI: it writes the next message, or reads a reply.
    Ai,
    /// MailCraft itself: a message held in the Outbox goes when its hold ends.
    Outbox,
    /// The people the loop writes to: it waits for their reply.
    Them,
    /// Nobody: it's done or failed.
    Nobody,
}

/// What's known of the delivery of a loop's last message. With no report from a server, it's
/// [`DeliveryKnown::Unknown`]: a message that left the Outbox was handed to the outgoing server,
/// which says nothing of whether it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryKnown {
    /// Nothing has gone: no message yet, or its last is still held in the Outbox.
    NotSent,
    /// It went, and no report has come.
    Unknown,
    /// It went, and the outgoing server sends no delivery reports: none will come.
    NoReports,
    /// Every recipient's server said it was delivered.
    Delivered,
    /// Passed on to a server that sends no reports, for a recipient at least; no failure said.
    Relayed,
    /// A report said it's delayed for a recipient.
    Delayed,
    /// A report said it failed for a recipient.
    Failed,
}

impl DeliveryKnown {
    /// Its name, as lists give it.
    pub fn name(self) -> &'static str {
        match self {
            DeliveryKnown::NotSent => "notSent",
            DeliveryKnown::Unknown => "unknown",
            DeliveryKnown::NoReports => "noReports",
            DeliveryKnown::Delivered => "delivered",
            DeliveryKnown::Relayed => "relayed",
            DeliveryKnown::Delayed => "delayed",
            DeliveryKnown::Failed => "failed",
        }
    }

    /// Whether a report says so: anything else is the absence of one.
    pub fn evidenced(self) -> bool {
        matches!(self, DeliveryKnown::Delivered | DeliveryKnown::Relayed | DeliveryKnown::Delayed | DeliveryKnown::Failed)
    }
}

impl LoopItem {
    /// Who it waits on next.
    pub fn next_actor(&self) -> NextActor {
        if self.state.closed() {
            return NextActor::Nobody;
        }
        // Held, a message goes whether the loop is paused or not (`state::sending`).
        if matches!(self.state, LoopState::Sending { .. }) {
            return NextActor::Outbox;
        }
        if self.paused || self.state.needs_person() {
            return NextActor::You;
        }
        match self.state {
            LoopState::Drafting | LoopState::Replied if self.agent_works() => NextActor::Ai,
            // One the person tracks alone: a reply that came is theirs to answer.
            LoopState::Drafting | LoopState::Replied => NextActor::You,
            _ => NextActor::Them,
        }
    }

    /// What's known of the delivery of its last message, from the reports attached to it alone.
    pub fn delivery(&self) -> DeliveryKnown {
        let Some(last) = self.sends.last() else { return DeliveryKnown::NotSent };
        if matches!(self.state, LoopState::Sending { .. }) {
            return DeliveryKnown::NotSent;
        }
        let said = |d: fn(&Delivery) -> bool| last.recipients.iter().any(|r| d(&r.delivery));
        if said(|d| matches!(d, Delivery::Failed { .. })) {
            return DeliveryKnown::Failed;
        }
        if said(|d| matches!(d, Delivery::Delayed)) {
            return DeliveryKnown::Delayed;
        }
        if !last.recipients.is_empty() && !said(|d| matches!(d, Delivery::Unknown)) {
            return if said(|d| matches!(d, Delivery::Relayed)) { DeliveryKnown::Relayed } else { DeliveryKnown::Delivered };
        }
        if self.timeline.iter().any(|e| e.kind == EventKind::NoReports) { DeliveryKnown::NoReports } else { DeliveryKnown::Unknown }
    }
}

impl Asked {
    /// The revision of this message as proposed in tool call `call`: what an approval is bound
    /// to. It changes with anything the person would read differently (whom it goes to, blind
    /// copies too, its subject, its text, the signature under it, its files, what the checks
    /// found) and with the proposal itself, so an approval given for one revision can't be used
    /// for another.
    pub fn revision(&self, call: &str) -> String {
        let mut h = crate::hash::Fnv::new();
        let mut take = |part: &str| {
            // Each part's length first: "ab" then "c" never reads as "a" then "bc".
            h.add(&(part.len() as u64).to_le_bytes());
            h.add(part.as_bytes());
        };
        take(call);
        for list in [&self.to, &self.cc, &self.bcc, &self.files, &self.checks] {
            take(&list.len().to_string());
            list.iter().for_each(|x| take(x));
        }
        take(&self.subject);
        take(&self.body);
        take(&self.signature);
        format!("{:016x}", h.value())
    }
}
