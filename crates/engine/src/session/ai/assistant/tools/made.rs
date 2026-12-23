//! `make_file`: a file the model makes in a chat (a CSV file, an Excel workbook, a Word document
//! or a PDF, `mailcraft_mime::made`), kept in the chat (owner decision 15): sealed with it, and
//! deleted with it, until the person saves it or it's attached to a message (`write_message`'s
//! `files`, a proposal or a draft Always allow saves). It runs at once: making a file changes
//! nothing of the person's, and nothing leaves the chat. A chat holds at most [`CHAT_FILES_MOST`]
//! files and [`CHAT_FILES_BYTES_MOST`] bytes of them.
//!
//! What `write_message` attaches: the chat's own files by their ids, and files of messages the
//! chat may read (`forward_files`), copied by the engine from the message's source, so the model
//! never handles their bytes.
//!
//! A kept script's `http()` response that isn't text (a scanned PDF), or one asked for as a
//! file, is kept in the chat the same way, within the same bounds ([`Session::file_from_web`]).

use mailcraft_mime::OutAttachment;
use mailcraft_mime::made::{self, Format};
use mailcraft_model::{AiTool, AiToolCall};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::super::*;
use super::Outcome;
use crate::Session;

/// The tool's name.
pub(in crate::session::ai::assistant) const MAKE_FILE: &str = "make_file";
/// The most files a chat holds, and their bytes in all.
pub const CHAT_FILES_MOST: usize = 20;
pub const CHAT_FILES_BYTES_MOST: usize = 20 << 20;
/// The most files of messages one message forwards.
const FORWARD_MOST: usize = 20;

/// A file the model made in a chat: its id there (`f1`, `f2`…), the call that made it, its name,
/// type and bytes, when it was made (Unix seconds), and the accounts whose mail was in the chat
/// then (what it may hold).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MadeFile {
    pub id: String,
    pub call: String,
    pub name: String,
    pub mime: String,
    #[serde(serialize_with = "base64_out", deserialize_with = "base64_in")]
    pub data: Vec<u8>,
    pub made: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<String>,
    /// Where it came from, when it wasn't made here: `chrome:<site>` for one Chrome downloaded.
    /// Kept with it when it's saved into a folder (`documents.rs`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
}

impl std::fmt::Debug for MadeFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MadeFile({}, {}, {} bytes)", self.id, self.mime, self.data.len())
    }
}

fn base64_out<S: serde::Serializer>(data: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&mailcraft_model::base64::encode(data))
}

/// Bytes kept as base64: empty for text that isn't (the file is then left out, `files_in`).
fn base64_in<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(d)?;
    Ok(mailcraft_mime::decode_base64(&text).unwrap_or_default())
}

/// A chat's files as kept: within [`CHAT_FILES_MOST`] and [`CHAT_FILES_BYTES_MOST`], each with an id and
/// bytes (a damaged or grown file read again holds no more than a chat may make).
pub(in crate::session::ai) fn files_in<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<MadeFile>, D::Error> {
    let read = Vec::<MadeFile>::deserialize(d)?;
    let mut kept: Vec<MadeFile> = Vec::new();
    let mut bytes = 0usize;
    for f in read.into_iter().filter(|f| !f.id.is_empty() && !f.data.is_empty()) {
        if kept.len() >= CHAT_FILES_MOST || kept.iter().any(|k| k.id == f.id) {
            continue;
        }
        let total = bytes.saturating_add(f.data.len());
        if total > CHAT_FILES_BYTES_MOST {
            continue;
        }
        bytes = total;
        kept.push(f);
    }
    Ok(kept)
}

