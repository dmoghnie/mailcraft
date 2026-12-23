//! Files between a chat and the person's Chrome (owner decision, 2026-12-20): `chrome_download`
//! brings the file a link or address on an approved site gives into the chat, kept there as the
//! chat's own files are (sealed with it, within its [`CHAT_FILES_MOST`] files and
//! [`CHAT_FILES_BYTES_MOST`] bytes), and Chrome forgets it; `chrome_upload` puts one of the chat's
//! files, or of a message it may read, into a page's file field or drop area. An upload submits
//! nothing; a download's submit button submits its form only as AI settings say (`forms.rs`).
//! AI settings say whether each runs on approved sites unasked, is asked each time, or is off
//! (`settings/chrome.rs`). The model is told a file's name, type and size, never what's in it.

use mailcraft_model::job::{CHROME_UPLOAD_MOST, chrome_file_name_ok, chrome_mime_ok};

use super::super::made::{CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, MadeFile, next_file_id};
use super::*;
use crate::ChromeFiles;

pub(in crate::session::ai::assistant) const CHROME_DOWNLOAD: &str = "chrome_download";
pub(in crate::session::ai::assistant) const CHROME_UPLOAD: &str = "chrome_upload";
/// The most bytes of uploads waiting for the person's approval at once, over all chats.
pub(super) const UPLOADS_WAITING_MOST: usize = 64 << 20;

/// The two tools, as the model is told them.
pub(super) fn tools() -> [AiTool; 2] {
    let tab = json!({"type": "integer", "minimum": 1, "description": "The tab's number, as chrome_tabs gave it (the tab used last when not said)"});
    let selector = |what: &str| json!({"type": "string", "maxLength": mailcraft_model::job::CHROME_SELECTOR_MOST, "description": what});
    [
        AiTool {
            name: CHROME_DOWNLOAD.into(),
            description: "Download a file in a tab of the person's Chrome into this chat: the one visible link or button a CSS selector matches is clicked (a form's submit button submits it, as AI settings say for forms), or the HTTPS address given (on the tab's own site) is downloaded. The file is kept in this chat as make_file's are, and Chrome forgets it; you're told its name, type and size, and its id for write_message's files or chrome_upload. Only on sites approved in this chat; AI settings may ask the person each time, or keep downloads off. At most 20 MB, within the chat's room for files. Example: {\"tab\": 12, \"selector\": \"a.invoice-pdf\"}.".into(),
            schema: json!({"type": "object", "properties": {
                "tab": tab,
                "selector": selector("A CSS selector matching the one visible link or button that downloads the file"),
                "url": {"type": "string", "description": "Or: the file's HTTPS address, on the tab's site"}},
                "additionalProperties": false}),
        },
        AiTool {
            name: CHROME_UPLOAD.into(),
            description: "Put a file into a page in a tab of the person's Chrome: into the file field (input type=file) a CSS selector matches, or dropped on the element it matches (`drop`). The file is one of this chat's (`file`: its id, as make_file or chrome_download gave it) or of a message the chat may read (`message_file`: {id, name}). Nothing is submitted: click the site's own upload or save button after, with chrome_click. Only on sites approved in this chat; AI settings may ask the person each time, or keep uploads off. At most 20 MB. Example: {\"tab\": 12, \"selector\": \"input[type=file]\", \"file\": \"f1\"}.".into(),
            schema: json!({"type": "object", "properties": {
                "tab": tab,
                "selector": selector("A CSS selector matching the file field, or the drop area"),
                "drop": {"type": "boolean", "description": "Drop the file on the element rather than put it in a file field"},
                "file": {"type": "string", "description": "A file of this chat, by its id"},
                "message_file": {"type": "object", "properties": {"id": {"type": "string"}, "name": {"type": "string"}, "index": {"type": "integer"}}, "required": ["id", "name"]}},
                "required": ["selector"], "additionalProperties": false}),
        },
    ]
}

/// The bytes as the model is told them: `12 KB`.
fn size(n: usize) -> String {
    if n < 1024 { format!("{n} bytes") } else { format!("{} KB", n.div_ceil(1024)) }
}

