//! Inline PGP in a text sent with attachments: a `multipart/mixed` whose first part is a text
//! as a message of one text would be ([`super::inline_text`]), and whose every other part is an
//! attachment. Only the first part is parsed and decoded, so a text beside 30 MB of pictures is
//! found without reading them.
//!
//! Anything else and the block isn't read (EFAIL: a block an attacker placed among content of
//! their own is never decrypted into it): a text beside it, a first part sent as an attachment
//! or as an attached message, a multipart part, `multipart/related` (HTML and its pictures), or
//! `--` and the boundary anywhere but on the delimiter lines (where the reading pane, which
//! splits the message with mail-parser, could find a part this splitter doesn't).

use std::ops::Range;

use mail_parser::{Encoding, MessageParser, MessagePart};
use memchr::memmem;

use super::super::{base64_lines, entity_parts, fields};
use super::{Protection, find, holds_block, inline_text, type_or_text};

/// The most parts a message of a text and its attachments is looked through.
const PARTS_MAX: usize = 64;

/// The boundary of `raw` when its root is `multipart/mixed`, read from its header alone.
pub(super) fn mixed(raw: &[u8]) -> Option<String> {
    let m = MessageParser::default().parse_headers(raw)?;
    let ct = m.root_part().content_type()?;
    let is_mixed = ct.ctype().eq_ignore_ascii_case("multipart") && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("mixed"));
    if !is_mixed {
        return None;
    }
    ct.attribute("boundary").map(str::to_string)
}

/// A place `--` and the boundary are in a message that isn't a delimiter line this splitter
/// takes: mail-parser, which shows the message, may take it as one (in the middle of a line where
/// none starts one, or as a message attached with the same boundary), and split it otherwise.
struct Unsure;

/// The next place `d` (`--` and the boundary) is in `raw` at or after `from`: a delimiter line
/// (at the start of a line, or at `body_at`, where the body starts), with whether it's the
/// closing one (`--` after it); `None` when there's none; [`Unsure`] when it's anywhere else.
fn delimiter(raw: &[u8], d: &[u8], from: usize, body_at: usize) -> Result<Option<(usize, bool)>, Unsure> {
    let Some(i) = raw.get(from..).and_then(|rest| memmem::find(rest, d)).map(|i| from.saturating_add(i)) else { return Ok(None) };
    let after = i.saturating_add(d.len());
    let line_start = i == body_at || i.checked_sub(1).and_then(|j| raw.get(j)) == Some(&b'\n');
    let closing = raw.get(after..after.saturating_add(2)) == Some(b"--");
    // A longer boundary that starts with this one is another's.
    let ends = closing || matches!(raw.get(after), None | Some(b'\r' | b'\n' | b' ' | b'\t'));
    if line_start && ends { Ok(Some((i, closing))) } else { Err(Unsure) }
}

/// Where the line before `i` ends: at its `\r\n` or `\n`.
fn before_line_end(raw: &[u8], i: usize) -> usize {
    let mut end = i;
    if end.checked_sub(1).and_then(|j| raw.get(j)) == Some(&b'\n') {
        end -= 1;
        if end.checked_sub(1).and_then(|j| raw.get(j)) == Some(&b'\r') {
            end -= 1;
        }
    }
    end
}

