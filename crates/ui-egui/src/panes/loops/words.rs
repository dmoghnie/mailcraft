//! What Open loops says of a loop: where it stands and what comes next, what happened to it,
//! why it's asked or needs the person, and what the delivery reports said of its mail, in the
//! window's language.

use mailcraft_engine::Session;
use mailcraft_engine::loops::reasons::{CHECKS, TEMPLATES, filled_by};
use mailcraft_engine::loops::{Delivery, DeliveryKnown, EventKind, LoopItem, LoopState, NextActor, RcptState, Release, WakeWhy};
use mailcraft_engine::model::dates::{self, Clock};

/// The people named in a line, at most; the rest are counted.
pub(super) const PEOPLE_SHOWN: usize = 3;

/// A moment as the list writes it.
pub(super) fn when(at: i64, clock: &Clock) -> String {
    crate::i18n::date(&dates::when_text(at, clock))
}

/// A moment as the list writes it, with the zone it's said in (`Fri Nov 27 10:00 (UTC+04:00)`):
/// for a time a decision turns on, which may be read later, or somewhere else.
pub(super) fn when_zoned(at: i64, clock: &Clock) -> String {
    format!("{} ({})", when(at, clock), crate::backstage::utc_text(clock.offset_at(at)))
}

/// What a card's main button does at once: queues one message, or sends nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Now {
    Queue,
    Nothing,
}

/// What approving does now, told apart from what it allows later, in one line: the message that
/// goes at once (or none), then how many more MailCraft's AI may send by itself and until when,
/// in the zone said. With every message asked (`asked_each`: the switch over all of the AI's
/// sending is on), that's what holds, whatever is chosen here.
pub(super) fn allowance(now: Now, follow_ups: u8, until: i64, asked_each: bool, clock: &Clock) -> String {
    let now = match now {
        Now::Queue => tl!("Queue 1 now"),
        Now::Nothing => tl!("Send nothing now"),
    };
    if asked_each {
        return tf!("{now} · Each later message is asked, as Ask before every message is on", now = now);
    }
    match follow_ups {
        0 => tf!("{now} · Each later message is asked", now = now),
        1 => tf!("{now} · Allow 1 more through {when}", now = now, when = when_zoned(until, clock)),
        n => tf!("{now} · Allow up to {count} more through {when}", now = now, count = n, when = when_zoned(until, clock)),
    }
}

/// What Cancel send does, said on the button: this one message, never the loop's later ones.
pub(super) fn cancel_about() -> &'static str {
    tl!("Takes this one message back out of the Outbox, so it never goes. The loop then asks you what to do; nothing else of it is paused")
}

/// What Pause does, said on the button: the loop's later work, never a message already held.
pub(super) fn pause_about() -> &'static str {
    tl!(
        "Stops MailCraft's AI working on this loop and sending for it until you resume. A message already held in the Outbox still goes unless you cancel it"
    )
}

/// Where a loop stands, in a word or two.
pub(super) fn state(s: &LoopState) -> &'static str {
    match s {
        LoopState::Drafting => tl!("Writing"),
        LoopState::AwaitingApproval { .. } => tl!("Waiting for your approval"),
        LoopState::Sending { .. } => tl!("Held in the Outbox"),
        LoopState::Sent => tl!("Message sent"),
        LoopState::Delivered => tl!("Delivered"),
        // What came is a receipt: whether a person read it, nothing here knows.
        LoopState::Read => tl!("Read receipt received"),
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
        // Pausing stops what comes later: a message held before it still goes.
        if let LoopState::Sending { until, .. } = &l.state {
            return tf!("Paused, but its held message still goes {when} unless you cancel it", when = when(*until, clock));
        }
        return tl!("Paused: nothing is sent and MailCraft's AI doesn't work on it").to_string();
    }
    match &l.state {
        LoopState::Drafting if l.agent_works() => tl!("MailCraft's AI is writing the next message").to_string(),
        LoopState::AwaitingApproval { .. } => tl!("Its message goes once you approve it").to_string(),
        LoopState::Sending { until, .. } => tf!("Goes {when} unless you cancel it", when = when(*until, clock)),
        LoopState::Replied => tl!("MailCraft's AI is reading the reply").to_string(),
        // A line of its own, so a sentence: the reasons are kept to follow a colon (`event`'s).
        LoopState::Escalated { why } => crate::i18n::heading(&reason(why)),
        LoopState::Done { summary } if !summary.trim().is_empty() => summary.clone(),
        LoopState::Failed { why } => crate::i18n::heading(&reason(why)),
        LoopState::Done { .. } => String::new(),
        _ => match l.wake {
            Some(w) if w.why == WakeWhy::NoReplyBy => tf!("Waits for a reply until {when}", when = when(w.at, clock)),
            Some(w) if w.why == WakeWhy::Retry => tf!("MailCraft's AI tries again {when}", when = when(w.at, clock)),
            Some(w) => tf!("MailCraft's AI looks at it again {when}", when = when(w.at, clock)),
            None => tl!("Waits for a reply").to_string(),
        },
    }
}

