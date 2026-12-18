//! What Open loops says of a loop: where it stands and what comes next, what happened to it,
//! why it's asked or needs the person, and what the delivery reports said of its mail, in the
//! window's language.

use mailcraft_engine::loops::reasons::{CHECKS, TEMPLATES, filled_by};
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