/// The parts of `raw` (a multipart split at `boundary`), one at a time as they're asked for, each
/// as the byte range of its header and body in `raw` (the line end before the next delimiter
/// isn't in it). A message cut short ends its last part where it ends. Where `--` and the
/// boundary are anywhere but on the delimiter lines, before the closing one and after it, the
/// split is [`Unsure`] there, and nothing follows.
fn parts<'a>(raw: &'a [u8], boundary: &str) -> impl Iterator<Item = Result<Range<usize>, Unsure>> + 'a {
    let d = format!("--{boundary}").into_bytes();
    let mut next = crate::header_end(raw).map_or(Ok(None), |h| delimiter(raw, &d, h.end, h.end));
    std::iter::from_fn(move || {
        let (at, closing) = match std::mem::replace(&mut next, Ok(None)) {
            Ok(Some(found)) => found,
            Ok(None) => return None,
            Err(unsure) => return Some(Err(unsure)),
        };
        let line = at.saturating_add(d.len());
        if closing {
            // What follows isn't a part here; mail-parser may still find one there.
            let after = line.saturating_add(2);
            return raw.get(after..).is_some_and(|rest| memmem::find(rest, &d).is_some()).then_some(Err(Unsure));
        }
        let start = line.saturating_add(memchr::memchr(b'\n', raw.get(line..)?)?).saturating_add(1);
        next = delimiter(raw, &d, start, start);
        match next {
            Ok(Some((i, _))) => Some(Ok(start..before_line_end(raw, i).max(start))),
            Ok(None) => Some(Ok(start..raw.len())),
            Err(Unsure) => Some(Err(Unsure)),
        }
    })
}

/// A part's header fields alone, parsed (its body isn't read).
fn head_of(part: &[u8]) -> Option<mail_parser::Message<'_>> {
    let head = part.get(..crate::header_end(part).map_or(part.len(), |h| h.end)).unwrap_or(part);
    MessageParser::default().parse_headers(head)
}

fn is_attachment_disposition(p: &MessagePart<'_>) -> bool {
    p.content_disposition().is_some_and(|d| d.is_attachment())
}

/// Whether a part beside the text is an attachment: sent as one, or of a type that isn't a text,
/// an attached message or a multipart (none of which can carry words shown with the text).
fn is_attachment(part: &[u8]) -> bool {
    let Some(m) = head_of(part) else { return false };
    let root = m.root_part();
    let kind = type_or_text(&root);
    let main = kind.split('/').next().unwrap_or_default();
    main != "multipart" && (is_attachment_disposition(&root) || !matches!(main, "text" | "message"))
}

