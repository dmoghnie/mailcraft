//! MCP resources (design G, section 3): what an agent can read by URI as well as by tool. Two are
//! fixed, `mailcraft://accounts` and `mailcraft://mail/arrivals` (the keys of the mail come into an
//! Inbox since this connection last read it); the others are made from templates naming a
//! message, its conversation, one of its files, or a proposal. A key goes in a URI
//! percent-encoded, and is decoded with checks: a URI that isn't one of these, or doesn't decode
//! cleanly, names no resource. Each read is the tool's own call through [`MailTools::run`], so
//! what agents may read, the record of what they read, and whether the window or the data folder
//! answers are exactly the tools'.

use std::fmt::Write as _;

use super::*;
use craft_mcp_server::Contents;

const SCHEME: &str = "mailcraft://";
pub(super) const ACCOUNTS: &str = "mailcraft://accounts";
pub(super) const ARRIVALS: &str = "mailcraft://mail/arrivals";
/// The longest URI read: longer names nothing.
const URI_MOST: usize = 4096;
/// The most characters of a key or id decoded from a URI.
pub(super) const KEY_MOST: usize = 1024;
/// The longest proposal id (as the proposal tools take them).
const PROPOSAL_MOST: usize = 40;
const JSON: &str = "application/json";

/// The fixed resources, as `resources/list` gives them.
pub(super) fn list() -> Vec<Value> {
    vec![
        json!({"uri": ACCOUNTS, "name": "accounts", "title": "Accounts",
            "description": "The accounts AI agents read, and their folders, as list_accounts gives them.", "mimeType": JSON}),
        json!({"uri": ARRIVALS, "name": "arrivals", "title": "New mail",
            "description": "The keys of the messages that came into an Inbox since this connection last read this (the first read gives none, only where it stands): read each with read_message. Only while MailCraft or its background agent runs; `reset` says some may be missing.",
            "mimeType": JSON}),
    ]
}

/// The resource templates, as `resources/templates/list` gives them.
pub(super) fn templates() -> Vec<Value> {
    let template = |uri: &str, name: &str, title: &str, description: &str| json!({"uriTemplate": uri, "name": name, "title": title, "description": description, "mimeType": JSON});
    vec![
        template("mailcraft://message/{key}", "message", "A message", "One message, as read_message gives it. The key percent-encoded."),
        template("mailcraft://thread/{key}", "thread", "A conversation", "The conversation a message is in, as read_thread gives it."),
        json!({"uriTemplate": "mailcraft://attachment/{key}/{index}", "name": "attachment", "title": "A message's file",
            "description": "A file attached to a message, by its index in read_message's list: its text as read_attachment gives it, or a picture as the picture itself."}),
        template("mailcraft://proposal/{id}", "proposal", "A proposal", "A proposal propose_command made, as get_proposal gives it."),
    ]
}

/// What a URI names.
#[derive(Debug, PartialEq, Eq)]
enum Named {
    Accounts,
    Arrivals,
    Message(String),
    Thread(String),
    Attachment(String, u64),
    Proposal(String),
}

/// What `uri` names, when it's one of the resources'.
fn named(uri: &str) -> Option<Named> {
    if uri.len() > URI_MOST {
        return None;
    }
    let rest = uri.strip_prefix(SCHEME)?;
    match rest {
        "accounts" => return Some(Named::Accounts),
        "mail/arrivals" => return Some(Named::Arrivals),
        _ => {}
    }
    let (kind, rest) = rest.split_once('/')?;
    match kind {
        "message" => Some(Named::Message(decoded(rest)?)),
        "thread" => Some(Named::Thread(decoded(rest)?)),
        "attachment" => {
            let (key, index) = rest.split_once('/')?;
            let digits = !index.is_empty() && index.len() <= 9 && index.bytes().all(|b| b.is_ascii_digit());
            Some(Named::Attachment(decoded(key)?, if digits { index.parse().ok()? } else { return None }))
        }
        "proposal" => {
            let id = decoded(rest)?;
            let fits = id.len() <= PROPOSAL_MOST && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            fits.then_some(Named::Proposal(id))
        }
        _ => None,
    }
}

/// The id of the proposal `uri` names, when it names one.
pub(super) fn proposal_named(uri: &str) -> Option<String> {
    match named(uri)? {
        Named::Proposal(id) => Some(id),
        _ => None,
    }
}

/// `text` percent-decoded (RFC 3986): `None` when it's empty, an escape is broken, a character
/// that ends a path segment or a URI (`/`, `?`, `#`) or a space is in it as it is, its bytes
/// aren't UTF-8, it holds a control character, or it's longer than [`KEY_MOST`] characters.
pub(super) fn decoded(text: &str) -> Option<String> {
    if text.is_empty() || text.len() > KEY_MOST.saturating_mul(12) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else if matches!(b, b'/' | b'?' | b'#' | b' ') || b.is_ascii_control() {
            return None;
        } else {
            out.push(b);
            i += 1;
        }
    }
    let text = String::from_utf8(out).ok()?;
    (!text.chars().any(char::is_control) && text.chars().count() <= KEY_MOST).then_some(text)
}

