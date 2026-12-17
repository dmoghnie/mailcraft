//! Reports about messages MailCraft sent, as servers and mail apps send them back in a
//! `multipart/report` (RFC 6522): delivery status notifications (RFC 3464, a bounce or a
//! delivery receipt) and message disposition notifications (RFC 8098, a read receipt), each also
//! in RFC 6533's form for addresses outside ASCII.
//!
//! Anyone can send a message that looks like one, so what's read here is a claim about a
//! message, for a status, never more. It's hostile input: each part is read up to
//! [`PART_MAX`] bytes, each field up to [`FIELD_MAX`] characters, and at most
//! [`RECIPIENTS_MAX`] recipients; nothing is sized by what the report says of itself.

use std::borrow::Cow;

use mail_parser::{MessageParser, MessagePart, PartKind};
use mailcraft_model::thread::norm_id;
use serde::{Deserialize, Serialize};

use crate::header::{header_end, header_field};
use crate::parts::contents;

#[cfg(test)]
mod tests;

/// The most of a report's status part, and of its returned header, read (bytes).
pub const PART_MAX: usize = 64 * 1024;
/// The most characters of one field kept.
pub const FIELD_MAX: usize = 1000;
/// The most recipients of one delivery report read.
pub const RECIPIENTS_MAX: usize = 100;
/// The most groups of fields a status part is read for ([`groups`]).
const GROUPS_MAX: usize = RECIPIENTS_MAX + 2;
/// How deep a `multipart/report` is looked for under the message's own parts (a report sent on
/// inside a `multipart/mixed`, RFC 6522 §3): never into an attached message.
const DEPTH_MAX: usize = 3;
/// The most parts looked at on the way to it.
const PARTS_MAX: usize = 64;

/// What a report says of the message it's about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Report {
    /// A delivery status notification (RFC 3464).
    Delivery(DeliveryReport),
    /// A message disposition notification (RFC 8098).
    Disposition(DispositionReport),
}

/// A delivery status notification: what became of a message on its way to each recipient.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryReport {
    /// The `ENVID` the message was sent with (`Original-Envelope-Id`, its xtext undone); empty
    /// when it says none.
    pub envelope_id: String,
    /// The server that reported (`Reporting-MTA`), its name without its type.
    pub reporting_mta: String,
    /// The reported message's `Message-ID`, without its brackets, from the header it returned
    /// (`text/rfc822-headers`, or the message itself); empty when it returned none.
    pub original_message_id: String,
    /// What became of it for each recipient, in the report's order.
    pub recipients: Vec<RecipientStatus>,
}

/// One recipient's part of a [`DeliveryReport`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipientStatus {
    /// The address the message was sent to (`Original-Recipient`, the `ORCPT` given), when said.
    pub original: String,
    /// The address the report is for (`Final-Recipient`).
    pub recipient: String,
    pub action: DeliveryAction,
    /// The status code (RFC 3463: `5.1.1`), empty when it isn't one.
    pub status: String,
    /// What the server that turned it away said (`Diagnostic-Code`), without its type.
    pub diagnostic: String,
}

/// What happened to a message for one recipient (RFC 3464 §2.3.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryAction {
    /// It couldn't be delivered, and won't be.
    Failed,
    /// It hasn't been delivered yet; the server keeps trying.
    Delayed,
    /// It was delivered to the recipient's mailbox.
    Delivered,
    /// It went on to a server that sends no such reports: whether it arrived isn't known.
    Relayed,
    /// It was delivered to a list or an alias, which sent it on to others.
    Expanded,
    /// Not said, or not one of these.
    #[default]
    Unknown,
}

/// A message disposition notification: what a recipient's mail app did with the message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DispositionReport {
    /// The reported message's `Message-ID` (`Original-Message-ID`, else the returned header's),
    /// without its brackets; empty when it says none.
    pub original_message_id: String,
    /// Whose mail app reported (`Final-Recipient`).
    pub recipient: String,
    /// The address the message was sent to (`Original-Recipient`), when said.
    pub original: String,
    pub disposition: Disposition,
    /// Done by the mail app on its own (`automatic-action`), not by the recipient.
    pub automatic: bool,
    /// The report was sent without the recipient being asked (`MDN-sent-automatically`).
    pub sent_automatically: bool,
}