/// The first part of `raw` (a `multipart/mixed` split at `boundary`) as `read` takes it, with its
/// byte range in `raw`: when it's a text (a plain one, HTML, or both versions of one) not sent
/// as an attachment, and every other part, at most [`PARTS_MAX`] in all, is an attachment. The
/// others are looked at only once `read` gives something.
fn text_part<T>(raw: &[u8], boundary: &str, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<(Range<usize>, T)> {
    let mut all = parts(raw, boundary);
    let first = all.next()?.ok()?;
    let entity = raw.get(first.clone())?;
    let head = head_of(entity)?;
    let root = head.root_part();
    if is_attachment_disposition(&root) || !matches!(type_or_text(&root).as_str(), "text/plain" | "text/html" | "multipart/alternative") {
        return None;
    }
    let found = read(entity)?;
    let mut count = 1usize;
    for part in all {
        count = count.saturating_add(1);
        if count > PARTS_MAX || !part.ok().and_then(|p| raw.get(p)).is_some_and(is_attachment) {
            return None;
        }
    }
    Some((first, found))
}

/// What protects `raw`, a `multipart/mixed` split at `boundary`: the block in its text, with
/// where that text is, when it's sent beside attachments alone.
pub(super) fn protection(raw: &[u8], boundary: &str) -> Protection {
    let read = |entity: &[u8]| {
        let m = MessageParser::default().parse(entity)?;
        match inline_text(m.root_part(), entity.len())? {
            Protection::Inline { body, charset, html, .. } => Some((body, charset, html)),
            _ => None,
        }
    };
    match text_part(raw, boundary, read) {
        Some((at, (body, charset, html))) => Protection::Inline { body, charset, html, at: Some(at) },
        None => Protection::None,
    }
}

/// Whether `raw`, a `multipart/mixed` split at `boundary`, may be a text holding a PGP block
/// beside attachments, read as [`super::may_carry`] reads a message of one text.
pub(super) fn may_carry(raw: &[u8], boundary: &str) -> bool {
    text_part(raw, boundary, |entity| text_may_carry(entity).then_some(())).is_some()
}

/// Whether `entity` (a message or a part) of one text may hold a PGP block: a plain text not
/// in base64 when it names one, any other when it's decoded (and converted) to one.
pub(super) fn text_may_carry(entity: &[u8]) -> bool {
    let Some(m) = MessageParser::default().parse_headers(entity) else { return false };
    let root = m.root_part();
    match type_or_text(&root).as_str() {
        "text/plain" if root.encoding() != Encoding::Base64 => {
            // Quoted-printable leaves an armor line as it is.
            let body = crate::header_end(entity).and_then(|h| entity.get(h.end..)).unwrap_or_default();
            find(body, b"-----BEGIN PGP ", 0).is_some()
        }
        "text/plain" | "text/html" | "multipart/alternative" => holds_block(entity),
        _ => false,
    }
}

/// `raw` with the bytes `at` (its first part, as [`super::protection`] gives it) replaced by
/// `entity` (a MIME entity: its `Content-*` header fields, a blank line, its body): what an
/// inline PGP text held, put back among the attachments, every other byte kept as it was. A
/// text that has `raw`'s delimiter in it goes in base64 (or, quoted-printable, with a dash
/// starting a line written `=2D`), so it can't end its part early; a range not in `raw` leaves
/// `raw` as it is.
pub fn with_text_part(raw: &[u8], at: &Range<usize>, entity: &[u8]) -> Vec<u8> {
    let (Some(before), Some(after)) = (raw.get(..at.start), raw.get(at.end..)) else { return raw.to_vec() };
    if at.start > at.end {
        return raw.to_vec();
    }
    let delimiter = mixed(raw).map(|b| format!("--{b}").into_bytes());
    let entity = match delimiter {
        Some(d) if memmem::find(entity, &d).is_some() => without_delimiter(entity),
        _ => entity.to_vec(),
    };
    [before, &entity, after].concat()
}

/// `entity` written so that no line of its body starts with `--`: quoted-printable with such a
/// dash as `=2D`, base64 as it is, anything else in base64. A multipart stays as it is.
fn without_delimiter(entity: &[u8]) -> Vec<u8> {
    let (head, body) = entity_parts(entity);
    let fields = fields(head);
    let value = |name: &str| {
        fields.iter().find(|(n, _)| n == name).map(|(_, f)| {
            let f = String::from_utf8_lossy(f);
            f.split_once(':').map(|(_, v)| v.trim().to_ascii_lowercase()).unwrap_or_default()
        })
    };
    if value("content-type").is_some_and(|t| t.starts_with("multipart/")) {
        return entity.to_vec();
    }
    let encoding = value("content-transfer-encoding").unwrap_or_default();
    let mut out = Vec::with_capacity(entity.len().saturating_mul(4) / 3 + 64);
    for (name, f) in &fields {
        if name != "content-transfer-encoding" {
            out.extend_from_slice(f);
            out.extend_from_slice(b"\r\n");
        }
    }
    match encoding.as_str() {
        "base64" => {
            out.extend_from_slice(b"Content-Transfer-Encoding: base64\r\n\r\n");
            out.extend_from_slice(body);
        }
        "quoted-printable" => {
            out.extend_from_slice(b"Content-Transfer-Encoding: quoted-printable\r\n\r\n");
            for (i, line) in body.split(|b| *b == b'\n').enumerate() {
                if i > 0 {
                    out.push(b'\n');
                }
                match line.strip_prefix(b"-") {
                    Some(rest) => {
                        out.extend_from_slice(b"=2D");
                        out.extend_from_slice(rest);
                    }
                    None => out.extend_from_slice(line),
                }
            }
        }
        _ => {
            out.extend_from_slice(b"Content-Transfer-Encoding: base64\r\n\r\n");
            out.extend_from_slice(&base64_lines(body));
        }
    }
    out
}
