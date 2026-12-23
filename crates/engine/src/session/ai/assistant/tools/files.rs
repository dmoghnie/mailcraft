//! `read_file`: what a file attached to a message says, read for the assistant's model as its
//! message is (only of an account whose mail may go to the model, the account's mail in the
//! chat then). A PDF is read by its pages, each after a `--- page N ---` line, so an answer can
//! say where it read something; a long text is given a piece at a time (`offset`, and the
//! `next_offset` it says). The readers are `mailcraft_mime`'s ([`mailcraft_mime::file_text`]),
//! within the caps MailCraft's AI reads a file with. Pictures and scans have no text: it says so,
//! and that `look_at_files` looks at them (`seeing.rs`). A document in a folder the person
//! granted is read the same way, by its own id (`documents/found.rs`).

use mailcraft_mime::{FileCaps, FileKind, FileText, Pages};
use mailcraft_model::{AiTool, Job};
use serde_json::{Value, json};

use super::super::links::message_name;
use super::super::*;
use super::Outcome;
use crate::Session;
use crate::session::AccountState;

/// The tool's name.
pub(in crate::session::ai::assistant) const READ_FILE: &str = "read_file";
/// The most of a file's text one call gives, in characters, and when the model doesn't say.
const CHARS_MOST: usize = 40_000;
const CHARS_AT_FIRST: usize = 20_000;
/// The longest `pages` read, in characters.
const PAGES_CHARS: usize = 32;

/// `read_file`, as the model is told it.
pub(in crate::session::ai::assistant) fn read_file_tool() -> AiTool {
    AiTool {
        name: READ_FILE.into(),
        description: "Read what a file attached to a message says: a text file, a PDF (by its pages, each after a `--- page N ---` line, to say where something is), or a Word, Excel, PowerPoint or OpenDocument file. read_message lists a message's files by their number. A document (s0123456789) is read by its id alone. A long one comes a piece at a time: call again with the next_offset it gives. Pictures and scanned PDFs have no text to read: look_at_files looks at them. Example: {\"id\": \"m0123456789\", \"file\": 1, \"pages\": \"3-7\"}.".into(),
        schema: json!({"type": "object", "properties": {
            "id": {"type": "string", "description": "The message's id, as the tools gave it, or a document's"},
            "file": {"type": "integer", "minimum": 0, "description": "The file's number, as read_message lists it"},
            "pages": {"type": "string", "description": "A PDF's pages: `3`, `3-7` or `3-` (to the end); all of them when not said"},
            "offset": {"type": "integer", "minimum": 0, "description": "Where in its text to start, in characters: the next_offset the last call gave (0 when not said)"},
            "max_chars": {"type": "integer", "minimum": 500, "maximum": CHARS_MOST, "description": "The most of its text to give (20000 when not said)"}},
            "required": ["id"]}),
    }
}

/// The text of `n` bytes, as a person reads a file's size.
pub(in crate::session::ai::assistant) fn size_text(n: usize) -> String {
    const KB: usize = 1024;
    match n {
        n if n < KB => format!("{n} bytes"),
        n if n < KB * KB => format!("{} KB", n.div_ceil(KB)),
        n => format!("{:.1} MB", n as f64 / (KB * KB) as f64),
    }
}

/// What the call asks for: the file's number, and which piece of its text.
struct Asked {
    file: usize,
    piece: PieceAsked,
}

/// Which piece of a file's text a call asks for: a PDF's pages, where to start and how much to
/// give.
pub(super) struct PieceAsked {
    pub pages: Option<Pages>,
    pub offset: usize,
    pub chars: usize,
}

fn number(v: &Value) -> Option<usize> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).and_then(|n| usize::try_from(n).ok())
}

/// The piece `input` asks for (`pages`, `offset`, `max_chars`), of a message's file or a
/// document.
pub(super) fn piece_asked(input: &Value) -> Result<PieceAsked, String> {
    let pages = match input.get("pages") {
        None | Some(Value::Null) => None,
        Some(Value::String(p)) if p.trim().is_empty() => None,
        Some(v) => {
            let text = v.as_str().map(str::to_string).or_else(|| v.as_u64().map(|n| n.to_string())).unwrap_or_default();
            let text: String = text.chars().take(PAGES_CHARS).collect();
            Some(Pages::parse(&text).ok_or_else(|| format!("`pages` is a page or pages, `3`, `3-7` or `3-`, not `{text}`"))?)
        }
    };
    let offset = input.get("offset").and_then(number).unwrap_or(0);
    let chars = input.get("max_chars").and_then(number).map_or(CHARS_AT_FIRST, |n| n.clamp(500, CHARS_MOST));
    Ok(PieceAsked { pages, offset, chars })
}