/// What was done with the message (RFC 8098 §3.2.6.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Disposition {
    /// Shown to the recipient: a read receipt.
    Displayed,
    /// Deleted without being shown.
    Deleted,
    /// Sent on (printed, faxed, forwarded) without being shown.
    Dispatched,
    /// Dealt with in another way without being shown.
    Processed,
    /// Not said, or not one of these.
    #[default]
    Other,
}

/// The report `raw` (a whole message's source) is, when it's a delivery or disposition report:
/// its `multipart/report`'s status part read, and the reported message's `Message-ID` from what
/// it returned. `None` for any other message.
pub fn report_of(raw: &[u8]) -> Option<Report> {
    let m = MessageParser::default().parse(raw)?;
    let report = report_part(m.root_part(), 0, &mut 0)?;
    let mut status = None;
    let mut returned = String::new();
    for p in report.children().take(PARTS_MAX) {
        let Some(kind) = part_type(&p) else { continue };
        match kind.as_str() {
            "message/delivery-status" | "message/global-delivery-status" if status.is_none() => status = Some((true, text_of(&p))),
            "message/disposition-notification" | "message/global-disposition-notification" if status.is_none() => {
                status = Some((false, text_of(&p)));
            }
            "text/rfc822-headers" | "message/global-headers" | "message/rfc822" | "message/global" if returned.is_empty() => {
                returned = returned_message_id(&p);
            }
            _ => {}
        }
    }
    let (delivery, text) = status?;
    Some(if delivery { Report::Delivery(delivery_report(&text, returned)) } else { Report::Disposition(disposition_report(&text, returned)) })
}

/// The `multipart/report` part at or under `p`, by the message's own multiparts alone.
fn report_part<'m>(p: MessagePart<'m>, depth: usize, seen: &mut usize) -> Option<MessagePart<'m>> {
    *seen += 1;
    if *seen > PARTS_MAX || !matches!(p.kind(), PartKind::Multipart) {
        return None;
    }
    if p.is_content_type("multipart", "report") {
        return Some(p);
    }
    if depth >= DEPTH_MAX {
        return None;
    }
    p.children().take(PARTS_MAX).find_map(|c| report_part(c, depth + 1, seen))
}

/// A part's type and subtype, lower case.
fn part_type(p: &MessagePart<'_>) -> Option<String> {
    let c = p.content_type()?;
    Some(format!("{}/{}", c.ctype(), c.subtype().unwrap_or_default()).to_ascii_lowercase())
}

/// A part's text, its transfer encoding undone, up to [`PART_MAX`] bytes (UTF-8 for RFC 6533's
/// parts; anything else that isn't is replaced).
fn text_of(p: &MessagePart<'_>) -> String {
    let bytes = contents(*p);
    String::from_utf8_lossy(bytes.get(..PART_MAX).unwrap_or(&bytes)).into_owned()
}

/// The `Message-ID` of the message a report returned: a header block alone, or the message.
fn returned_message_id(p: &MessagePart<'_>) -> String {
    if let PartKind::Message(nested) = p.kind() {
        return nested.message_id().map(capped_id).unwrap_or_default();
    }
    let bytes: Cow<'_, [u8]> = contents(*p);
    let bytes = bytes.get(..PART_MAX).unwrap_or(&bytes);
    let head = bytes.get(..header_end(bytes).map_or(bytes.len(), |blank| blank.start)).unwrap_or(bytes);
    header_field(head, "message-id").map(|id| capped_id(&id)).unwrap_or_default()
}

/// A `Message-ID` as kept: its brackets off, at most [`FIELD_MAX`] characters.
fn capped_id(id: &str) -> String {
    capped(&norm_id(id))
}

/// `text` up to [`FIELD_MAX`] characters.
fn capped(text: &str) -> String {
    text.chars().take(FIELD_MAX).collect()
}