/// `make_file`, as the model is told it.
pub(in crate::session::ai::assistant) fn tool() -> AiTool {
    let rows = json!({"type": "array", "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}}});
    let columns = json!({"type": "array", "items": {"type": "string"}, "description": "Headings, a first row in bold"});
    let block = json!({"type": "object", "properties": {
        "type": {"type": "string", "enum": ["heading", "paragraph", "bullets", "table"]},
        "text": {"type": "string"}, "level": {"type": "integer", "minimum": 1, "maximum": 3},
        "items": {"type": "array", "items": {"type": "string"}}, "columns": columns, "rows": rows}, "required": ["type"]});
    AiTool {
        name: MAKE_FILE.into(),
        description: "Make a file in this chat: csv or xlsx from sheets of rows, docx or pdf from a title and blocks. Nothing is sent or saved: the person opens or saves it here, and write_message's files attaches it. Gives its id. Example: {\"name\": \"Budget\", \"format\": \"xlsx\", \"sheets\": [{\"name\": \"Q1\", \"columns\": [\"Item\", \"Cost\"], \"rows\": [[\"Paint\", 12.5]]}]}.".into(),
        schema: json!({"type": "object", "properties": {
            "name": {"type": "string"},
            "format": {"type": "string", "enum": ["csv", "xlsx", "docx", "pdf"]},
            "sheets": {"type": "array", "maxItems": made::SHEETS_MOST, "description": "csv (one) and xlsx", "items": {"type": "object", "properties": {
                "name": {"type": "string"}, "columns": columns, "rows": rows}}},
            "title": {"type": "string", "description": "docx and pdf"},
            "blocks": {"type": "array", "maxItems": made::BLOCKS_MOST, "description": "docx and pdf", "items": block}},
            "required": ["name", "format"]}),
    }
}

/// The id chat `chat`'s next file takes: `f1`, `f2`…
pub(in crate::session::ai::assistant) fn next_file_id(chat: &Chat) -> String {
    let n = chat.files.iter().filter_map(|f| f.id.strip_prefix('f')?.parse::<usize>().ok()).max().unwrap_or(0);
    format!("f{}", n.saturating_add(1))
}

/// The text of the bytes `n`, for the model: `12 KB`.
fn size(n: usize) -> String {
    if n < 1024 { format!("{n} bytes") } else { format!("{} KB", n.div_ceil(1024)) }
}

/// The longest name a file from the web keeps, in characters.
const WEB_NAME_MOST: usize = 100;

/// A header's value by its name, in any case.
fn header<'a>(headers: &'a std::collections::BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// The name a file from the web is kept under: as its `Content-Disposition` gives it, else the
/// last part of its link's path, else `download`; nothing of a folder, no control characters.
fn web_name(headers: &std::collections::BTreeMap<String, String>, url: Option<&str>) -> String {
    let given = header(headers, "content-disposition").and_then(|d| {
        d.split(';').map(str::trim).find_map(|p| {
            let p = p.strip_prefix("filename*=").map(|v| v.rsplit("''").next().unwrap_or(v)).or_else(|| p.strip_prefix("filename="))?;
            Some(p.trim_matches('"').to_string())
        })
    });
    let from_link = || {
        let path = url?.split(['?', '#']).next()?.split_once("://")?.1;
        path.split_once('/').map(|(_, p)| p)?.rsplit('/').next().filter(|s| !s.is_empty()).map(str::to_string)
    };
    let name = given.or_else(from_link).unwrap_or_default();
    let name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':')).take(WEB_NAME_MOST).collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.is_empty() { "download".into() } else { name }
}

/// A file's type: as its `Content-Type` says (`type/subtype` alone), else as its first bytes
/// show (a PDF, a PNG, a JPEG, a ZIP), else bytes of no known type.
fn web_type(headers: &std::collections::BTreeMap<String, String>, data: &[u8]) -> String {
    let said = header(headers, "content-type").and_then(|t| t.split(';').next()).map(|t| t.trim().to_ascii_lowercase());
    let ok = |t: &String| {
        t.len() <= 100
            && t.split_once('/').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
            && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"/.+-".contains(&b))
    };
    if let Some(t) = said.filter(ok).filter(|t| t != "application/octet-stream") {
        return t;
    }
    let sniffed = [(&b"%PDF"[..], "application/pdf"), (b"\x89PNG", "image/png"), (b"\xff\xd8\xff", "image/jpeg"), (b"PK\x03\x04", "application/zip")];
    sniffed.iter().find(|(magic, _)| data.starts_with(magic)).map_or("application/octet-stream", |(_, t)| t).to_string()
}