fn asked(input: &Value) -> Result<Asked, String> {
    let file = input.get("file").and_then(number).ok_or("`file` must be the file's number, as read_message lists it")?;
    Ok(Asked { file, piece: piece_asked(input)? })
}

/// Why a file has no text to give, when it hasn't.
pub(super) fn no_text(f: &FileText) -> Option<String> {
    let pages = f.pages.map(|n| format!(" of {n} page{}", if n == 1 { "" } else { "s" })).unwrap_or_default();
    match f.kind {
        FileKind::Picture => Some("It's a picture: it has no text to read. look_at_files looks at it.".into()),
        FileKind::Scan => Some(format!("It's a scanned PDF{pages}: its pages are pictures, with no text to read. look_at_files looks at them.")),
        FileKind::Unread => Some(format!("It's too big to read here (over {}).", size_text(FileCaps::TOOL.file_bytes))),
        _ if f.text.trim().is_empty() => Some("It has no text MailCraft can read: an empty file, a kind it doesn't read, or one it couldn't.".into()),
        _ => None,
    }
}

/// `text` from character `offset`, at most `chars` of it; where the next piece starts, when
/// there's more.
pub(super) fn piece(text: &str, offset: usize, chars: usize) -> (&str, Option<usize>) {
    let at = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    let start = at(offset);
    let rest = text.get(start..).unwrap_or_default();
    match rest.char_indices().nth(chars) {
        Some((end, _)) => (rest.get(..end).unwrap_or_default(), Some(offset.saturating_add(chars))),
        None => (rest, None),
    }
}

impl Session {
    /// `read_file`: what file `file` of message `id` says, a piece of it, when its account's mail
    /// may go to `profile` (in the chat then); it waits for a message still to download.
    pub(in crate::session::ai::assistant) fn tool_read_file(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        // A document in a folder granted, by its own id (`documents/found.rs`).
        if input.get("id").and_then(Value::as_str).is_some_and(super::documents::is_document_id) {
            return self.tool_read_document(chat, profile, input);
        }
        let Some(key) = input.get("id").and_then(Value::as_str).and_then(|n| chat.message_named(n)) else {
            return Outcome::failed(phrase!("Read a file"), "`id` must be a message's id, as the tools give it".into());
        };
        let asked = match asked(input) {
            Ok(a) => a,
            Err(why) => return Outcome::failed(phrase!("Read a file"), why),
        };
        if let Some(why) = self.unreadable(&key.account, profile) {
            return Outcome::failed(phrase!("Read a file"), why);
        }
        let id = key.to_id();
        if self.shared_of(&key).is_none() {
            return Outcome::failed(phrase!("Read a file"), format!("there's no message {} (any more)", message_name(&id)));
        }
        let Some(raw) = self.body_raw(&key) else {
            if self.account(&key.account).is_some_and(AccountState::is_local) {
                return Outcome::failed(phrase!("Read a file"), "its message isn't kept here".into());
            }
            self.jobs.push(Job::FetchBody { key: key.clone() });
            return Outcome::Waiting { what: phrase!("Read a file"), key };
        };
        let Some(f) = mailcraft_mime::file_text(&raw, asked.file, &FileCaps::TOOL, asked.piece.pages) else {
            return Outcome::failed(phrase!("Read a file"), format!("the message has no file {}: read_message lists its files", asked.file));
        };
        chat.holds(&key.account);
        let what = phrase!("Read “{name}”", name = f.name.chars().take(80).collect::<String>());
        let mut head = format!("Name: {}\nType: {}\nSize: {}", f.name, f.mime, size_text(f.size));
        if let Some(n) = f.pages {
            head.push_str(&format!("\nPages: {n}"));
        }
        let (body, next) = match no_text(&f) {
            Some(why) => (why, None),
            None => {
                let (text, next) = piece(&f.text, asked.piece.offset, asked.piece.chars);
                let text = if text.is_empty() { "(Nothing past that offset.)".to_string() } else { text.to_string() };
                (text, next)
            }
        };
        let mut tail = String::new();
        if let Some(n) = next {
            tail.push_str(&format!("\n\n[More: call again with offset {n}.]"));
        } else if f.cut && no_text(&f).is_none() {
            tail.push_str("\n\n[The rest wasn't read: it's past the most MailCraft reads of a file, or the pages asked for.]");
        }
        let name = message_name(&id);
        let result = format!("<file message=\"{name}\" number=\"{}\">\n{head}\n\n{body}{tail}\n</file>", f.index);
        let data = json!({
            "id": name, "file": f.index, "name": f.name, "type": f.mime, "size": f.size, "kind": f.kind.name(),
            "pages": f.pages, "text": body, "next_offset": next, "cut": f.cut,
        });
        Outcome::ran(&what, vec![id], result, data)
    }
}