impl Session {
    /// How AI settings let `op` run when it moves a file; none for another.
    pub(super) fn chrome_files_mode(&self, op: &ChromeOp) -> Option<ChromeFiles> {
        match op {
            ChromeOp::Download { .. } => Some(self.prefs.ai.chrome_downloads),
            ChromeOp::Upload { .. } => Some(self.prefs.ai.chrome_uploads),
            _ => None,
        }
    }

    /// Why `op` can't run as AI settings stand: downloads or uploads turned off.
    pub(super) fn chrome_files_off(&self, op: &ChromeOp) -> Option<String> {
        (self.chrome_files_mode(op) == Some(ChromeFiles::Off)).then(|| match op {
            ChromeOp::Download { .. } => "downloads in Chrome are off in AI settings".to_string(),
            _ => "uploads in Chrome are off in AI settings".to_string(),
        })
    }

    /// The file `chrome_upload`'s `call` names, which chat `chat` holds: its name, type and bytes.
    pub(super) fn chrome_upload_file(&mut self, chat: &Chat, call: &AiToolCall) -> Result<(String, String, Vec<u8>), String> {
        let (name, mime, data) = match (call.input.get("file").and_then(Value::as_str), call.input.get("message_file")) {
            (Some(id), None) => {
                let id = id.trim();
                let f = chat
                    .files
                    .iter()
                    .find(|f| f.id == id)
                    .ok_or_else(|| format!("there's no file {} in this chat", id.chars().take(40).collect::<String>()))?;
                for a in &f.accounts {
                    self.readable_by(chat, a).map_err(|why| format!("{}: {why}", f.name))?;
                }
                (f.name.clone(), f.mime.clone(), f.data.clone())
            }
            (None, Some(f)) => {
                let a = self.file_forwarded(chat, f)?;
                (a.name, a.mime, a.data)
            }
            _ => return Err("give `file` (a file of this chat, by its id) or `message_file` ({id, name} of a message's file)".into()),
        };
        if data.is_empty() || data.len() > CHROME_UPLOAD_MOST {
            return Err(format!("{name} is empty or over {} MB: it isn't uploaded", CHROME_UPLOAD_MOST >> 20));
        }
        let mime = if chrome_mime_ok(&mime) { mime } else { "application/octet-stream".into() };
        Ok((name, mime, data))
    }

    /// What Chrome downloaded (`value`: its name, type, bytes in base64 and whether Chrome kept a
    /// copy) for call `call`, kept in chat `chat` as one of its files: what the model is told.
    pub(super) fn chrome_downloaded(&self, chat: &mut Chat, call: &str, site: &str, value: &Value) -> Result<String, String> {
        let data = value["data"].as_str().and_then(mailcraft_mime::decode_base64).filter(|d| !d.is_empty()).ok_or("Chrome gave no file")?;
        let name = value["name"].as_str().map(str::trim).filter(|n| chrome_file_name_ok(n)).unwrap_or("download").to_string();
        let mime = value["mime"].as_str().filter(|m| chrome_mime_ok(m)).unwrap_or("application/octet-stream").to_string();
        if chat.files.len() >= CHAT_FILES_MOST {
            return Err(format!("this chat holds {CHAT_FILES_MOST} files already: the person saves what they want, and begins another chat"));
        }
        let held: usize = chat.files.iter().map(|f| f.data.len()).sum();
        if held.saturating_add(data.len()) > CHAT_FILES_BYTES_MOST {
            return Err(format!("{name} ({}) would put this chat's files over {} MB: it wasn't kept", size(data.len()), CHAT_FILES_BYTES_MOST >> 20));
        }
        let file = MadeFile {
            id: next_file_id(chat),
            call: call.into(),
            name,
            mime,
            data,
            made: self.clock.now,
            accounts: chat.accounts.clone(),
            // Its site, kept with it when it's saved into a folder: where the document is from.
            from: format!("chrome:{site}"),
        };
        let kept = if value["left"] == true { " Chrome couldn't delete its copy, which stays in Chrome's downloads folder." } else { "" };
        let said = format!(
            "Downloaded {} ({}, {}) from {site}, kept in this chat as file {}: the person can open or save it here, write_message's files attaches it, and chrome_upload puts it into a page.{kept}",
            file.name,
            file.mime,
            size(file.data.len()),
            file.id
        );
        chat.files.push(file);
        Ok(said)
    }
}