/// A delivery status part read: its per-message fields and each recipient's.
fn delivery_report(text: &str, returned: String) -> DeliveryReport {
    let mut report = DeliveryReport { original_message_id: returned, ..Default::default() };
    for group in groups(text) {
        let recipient_group = group.iter().any(|(name, _)| matches!(name.as_str(), "final-recipient" | "original-recipient" | "action"));
        if !recipient_group {
            for (name, value) in group {
                match name.as_str() {
                    "original-envelope-id" if report.envelope_id.is_empty() => report.envelope_id = xtext_decode(value.trim()),
                    "reporting-mta" if report.reporting_mta.is_empty() => report.reporting_mta = typed_value(&without_comments(&value)),
                    _ => {}
                }
            }
            continue;
        }
        if report.recipients.len() >= RECIPIENTS_MAX {
            break;
        }
        report.recipients.push(recipient_status(group));
    }
    report
}

/// One recipient's fields read.
fn recipient_status(group: Vec<(String, String)>) -> RecipientStatus {
    let mut r = RecipientStatus::default();
    for (name, value) in group {
        match name.as_str() {
            "original-recipient" if r.original.is_empty() => r.original = address(&value),
            "final-recipient" if r.recipient.is_empty() => r.recipient = address(&value),
            "action" => r.action = action(&value),
            "status" if r.status.is_empty() => r.status = status_code(&value),
            "diagnostic-code" if r.diagnostic.is_empty() => r.diagnostic = typed_value(&value),
            _ => {}
        }
    }
    r
}

/// A disposition notification part read (its one group of fields; any after it are passed over).
fn disposition_report(text: &str, returned: String) -> DispositionReport {
    let mut report = DispositionReport::default();
    for (name, value) in groups(text).into_iter().next().unwrap_or_default() {
        match name.as_str() {
            "original-message-id" if report.original_message_id.is_empty() => report.original_message_id = capped_id(&value),
            "final-recipient" if report.recipient.is_empty() => report.recipient = address(&value),
            "original-recipient" if report.original.is_empty() => report.original = address(&value),
            "disposition" => {
                let (modes, kind) = value.split_once(';').unwrap_or(("", &value));
                let mut modes = modes.split('/').map(|m| m.trim().to_ascii_lowercase());
                report.automatic = modes.next().is_some_and(|m| m == "automatic-action");
                report.sent_automatically = modes.next().is_some_and(|m| m == "mdn-sent-automatically");
                report.disposition = disposition(kind);
            }
            _ => {}
        }
    }
    if report.original_message_id.is_empty() {
        report.original_message_id = returned;
    }
    report
}

/// A status part's groups of fields (RFC 3464 §2.1: the per-message fields, then each
/// recipient's, a blank line between), each field's name in lower case and its value unfolded
/// and capped. Lines that aren't fields are passed over. Reading stops after [`GROUPS_MAX`]
/// groups: the per-message one, [`RECIPIENTS_MAX`] recipients' and one more.
fn groups(text: &str) -> Vec<Vec<(String, String)>> {
    let mut out: Vec<Vec<(String, String)>> = Vec::new();
    let mut group: Vec<(String, String)> = Vec::new();
    for line in text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
        if line.trim().is_empty() {
            if !group.is_empty() {
                out.push(std::mem::take(&mut group));
                if out.len() >= GROUPS_MAX {
                    return out;
                }
            }
            continue;
        }
        if line.starts_with([' ', '\t']) {
            // A folded line goes on the field before it.
            if let Some((_, value)) = group.last_mut() {
                let room = FIELD_MAX.saturating_sub(value.chars().count());
                if room > 1 {
                    value.push(' ');
                    value.extend(line.trim().chars().take(room - 1));
                }
            }
            continue;
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        let name = name.trim();
        if name.is_empty() || name.len() > 64 || !name.bytes().all(|b| b.is_ascii_graphic()) {
            continue;
        }
        group.push((name.to_ascii_lowercase(), capped(value.trim())));
    }
    if !group.is_empty() {
        out.push(group);
    }
    out
}

/// A field's value after its type (`dns; mx.example` → `mx.example`, `smtp; 550 …` → `550 …`);
/// the whole of one without a type.
fn typed_value(value: &str) -> String {
    value.split_once(';').map_or(value, |(_, v)| v).trim().to_string()
}