impl Session {
    /// A kept script's `http()` response body `data`, from `url`, as a file chat `chat` holds,
    /// made by its call `call`: named and typed as the response says, within what a chat's
    /// files may be; or why it can't be kept.
    pub(in crate::session::ai::assistant) fn file_from_web(
        &self,
        chat: &Chat,
        call: &str,
        headers: &std::collections::BTreeMap<String, String>,
        url: Option<&str>,
        data: Vec<u8>,
    ) -> Result<MadeFile, String> {
        if data.is_empty() {
            return Err("the response's body is empty: there's no file to keep".into());
        }
        if chat.files.len() >= CHAT_FILES_MOST {
            return Err(format!("this chat holds {CHAT_FILES_MOST} files already: the person saves what they want, and begins another chat"));
        }
        let held: usize = chat.files.iter().map(|f| f.data.len()).sum();
        if held.saturating_add(data.len()) > CHAT_FILES_BYTES_MOST {
            return Err(format!(
                "the response's file ({}) would take this chat's files over {} MB: it isn't kept",
                size(data.len()),
                CHAT_FILES_BYTES_MOST >> 20
            ));
        }
        let mime = web_type(headers, &data);
        let mut name = web_name(headers, url);
        if !name.contains('.')
            && let Some(ext) = [("application/pdf", "pdf"), ("image/png", "png"), ("image/jpeg", "jpg"), ("application/zip", "zip")]
                .iter()
                .find(|(t, _)| *t == mime)
                .map(|(_, e)| e)
        {
            name = format!("{name}.{ext}");
        }
        Ok(MadeFile {
            id: next_file_id(chat),
            call: call.to_string(),
            name,
            mime,
            data,
            made: self.clock.now,
            accounts: chat.accounts.clone(),
            from: String::new(),
        })
    }

    /// `make_file` in chat `chat`: the file made and kept in the chat, or why not.
    pub(in crate::session::ai::assistant) fn tool_make_file(&mut self, chat: &mut Chat, call: &AiToolCall) -> Outcome {
        match self.file_made(chat, call) {
            Ok(f) => {
                let result = format!(
                    "Made {} ({}), kept in this chat as file {}: the person can open or save it here. To send it, give write_message files: [\"{}\"].",
                    f.name,
                    size(f.data.len()),
                    f.id,
                    f.id
                );
                let data = json!({"id": f.id, "name": f.name, "bytes": f.data.len()});
                let what = phrase!("Made {name}", name = f.name.as_str());
                chat.files.push(f);
                Outcome::ran(&what, Vec::new(), result, data)
            }
            Err(why) => Outcome::failed(Phrase::plain(MAKE_FILE), why),
        }
    }