/// `text` percent-encoded for a URI's path segment: all but RFC 3986's unreserved characters.
pub(super) fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// A file's answer as a resource's contents: a picture as its bytes, of its type; else the
/// answer as JSON.
fn attachment(mut v: Value) -> Result<Contents, String> {
    let Some(picture) = v.as_object_mut().and_then(|o| o.remove("picture")) else { return Ok(Contents::json(&v)) };
    let mime_type = picture["mimeType"].as_str().ok_or("the picture's type wasn't said")?.to_string();
    let data = mailcraft_engine::mime::decode_base64(picture["data"].as_str().unwrap_or_default()).ok_or("the picture couldn't be read")?;
    Ok(Contents::Blob { mime_type, data })
}

impl MailTools {
    /// The contents of resource `uri`: `None` when it names none.
    pub(super) fn resource(&mut self, uri: &str) -> Option<Result<Contents, String>> {
        let as_json = |read: Result<Value, String>| read.map(|v| Contents::json(&v));
        Some(match named(uri)? {
            Named::Accounts => as_json(self.run("list_accounts", &json!({}))),
            Named::Arrivals => self.arrivals_read(),
            Named::Message(key) => as_json(self.run("read_message", &json!({"key": key}))),
            Named::Thread(key) => as_json(self.run("read_thread", &json!({"key": key}))),
            Named::Attachment(key, index) => self.run("read_attachment", &json!({"key": key, "index": index})).and_then(attachment),
            Named::Proposal(id) => as_json(self.run(proposals::GET, &json!({"proposal": id}))),
        })
    }

    /// `mailcraft://mail/arrivals`: the mail come into an Inbox since this connection last read
    /// it, from where that read left off; the first read gives where it stands. A cursor of a
    /// MailCraft since closed is caught up by what the Inboxes hold that came since that read.
    fn arrivals_read(&mut self) -> Result<Contents, String> {
        let read_to = notify::lock(&self.watch).read_to.clone();
        let args = match read_to {
            Some((cursor, at)) => json!({"cursor": cursor, "since": at}),
            None => json!({}),
        };
        let now = crate::clock().now;
        let v = self.run("mail_arrivals", &args)?;
        let mut watch = notify::lock(&self.watch);
        match (v.get("cursor").and_then(Value::as_str), &mut watch.read_to) {
            (Some(cursor), read_to) => *read_to = Some((cursor.to_string(), now)),
            // MailCraft closed gives no cursor: the next read finds what came after this one,
            // not what this one gave again.
            (None, Some((_, at))) => *at = now,
            (None, None) => {}
        }
        watch.woken |= notify::gives_keys(&v);
        Ok(Contents::json(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_into_uris_and_come_back_as_they_were() {
        for key in ["sample:1:7:INBOX", "a@b:1:2:Projects/2026 plans", "ü:1:2:Boîte/réçue", "x%y:1:2:#?"] {
            let uri = format!("mailcraft://message/{}", encoded(key));
            assert_eq!(named(&uri), Some(Named::Message(key.to_string())), "{uri}");
            let uri = format!("mailcraft://attachment/{}/3", encoded(key));
            assert_eq!(named(&uri), Some(Named::Attachment(key.to_string(), 3)), "{uri}");
        }
        assert_eq!(named("mailcraft://proposal/p17-3"), Some(Named::Proposal("p17-3".into())));
        assert_eq!(named(ACCOUNTS), Some(Named::Accounts));
        assert_eq!(named(ARRIVALS), Some(Named::Arrivals));
    }

    #[test]
    fn a_hostile_uri_names_nothing() {
        let long = format!("mailcraft://message/{}", "%41".repeat(KEY_MOST + 1));
        let huge = format!("mailcraft://message/{}", "a".repeat(URI_MOST));
        for uri in [
            "",
            "mailcraft://",
            "mailcraft://message/",
            "mailcraft://message/%zz",
            "mailcraft://message/%4",
            "mailcraft://message/%+1",
            "mailcraft://message/a%00b",
            "mailcraft://message/a%0Ab",
            "mailcraft://message/%FF%FE",
            "mailcraft://message/a/b",
            "mailcraft://message/a b",
            "mailcraft://message/a?b",
            "mailcraft://thread/a#b",
            "mailcraft://attachment/k",
            "mailcraft://attachment/k/",
            "mailcraft://attachment/k/1x",
            "mailcraft://attachment/k/-1",
            "mailcraft://attachment/k/99999999999999999999",
            "mailcraft://proposal/p1;rm",
            "mailcraft://proposal/p1%2Fx",
            "mailcraft://../accounts",
            "mailcraft://accounts/",
            "MAILCRAFT://accounts",
            "file:///etc/passwd",
            &long,
            &huge,
        ] {
            assert_eq!(named(uri), None, "{uri}");
        }
    }
}