/// The first few of `people`, the rest counted.
pub(super) fn named(people: &[String]) -> String {
    let named = people.iter().take(PEOPLE_SHOWN).map(String::as_str).collect::<Vec<_>>().join(", ");
    let more = people.len().saturating_sub(PEOPLE_SHOWN);
    if more > 0 { tf!("{names} and {n} more", names = named, n = more) } else { named }
}

/// Who `l` waits on next: the person, MailCraft's AI, its held message, or the other side.
/// Nothing once it's closed.
pub(super) fn next_actor(l: &LoopItem) -> Option<String> {
    match l.next_actor() {
        NextActor::You => Some(tl!("Waiting on you").to_string()),
        NextActor::Ai => Some(tl!("Waiting on MailCraft's AI").to_string()),
        NextActor::Outbox => Some(tl!("Waiting for its held message to go").to_string()),
        NextActor::Them if l.people.is_empty() => Some(tl!("Waiting on the other side").to_string()),
        NextActor::Them => Some(tf!("Waiting on {names}", names = named(&l.people))),
        NextActor::Nobody => None,
    }
}

/// What's known of the delivery of `l`'s last message, where no report settles it: said to be
/// unknown, never taken as arrived. Nothing while nothing has gone, or where a report says (the
/// loop's state and its last report say that).
pub(super) fn delivery(l: &LoopItem) -> Option<&'static str> {
    match l.delivery() {
        DeliveryKnown::Unknown => Some(tl!("Delivery unknown: no report yet")),
        DeliveryKnown::NoReports => Some(tl!("Delivery unknown: the server sends no delivery reports")),
        DeliveryKnown::Relayed => Some(tl!("Passed on: no report comes")),
        DeliveryKnown::NotSent | DeliveryKnown::Delivered | DeliveryKnown::Delayed | DeliveryKnown::Failed => None,
    }
}

/// When a message approved now would leave the Outbox, said before the click: after its hold,
/// or later where a reminder waits for the person's work hours.
pub(super) fn release(r: Release, clock: &Clock) -> String {
    if r.work_hours {
        return tf!("Held in the Outbox until {when}: a reminder waits for your work hours", when = when(r.at, clock));
    }
    tf!("Held in the Outbox until {when}, then sent unless you cancel it", when = when(r.at, clock))
}

/// What's left of what the person approved `l` to send without asking.
pub(super) fn approval_left(s: &Session, l: &LoopItem) -> Option<String> {
    let a = l.approval.as_ref().filter(|_| !l.state.closed())?;
    if a.spent(s.clock.now) {
        return Some(tl!("Its approval is used up: its next message is asked").to_string());
    }
    Some(tf!("Follow-ups left without asking: {count}, until {when}", count = a.sends_left, when = when(a.expires_at, &s.clock)))
}

/// Whether the work on a loop goes on with MailCraft closed, as this copy has work in the
/// background (`at`: on, off, turned off in the system's own settings; none: not offered here).
/// Nothing while the system is still being asked.
pub(crate) fn background(at: Option<crate::AtSignIn>) -> Option<&'static str> {
    match at {
        Some(crate::AtSignIn::On) => Some(tl!("Goes on with MailCraft closed: it checks mail and works on this in the background")),
        Some(crate::AtSignIn::Off | crate::AtSignIn::NotAllowed) => {
            Some(tl!("Needs MailCraft open: work in the background is turned off, under File › Options › General"))
        }
        Some(crate::AtSignIn::Checking) => None,
        None => Some(tl!("Needs MailCraft open: nothing is checked or sent while it's closed")),
    }
}

