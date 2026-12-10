//! OpenPGP's MIME (RFC 3156, PGP/MIME): finding what protects a message (`multipart/signed` with
//! an `application/pgp-signature`, `multipart/encrypted` with `application/pgp-encrypted`, or a
//! PGP block in a text alone), writing them for sending, and the keys a message carries (its
//! `Autocrypt:` header, `application/pgp-keys` parts). The cryptography is `mailcraft-pgp`'s;
//! taking a message apart and putting it back together is S/MIME's ([`super`]).
//!
//! As with S/MIME, only a message protected as a whole counts (EFAIL): a signed or encrypted
//! part inside some other multipart is an attachment, and inline PGP only in a message that is
//! one text (a plain text, an HTML one, or both versions of the same text side by side), or
//! that text with attachments beside it alone ([`beside`]), where only the text was protected.

use mail_parser::{MessageParser, MessagePart};

use crate::parts::contents;

use super::{RAW_MAX, crlf, fields, find, first_part, protect_with, split};

mod beside;

pub use beside::with_text_part;

/// What protects a whole message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Protection {
    None,
    /// `multipart/signed` (`application/pgp-signature`): the first part exactly as it was signed
    /// (CRLF line ends), and the signature (armored, as sent).
    Signed {
        content: Vec<u8>,
        signature: Vec<u8>,
    },
    /// `multipart/encrypted` (`application/pgp-encrypted`): the encrypted message (armored).
    Encrypted(Vec<u8>),
    /// A message that is one text holding a PGP block (`-----BEGIN PGP MESSAGE-----` or a
    /// cleartext-signed text): its text (transfer encoding undone, read in its charset), and the
    /// charset it was sent in. `html` when the block came from an HTML text converted to plain
    /// text, which may not give back a signed text exactly as it was signed. `at`: where the text
    /// is in the message, its header through its body, when it's the first part of a
    /// `multipart/mixed` with attachments beside it, which weren't protected
    /// ([`with_text_part`] puts what it held there); `None` when it's the whole message.
    Inline {
        body: Vec<u8>,
        charset: String,
        html: bool,
        at: Option<std::ops::Range<usize>>,
    },
}

fn content_type_of(p: &mail_parser::MessagePart<'_>) -> String {
    p.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or_default()).to_ascii_lowercase()).unwrap_or_default()
}

/// A part's type, `text/plain` when it names none (RFC 2045 §5.2).
fn type_or_text(p: &MessagePart<'_>) -> String {
    if p.content_type().is_none() { "text/plain".to_string() } else { content_type_of(p) }
}

/// The most versions of one text a `multipart/alternative` is looked through for a PGP block.
const ALTERNATIVES_MAX: usize = 4;

/// The text a message whose root is `root` holds a PGP block in, as [`Protection::Inline`]:
/// a plain text; an HTML one, converted to text; or of a `multipart/alternative` with only
/// those two, the plain version when it holds the block, else the HTML one. A message of
/// `raw_len` bytes past [`KEYS_LOOKED_MAX`] is looked into only when it's a plain text not
/// in base64, as [`may_carry`] does.
fn inline_text(root: MessagePart<'_>, raw_len: usize) -> Option<Protection> {
    let small = raw_len <= KEYS_LOOKED_MAX;
    match type_or_text(&root).as_str() {
        "text/plain" => plain_block(root, small),
        "text/html" if small => html_block(root),
        "multipart/alternative" if small => {
            let parts: Vec<MessagePart<'_>> = root.children().take(ALTERNATIVES_MAX + 1).collect();
            let texts = parts.iter().map(type_or_text).collect::<Vec<_>>();
            if parts.is_empty() || parts.len() > ALTERNATIVES_MAX || texts.iter().any(|t| t != "text/plain" && t != "text/html") {
                return None;
            }
            let plain = parts.iter().zip(&texts).filter(|(_, t)| *t == "text/plain").find_map(|(p, _)| plain_block(*p, true));
            plain.or_else(|| parts.iter().zip(&texts).filter(|(_, t)| *t == "text/html").find_map(|(p, _)| html_block(*p)))
        }
        _ => None,
    }
}