    fn file_made(&self, chat: &Chat, call: &AiToolCall) -> Result<MadeFile, String> {
        let input = &call.input;
        let format = input.get("format").and_then(Value::as_str).and_then(Format::parse).ok_or("`format` is csv, xlsx, docx or pdf")?;
        let name = made::file_name(input.get("name").and_then(Value::as_str).unwrap_or_default(), format);
        if chat.files.len() >= CHAT_FILES_MOST {
            return Err(format!("this chat holds {CHAT_FILES_MOST} files already: the person saves what they want, and begins another chat"));
        }
        let data = if format.is_table() {
            let sheets = input.get("sheets").cloned().unwrap_or(Value::Null);
            let table: made::Table = serde_json::from_value(json!({"sheets": sheets})).map_err(|e| format!("`sheets`: {e}"))?;
            made::write_table(format, &table)?
        } else {
            let text =
                json!({"title": input.get("title").cloned().unwrap_or(json!("")), "blocks": input.get("blocks").cloned().unwrap_or(json!([]))});
            let text: made::Text = serde_json::from_value(text).map_err(|e| format!("`title` and `blocks`: {e}"))?;
            match format {
                Format::Pdf => self.made_pdf(&text, name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem))?,
                _ => made::write_docx(&text)?,
            }
        };
        let held: usize = chat.files.iter().map(|f| f.data.len()).sum();
        if held.saturating_add(data.len()) > CHAT_FILES_BYTES_MOST {
            return Err(format!(
                "this chat's files would be over {} MB: the person saves what they want, and begins another chat",
                CHAT_FILES_BYTES_MOST >> 20
            ));
        }
        Ok(MadeFile {
            id: next_file_id(chat),
            call: call.id.clone(),
            name,
            mime: format.mime().into(),
            data,
            made: self.clock.now,
            accounts: chat.accounts.clone(),
            from: String::new(),
        })
    }

    /// The files `write_message` (or a loop's message) attaches, as `input` names them: the
    /// chat's own (`files`, by id) and those of messages the chat may read (`forward_files`), all
    /// together within the size a message's files may be. A file of the chat's named twice goes
    /// once: a message carries at most the chat's files and [`FORWARD_MOST`] forwarded, all of
    /// them named on its card.
    pub(in crate::session::ai::assistant) fn files_given(&mut self, chat: &Chat, input: &Value) -> Result<Vec<OutAttachment>, String> {
        let mut out = Vec::new();
        let ids = input.get("files").map(|v| v.as_array().ok_or("`files` is a list of the files' ids")).transpose()?;
        let mut given: Vec<&str> = Vec::new();
        for id in ids.into_iter().flatten() {
            let id = id.as_str().map(str::trim).ok_or("`files`: each is a file's id, as make_file gave it")?;
            if given.contains(&id) {
                continue;
            }
            given.push(id);
            let f = chat
                .files
                .iter()
                .find(|f| f.id == id)
                .ok_or_else(|| format!("there's no file {} in this chat", id.chars().take(40).collect::<String>()))?;
            for a in &f.accounts {
                self.readable_by(chat, a).map_err(|why| format!("{}: {why}", f.name))?;
            }
            out.push(OutAttachment { name: f.name.clone(), mime: f.mime.clone(), data: f.data.clone(), content_id: String::new() });
        }
        let forwards = input.get("forward_files").map(|v| v.as_array().ok_or("`forward_files` is a list of {id, name}")).transpose()?;
        let forwards = forwards.map(Vec::as_slice).unwrap_or_default();
        if forwards.len() > FORWARD_MOST {
            return Err(format!("`forward_files`: at most {FORWARD_MOST}"));
        }
        for f in forwards {
            out.push(self.file_forwarded(chat, f)?);
        }
        let total: usize = out.iter().map(|a| a.data.len()).sum();
        if total > crate::cmd::ATTACH_MAX {
            return Err(format!("the files are over {} MB together: too big for a message", crate::cmd::ATTACH_MAX >> 20));
        }
        Ok(out)
    }

    /// A file of a message the chat may read, `{id, name}` (with `index` too, where two have that
    /// name), copied from its source. Always by its name, and never another file than the one
    /// named: the card the person approves shows the names given (`draft_card.rs`).
    pub(in crate::session::ai::assistant) fn file_forwarded(&mut self, chat: &Chat, f: &Value) -> Result<OutAttachment, String> {
        let id = f.get("id").and_then(Value::as_str).ok_or("`forward_files`: each has the message's `id`")?;
        let index = f.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
        let name = f.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty());
        let name = name.ok_or("`forward_files`: each names the file (`name`, as read_message lists it)")?;
        let key = chat.message_named(id).ok_or("`forward_files`: `id` must be a message's id, as the tools give it")?;
        self.readable_by(chat, &key.account)?;
        let raw = self.body_raw(&key).ok_or("that message isn't downloaded: read it with read_message first")?;
        let files = mailcraft_mime::parse(&raw).map(|p| p.attachments).unwrap_or_default();
        let found = files.iter().find(|a| a.name == name && index.is_none_or(|i| a.index == i));
        let shown: String = name.chars().take(80).collect();
        let a = found.ok_or_else(|| match index {
            Some(i) => format!("that message's file {i} isn't {shown}: read_message names its files"),
            None => format!("that message has no file {shown}: read_message names its files"),
        })?;
        mailcraft_mime::attachment_out(&raw, a.index).ok_or_else(|| format!("{} couldn't be read from that message", a.name))
    }

    /// File `id` of chat `chat`: its name and bytes.
    pub fn assistant_file(&mut self, chat: &str, id: &str) -> Result<(String, Vec<u8>), crate::CmdError> {
        let c = self.assistant_chat(chat)?;
        let f = c.files.iter().find(|f| f.id == id).ok_or_else(|| crate::CmdError::Params(format!("there's no file {id} in that chat")))?;
        Ok((f.name.clone(), f.data.clone()))
    }
}