/// A loop's reason in the window's language: MailCraft's own words translated, those naming
/// people, numbers or another reason by their template (another reason in it translated too,
/// each check of the checks before sending); a server's or the model's words as they came.
pub(crate) fn reason(text: &str) -> String {
    let Some((template, values)) = TEMPLATES.iter().find_map(|t| filled_by(t, text).map(|v| (*t, v))) else {
        return crate::i18n::error(text);
    };
    let values: Vec<(&str, String)> = values
        .into_iter()
        .map(|(name, value)| {
            let shown = match name {
                "why" => reason(value),
                "found" if template == CHECKS => value.split("; ").map(reason).collect::<Vec<_>>().join("; "),
                _ => value.to_string(),
            };
            (name, shown)
        })
        .collect();
    let args: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
    crate::i18n::tfmt(template, &args)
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
        EventKind::Read => tl!("Read receipt received"),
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
        Delivery::Unknown => tl!("Delivery unknown: no report yet").to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, set_current};
    use mailcraft_engine::loops::Why;
    use mailcraft_engine::loops::reasons::{STRANGER, WAKES_FAILED, fill};

    /// A loop's reasons naming people, numbers or another reason are said in the window's
    /// language, what they name kept (they came out in English); words not MailCraft's stay as
    /// they came.
    #[test]
    fn a_loops_reasons_are_said_in_the_windows_language() {
        set_current(Lang::from_code("de").unwrap_or(Lang::EN));
        let new = Why::NewRecipients(vec!["boss@client.example".into()]).said();
        assert_eq!(reason(&new), "sie geht an nicht genehmigte Personen: boss@client.example");
        let failed = fill(WAKES_FAILED, &[("n", "3"), ("why", STRANGER)]);
        assert_eq!(reason(&failed), "3 Weckversuche hintereinander gescheitert: jemand anderes hat geschrieben");
        let checks = Why::Checks(vec!["dana@c1ient.example looks like client.example but isn't it".into(), "the server said no".into()]).said();
        assert_eq!(
            reason(&checks),
            "die Prüfungen vor dem Senden fanden: dana@c1ient.example sieht aus wie client.example, ist es aber nicht; the server said no"
        );
        assert_eq!(reason(&Why::RecipientDaily("dana@client.example".into()).said()), "heute zu viele Nachrichten an dana@client.example gesendet");
        assert_eq!(reason("550 mailbox unavailable"), "550 mailbox unavailable");
        set_current(Lang::EN);
        assert_eq!(reason(&new), new);
    }

    /// When a message would leave the Outbox is said before the click: after its hold, and
    /// where work hours move a reminder on, that they do. Delivery with no report is said to be
    /// unknown; one a report settles isn't said twice.
    #[test]
    fn a_release_time_and_an_unknown_delivery_are_said_plainly() {
        use mailcraft_engine::loops::{CreatedBy, LoopItem, LoopSend, RcptState};
        let clock = Clock::new(1_780_000_000, 0);
        let at = clock.now + 300;
        let held = release(Release { at, work_hours: false }, &clock);
        assert_eq!(held, format!("Held in the Outbox until {}, then sent unless you cancel it", when(at, &clock)));
        let moved = release(Release { at, work_hours: true }, &clock);
        assert_eq!(moved, format!("Held in the Outbox until {}: a reminder waits for your work hours", when(at, &clock)));
        let new = LoopItem::new("l1".into(), "Get the proof approved", "sample", "me@sample.example", CreatedBy::Person, clock.now);
        assert_eq!(delivery(&new), None, "nothing sent: nothing to say");
        let rcpt = |delivery| RcptState { addr: "dana@client.example".into(), delivery, ..RcptState::default() };
        let sent = |d| LoopItem { state: LoopState::Sent, sends: vec![LoopSend { recipients: vec![rcpt(d)], ..LoopSend::default() }], ..new.clone() };
        assert_eq!(delivery(&sent(Delivery::Unknown)), Some("Delivery unknown: no report yet"));
        assert_eq!(delivery(&sent(Delivery::Delivered)), None, "its state and its report say so");
        assert_eq!(recipient(&rcpt(Delivery::Unknown), &clock), "Delivery unknown: no report yet");
        assert_eq!(next_actor(&sent(Delivery::Unknown)).as_deref(), Some("Waiting on the other side"));
        let with = LoopItem { people: vec!["dana@client.example".into()], ..sent(Delivery::Unknown) };
        assert_eq!(next_actor(&with).as_deref(), Some("Waiting on dana@client.example"));
        assert_eq!(background(None), Some("Needs MailCraft open: nothing is checked or sent while it's closed"));
        assert!(background(Some(crate::AtSignIn::On)).is_some_and(|said| said.starts_with("Goes on with MailCraft closed")));
        assert_eq!(background(Some(crate::AtSignIn::Checking)), None, "not said while the system is still asked");
    }

    /// One line tells what approving does now from what it allows later (fork issue 186): the
    /// message queued, or none; how many more and until when, in its zone; that each is asked
    /// with none allowed, or while the switch over all of the AI's sending is on, whatever was
    /// chosen. A paused loop with a message held says the message still goes.
    #[test]
    fn what_goes_now_is_told_from_what_is_allowed_later() {
        use mailcraft_engine::loops::{CreatedBy, LoopItem};
        let clock = Clock::new(1_780_000_000, 4 * 3_600);
        let until = clock.now + 14 * 86_400;
        let ends = format!("{} (UTC+04:00)", when(until, &clock));
        assert_eq!(when_zoned(until, &clock), ends);
        assert_eq!(when_zoned(until, &Clock::new(clock.now, 0)), format!("{} (UTC)", when(until, &Clock::new(clock.now, 0))));
        assert_eq!(allowance(Now::Queue, 2, until, false, &clock), format!("Queue 1 now · Allow up to 2 more through {ends}"));
        assert_eq!(allowance(Now::Queue, 1, until, false, &clock), format!("Queue 1 now · Allow 1 more through {ends}"));
        assert_eq!(allowance(Now::Queue, 0, until, false, &clock), "Queue 1 now · Each later message is asked");
        assert_eq!(allowance(Now::Nothing, 3, until, false, &clock), format!("Send nothing now · Allow up to 3 more through {ends}"));
        let asked_each = allowance(Now::Queue, 3, until, true, &clock);
        assert_eq!(asked_each, "Queue 1 now · Each later message is asked, as Ask before every message is on");
        // Cancelling a held message and pausing the loop are different things, and say so.
        assert!(cancel_about().contains("this one message") && pause_about().contains("still goes unless you cancel it"));
        let new = LoopItem::new("l1".into(), "Get the proof approved", "sample", "me@sample.example", CreatedBy::Chat { id: "c1".into() }, clock.now);
        let held = LoopItem { paused: true, state: LoopState::Sending { outbox: Some(1), until: clock.now + 300 }, ..new.clone() };
        let goes = when(clock.now + 300, &clock);
        assert_eq!(next_step(&held, &clock), format!("Paused, but its held message still goes {goes} unless you cancel it"));
        let waiting = LoopItem { paused: true, state: LoopState::Waiting, ..new };
        assert_eq!(next_step(&waiting, &clock), "Paused: nothing is sent and MailCraft's AI doesn't work on it");
    }

    /// Why a loop needs the person, or failed, is a line of its own on its card: it starts as a
    /// sentence does, in English and in German (it read "no reply by the deadline").
    #[test]
    fn a_loops_reason_on_its_own_line_starts_with_a_capital() {
        use mailcraft_engine::loops::reasons::NO_REPLY_BY;
        use mailcraft_engine::loops::{CreatedBy, LoopItem};
        let clock = Clock::new(1_780_000_000, 0);
        let new = LoopItem::new("l1".into(), "Get the proof approved", "sample", "me@sample.example", CreatedBy::Person, clock.now);
        let escalated = LoopItem { state: LoopState::Escalated { why: NO_REPLY_BY.into() }, ..new.clone() };
        let failed = LoopItem { state: LoopState::Failed { why: STRANGER.into() }, ..new };
        assert_eq!(next_step(&escalated, &clock), "No reply by the deadline");
        assert_eq!(next_step(&failed, &clock), "Someone else wrote");
        set_current(Lang::from_code("de").unwrap_or(Lang::EN));
        assert_eq!(next_step(&escalated, &clock), "Keine Antwort bis zur Frist");
        set_current(Lang::EN);
    }
}