/// A plain text's block, with its charset; one in base64 only when `small`.
fn plain_block(p: MessagePart<'_>, small: bool) -> Option<Protection> {
    if p.encoding() == mail_parser::Encoding::Base64 && !small {
        return None;
    }
    let body = contents(p);
    has_block(&body).then(|| {
        let charset = p.content_type().and_then(|c| c.attribute("charset")).unwrap_or("utf-8").trim().to_ascii_lowercase();
        Protection::Inline { body: body.into_owned(), charset, html: false, at: None }
    })
}

/// An HTML text's block: its text as converted ([`crate::html::html_to_block_text`], in UTF-8).
/// One whose source doesn't name a PGP block isn't converted.
fn html_block(p: MessagePart<'_>) -> Option<Protection> {
    let html = contents(p);
    find(&html, b"BEGIN PGP ", 0)?;
    let text = crate::html::html_to_block_text(&String::from_utf8_lossy(&html));
    has_block(text.as_bytes()).then(|| Protection::Inline { body: text.into_bytes(), charset: "utf-8".into(), html: true, at: None })
}

/// Whether `text` has a line that starts a PGP message or a cleartext-signed text.
fn has_block(text: &[u8]) -> bool {
    [b"-----BEGIN PGP MESSAGE-----".as_slice(), b"-----BEGIN PGP SIGNED MESSAGE-----"].iter().any(|marker| {
        let mut from = 0;
        while let Some(at) = find(text, marker, from) {
            if at == 0 || matches!(text.get(at - 1), Some(b'\n' | b'\r')) {
                return true;
            }
            from = at + marker.len();
        }
        false
    })
}

/// The most a multipart message is looked through for attached keys before it's opened (a
/// message of pictures isn't).
const KEYS_LOOKED_MAX: usize = 2 << 20;

/// Whether `raw` may be protected with OpenPGP or carry keys for it, from its header (and the
/// text of a message that is one text, or a smaller multipart's bytes): PGP/MIME, an
/// `Autocrypt:` header, a PGP block, an attached key. When it says no, [`protection`] is `None`
/// and [`autocrypt`] and [`key_parts`] are empty. A text in base64, an HTML text and both
/// versions of one are decoded (and converted) to look for a block, as [`protection`] does, up
/// to [`KEYS_LOOKED_MAX`]: an HTML message without one isn't opened as protected. A
/// `multipart/mixed` is looked at as a text with attachments beside it, its first part read as
/// a message of one text is, at any size: the attachments are never decoded.
pub fn may_carry(raw: &[u8]) -> bool {
    if raw.len() > RAW_MAX {
        return false;
    }
    let (head, body) = split(raw);
    if fields(head).iter().any(|(n, _)| n == "autocrypt") {
        return true;
    }
    let Some(m) = MessageParser::default().parse_headers(raw) else { return false };
    let root = m.root_part();
    let (kind, sub) = match root.content_type() {
        Some(ct) => (ct.ctype().to_ascii_lowercase(), ct.subtype().unwrap_or_default().to_ascii_lowercase()),
        None => ("text".to_string(), "plain".to_string()),
    };
    let protocol = root.content_type().and_then(|c| c.attribute("protocol")).unwrap_or_default().trim().to_ascii_lowercase();
    let keys = || raw.len() <= KEYS_LOOKED_MAX && find_ignoring_case(body, b"application/pgp-keys");
    let boundary = root.content_type().and_then(|c| c.attribute("boundary"));
    match (kind.as_str(), sub.as_str()) {
        ("multipart", "signed") => protocol == "application/pgp-signature",
        ("multipart", "encrypted") => protocol == "application/pgp-encrypted",
        ("multipart", "mixed") => keys() || boundary.is_some_and(|b| beside::may_carry(raw, b)),
        ("multipart", "alternative") => keys() || beside::text_may_carry(raw),
        ("multipart", _) => keys(),
        _ => beside::text_may_carry(raw),
    }
}