/// An address field's address (`rfc822; ana@example.org`): without its type and any brackets,
/// RFC 6533's `\x{…}` escapes undone in a `utf-8` one.
fn address(value: &str) -> String {
    let value = without_comments(value);
    let (kind, addr) = value.split_once(';').unwrap_or(("rfc822", &value));
    let addr = addr.trim().trim_start_matches('<').trim_end_matches('>').trim();
    if kind.trim().eq_ignore_ascii_case("utf-8") { unescape_utf8(addr) } else { addr.to_string() }
}

/// `value` without its comments: text in parentheses, which a report's fields may carry
/// (RFC 3464 §2.1.1, as RFC 5322's: nested, a backslash escaping the next character), and isn't
/// part of what the field says (`rfc822; ana@example.org (Ana)` is `ana@example.org`). A
/// quoted string's parentheses are its own.
fn without_comments(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for c in value.chars() {
        if escaped {
            escaped = false;
            if depth == 0 {
                out.push(c);
            }
            continue;
        }
        match c {
            '\\' if depth > 0 || quoted => escaped = true,
            '"' if depth == 0 => quoted = !quoted,
            '(' if !quoted => {
                depth = depth.saturating_add(1);
                continue;
            }
            ')' if depth > 0 => {
                depth -= 1;
                continue;
            }
            _ => {}
        }
        if depth == 0 {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// RFC 6533's `utf-8-addr-xtext` read: `\x{E9}` is `é`; an escape that isn't one stays as it is.
fn unescape_utf8(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\\x{") {
        out.push_str(rest.get(..at).unwrap_or_default());
        let after = rest.get(at + 3..).unwrap_or_default();
        let char_of = |hex: &str| (1..=6).contains(&hex.len()).then(|| u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)).flatten();
        match after.split_once('}').and_then(|(hex, tail)| Some((char_of(hex)?, tail))) {
            Some((c, tail)) => {
                out.push(c);
                rest = tail;
            }
            None => {
                out.push_str("\\x{");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// RFC 3461's xtext undone: `+2B` is `+`. A `+` not followed by two hex digits stays as it is,
/// so a value a server already decoded reads the same (MailCraft's own never hold a `+`).
pub fn xtext_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |at: usize| bytes.get(at).and_then(|h| char::from(*h).to_digit(16));
        match (b, hex(i + 1), hex(i + 2)) {
            (b'+', Some(hi), Some(lo)) => {
                out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An `Action` field's action (a comment after it passed over).
fn action(value: &str) -> DeliveryAction {
    match first_word(value).as_str() {
        "failed" => DeliveryAction::Failed,
        "delayed" => DeliveryAction::Delayed,
        "delivered" => DeliveryAction::Delivered,
        "relayed" => DeliveryAction::Relayed,
        "expanded" => DeliveryAction::Expanded,
        _ => DeliveryAction::Unknown,
    }
}

/// A `Disposition` field's disposition type, a modifier after it (RFC 2298's `/error`) passed
/// over.
fn disposition(value: &str) -> Disposition {
    match first_word(value).as_str() {
        "displayed" => Disposition::Displayed,
        "deleted" => Disposition::Deleted,
        "dispatched" => Disposition::Dispatched,
        "processed" => Disposition::Processed,
        _ => Disposition::Other,
    }
}

/// The first word of a value, lower case: up to a space, a `/`, a `;` or a comment.
fn first_word(value: &str) -> String {
    value.trim().split([' ', '\t', '/', ';', '(']).next().unwrap_or_default().to_ascii_lowercase()
}

/// A `Status` field's code (RFC 3463: class `2`, `4` or `5`, then two numbers of one to three
/// digits), empty when it isn't one.
fn status_code(value: &str) -> String {
    let code = value.trim().split([' ', '\t', '(']).next().unwrap_or_default();
    let mut parts = code.split('.');
    let class = parts.next().is_some_and(|c| matches!(c, "2" | "4" | "5"));
    let number = |p: Option<&str>| p.is_some_and(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    let valid = class && number(parts.next()) && number(parts.next()) && parts.next().is_none();
    if valid { code.to_string() } else { String::new() }
}
