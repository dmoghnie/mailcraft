//! What a loop says to the person in MailCraft's own words: why a message of it is asked, why it
//! needs them, why it failed. They're kept in the loop as English text (its state, its timeline,
//! the message waiting for approval), so the window translates them by these words: those fixed
//! ([`FIXED`]) as they are, those naming people, numbers or another reason ([`TEMPLATES`]) by
//! their template, each `{name}` filled with what it names. Words a loop has from elsewhere (a
//! server's reply, the model's own) aren't MailCraft's: they show as they came.

/// The send was cancelled while it was held.
pub const SEND_CANCELLED: &str = "send cancelled";
/// Someone the loop doesn't wait on wrote in its conversation.
pub const STRANGER: &str = "someone else wrote";
/// A loop the person tracks alone: nobody replied by its deadline.
pub const NO_REPLY_BY: &str = "no reply by the deadline";
/// A loop the person tracks alone: the date it waited for came.
pub const DATE_CAME: &str = "its date came";

/// A delivery report said its message wasn't delivered: `{why}`, the recipients and what the
/// report said of each.
pub const NOT_DELIVERED: &str = "not delivered: {why}";
/// The agent couldn't be woken `{n}` times in a row, the last for `{why}`.
pub const WAKES_FAILED: &str = "{n} wakes failed in a row: {why}";
/// The message goes to people not approved: `{people}`, between commas.
pub const NEW_RECIPIENTS: &str = "it goes to people not approved: {people}";
/// The checks before sending found `{found}`: each a check's words, between semicolons.
pub const CHECKS: &str = "the checks before sending found: {found}";
/// Too many sent to `{to}` today.
pub const RECIPIENT_DAILY: &str = "too many sent to {to} today";
/// A check: a recipient's address looks like one the person deals with but isn't it.
pub const CHECK_LOOKALIKE: &str = "{address} looks like {like} but isn't it";
/// A check: everyone sees everyone else's address.
pub const CHECK_EXPOSED: &str = "{count} people who may not know each other see each other's addresses";
/// A check: the text says something is attached, but nothing is.
pub const CHECK_NO_ATTACHMENT: &str = "it says \u{201c}{word}\u{201d} but nothing is attached";

/// The reasons that name something, by their template.
pub const TEMPLATES: [&str; 8] =
    [NOT_DELIVERED, WAKES_FAILED, NEW_RECIPIENTS, CHECKS, RECIPIENT_DAILY, CHECK_LOOKALIKE, CHECK_EXPOSED, CHECK_NO_ATTACHMENT];

/// The reasons of this crate that are always the same words (the engine adds its own).
pub fn fixed() -> Vec<String> {
    use super::{Over, WITHDRAWN, Why};
    let why = [
        Why::Closed,
        Why::Busy,
        Why::NoApproval,
        Why::LoopPaused,
        Why::SendingPaused,
        Why::OtherAccount,
        Why::OtherFrom,
        Why::Expired,
        Why::CountUsed,
        Why::OtherThread,
        Why::NoRecipients,
        Why::Bcc,
        Why::Attachments,
        Why::ReadOutsideThread,
        Why::AccountHourly,
        Why::AccountDaily,
    ];
    let mine = [SEND_CANCELLED, STRANGER, NO_REPLY_BY, DATE_CAME, WITHDRAWN].map(str::to_string);
    why.iter().map(Why::said).chain(mine).chain([Over::Loop.said(), Over::All.said()]).collect()
}

/// `template` with each `{name}` of `values` filled in.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(template.to_string(), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
}

/// A template's pieces in order: words (`false`) and the names of what fills it (`true`).
fn pieces(template: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest.get(open..).and_then(|r| r.find('}')).map(|c| c.saturating_add(open)) else { break };
        out.push((false, rest.get(..open).unwrap_or_default()));
        out.push((true, rest.get(open.saturating_add(1)..close).unwrap_or_default()));
        rest = rest.get(close.saturating_add(1)..).unwrap_or_default();
    }
    out.push((false, rest));
    out
}

/// What fills each `{name}` of `template` to make `text`, by name; none when `text` isn't that
/// template filled in (each name filled with something).
pub fn filled_by<'a>(template: &'a str, text: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let pieces = pieces(template);
    let mut at = text;
    let mut out = Vec::new();
    for (i, (named, piece)) in pieces.iter().enumerate() {
        if !named {
            at = at.strip_prefix(piece)?;
            continue;
        }
        // What follows: up to the next words, or to the end when there are none.
        let next = pieces.get(i.saturating_add(1)).map(|p| p.1).unwrap_or_default();
        let end = if next.is_empty() { at.len() } else { at.find(next)? };
        let value = at.get(..end).filter(|v| !v.is_empty())?;
        out.push((*piece, value));
        at = at.get(end..)?;
    }
    at.is_empty().then_some(out)
}