/// Whether `raw` (at most [`KEYS_LOOKED_MAX`]) is one text holding a PGP block, read as
/// [`protection`] reads it.
fn holds_block(raw: &[u8]) -> bool {
    raw.len() <= KEYS_LOOKED_MAX && MessageParser::default().parse(raw).is_some_and(|m| inline_text(m.root_part(), raw.len()).is_some())
}

/// Whether `needle` (lower-case) is in `hay`, in any case.
fn find_ignoring_case(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

/// What protects `raw` as a whole (OpenPGP), or the text of a `multipart/mixed` with attachments
/// beside it ([`Protection::Inline`] with `at`; its attachments not parsed).
pub fn protection(raw: &[u8]) -> Protection {
    if raw.len() > RAW_MAX {
        return Protection::None;
    }
    if let Some(boundary) = beside::mixed(raw) {
        return beside::protection(raw, &boundary);
    }
    let Some(m) = MessageParser::default().parse(raw) else { return Protection::None };
    let (kind, sub) = match m.content_type() {
        Some(ct) => (ct.ctype().to_ascii_lowercase(), ct.subtype().unwrap_or_default().to_ascii_lowercase()),
        None => ("text".to_string(), "plain".to_string()),
    };
    let protocol = m.content_type().and_then(|c| c.attribute("protocol")).unwrap_or_default().trim().to_ascii_lowercase();
    if kind == "multipart" && sub == "signed" && protocol == "application/pgp-signature" {
        let Some(boundary) = m.content_type().and_then(|c| c.attribute("boundary")) else { return Protection::None };
        let Some(content) = first_part(raw, boundary) else { return Protection::None };
        let signature = m.root().parts().skip(1).find(|p| content_type_of(p) == "application/pgp-signature").map(|p| contents(p).into_owned());
        return match signature {
            Some(signature) if !signature.is_empty() => Protection::Signed { content, signature },
            _ => Protection::None,
        };
    }
    if kind == "multipart" && sub == "encrypted" && protocol == "application/pgp-encrypted" {
        // The version part first, then the message (RFC 3156 §4).
        let body = m.root().parts().skip(1).find(|p| content_type_of(p) == "application/octet-stream").map(|p| contents(p).into_owned());
        return match body {
            Some(b) if !b.is_empty() => Protection::Encrypted(b),
            _ => Protection::None,
        };
    }
    inline_text(m.root_part(), raw.len()).unwrap_or(Protection::None)
}

/// A text as a MIME entity to put back in its message (what an inline PGP message held).
pub fn text_entity(text: &[u8], charset: &str) -> Vec<u8> {
    let charset = if std::str::from_utf8(text).is_ok() { "utf-8" } else { charset };
    let charset: String = charset.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c)).take(40).collect();
    let mut out = format!("Content-Type: text/plain; charset={}\r\n", if charset.is_empty() { "utf-8" } else { &charset }).into_bytes();
    if !text.is_ascii() {
        out.extend_from_slice(b"Content-Transfer-Encoding: 8bit\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&crlf(text));
    out
}

/// The `Autocrypt:` header fields' values in `raw`'s own header (unfolded), at most a few.
pub fn autocrypt(raw: &[u8]) -> Vec<String> {
    let (head, _) = split(raw.get(..raw.len().min(RAW_MAX)).unwrap_or_default());
    fields(head)
        .into_iter()
        .filter(|(n, _)| n == "autocrypt")
        .take(4)
        .filter_map(|(_, f)| {
            let text = String::from_utf8_lossy(&f).replace("\r\n", "");
            text.split_once(':').map(|(_, v)| v.trim().to_string())
        })
        .collect()
}

/// The `application/pgp-keys` parts of `raw` (keys someone sent), at most a few, each at most a
/// megabyte.
pub fn key_parts(raw: &[u8]) -> Vec<Vec<u8>> {
    if raw.len() > RAW_MAX {
        return Vec::new();
    }
    let Some(m) = MessageParser::default().parse(raw) else { return Vec::new() };
    m.root()
        .parts()
        .filter(|p| content_type_of(p) == "application/pgp-keys")
        .map(contents)
        .filter(|c| !c.is_empty() && c.len() <= 1 << 20)
        .take(8)
        .map(std::borrow::Cow::into_owned)
        .collect()
}

/// Whether an attachment is PGP/MIME's own (its signature, version part or encrypted message).
pub fn is_pgp_part(mime: &str, name: &str) -> bool {
    let m = mime.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    m.contains("pgp-signature") || m.contains("pgp-encrypted") || n == "encrypted.asc"
}

/// A signed message: `outer` header fields, then `multipart/signed` with `entity` exactly as
/// signed and `signature` (armored) as `signature.asc`.
pub fn signed_message(outer: &[u8], entity: &[u8], signature: &[u8], boundary: &str) -> Vec<u8> {
    let mut out = outer.to_vec();
    out.extend_from_slice(b"MIME-Version: 1.0\r\n");
    out.extend_from_slice(
        format!("Content-Type: multipart/signed; micalg=pgp-sha256; protocol=\"application/pgp-signature\";\r\n boundary=\"{boundary}\"\r\n\r\n")
            .as_bytes(),
    );
    out.extend_from_slice(b"This is an OpenPGP/MIME signed message (RFC 4880 and 3156)\r\n");
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(entity);
    out.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
    out.extend_from_slice(b"Content-Type: application/pgp-signature; name=\"signature.asc\"\r\n");
    out.extend_from_slice(b"Content-Description: OpenPGP digital signature\r\n");
    out.extend_from_slice(b"Content-Disposition: attachment; filename=\"signature.asc\"\r\n\r\n");
    out.extend(crlf(signature.trim_ascii_end()));
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

/// An encrypted message: `outer` header fields, then `multipart/encrypted` with the version part
/// and `armored` (the encrypted message).
pub fn encrypted_message(outer: &[u8], armored: &[u8], boundary: &str) -> Vec<u8> {
    let mut out = outer.to_vec();
    out.extend_from_slice(b"MIME-Version: 1.0\r\n");
    out.extend_from_slice(
        format!("Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\";\r\n boundary=\"{boundary}\"\r\n\r\n").as_bytes(),
    );
    out.extend_from_slice(b"This is an OpenPGP/MIME encrypted message (RFC 4880 and 3156)\r\n");
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        b"Content-Type: application/pgp-encrypted\r\nContent-Description: PGP/MIME version identification\r\n\r\nVersion: 1\r\n\r\n",
    );
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(b"Content-Type: application/octet-stream; name=\"encrypted.asc\"\r\n");
    out.extend_from_slice(b"Content-Description: OpenPGP encrypted message\r\n");
    out.extend_from_slice(b"Content-Disposition: inline; filename=\"encrypted.asc\"\r\n\r\n");
    out.extend(crlf(armored.trim_ascii_end()));
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

/// `raw` signed (`sign`: the MIME entity in, an armored detached signature out) and/or encrypted
/// (`encrypt`: the entity in, an armored message out) as PGP/MIME, as it will be sent: signed
/// first, then encrypted (RFC 3156 §6.1), its header fields inside too (RFC 9788), the subject
/// outside `[...]` when it's encrypted with `hide_subject`.
pub fn protect(
    raw: &[u8],
    sign: Option<super::Crypto<'_>>,
    encrypt: Option<super::Crypto<'_>>,
    hide_subject: bool,
    boundary: &str,
) -> Result<Vec<u8>, String> {
    let encrypted_boundary = format!("{boundary}e");
    protect_with(
        raw,
        sign,
        encrypt,
        hide_subject,
        |outer, entity, signature| signed_message(outer, entity, signature, boundary),
        |outer, armored| encrypted_message(outer, armored, &encrypted_boundary),
    )
}

#[cfg(test)]
mod tests;
