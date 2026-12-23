//! `save_to_folder` (fork issue 212, owner approved 2026-12-21): files the chat holds (those
//! `make_file` made and `chrome_download` brought, `made.rs`) saved into a folder the person
//! granted in AI settings (`settings/folders.rs`), at paths inside it the model chooses, several
//! in one call (filing a run of scanned letters is one call, not one Save As each). Saved at once,
//! or, where the person set the folder to ask, proposed on a card naming each file, the folder
//! and the path, and saved once approved. How the file is placed and written is `saving/disk.rs`.
//!
//! Never in a run arriving mail started, by a helper, under a skill that only reads, nor with no
//! folder granted; a kept script's call is the model's own, with the same grants and refusals.
//! The model is told the folders by id and own name, never their full paths; it's given back
//! each file's path inside the folder and its size, never what's in it. The record keeps the
//! folder's own name, the size, what for and how it went: never the file's name nor its path.
//!
//! What's saved is indexed as it's saved, with where it's from (the call's `source`, each file's
//! `id` there and `date`; with no source named, where the file itself came from), so the
//! assistant finds it again beside the mail (fork issue 213, `documents.rs`).
//!
//! Which accounts' mail a file holds doesn't stop it being saved (unlike attaching it to a
//! message, `made.rs`): saving sends nothing anywhere, not to a model nor off this computer. The
//! bytes stay on it, in a folder the person chose, and the model learns nothing it didn't make or
//! download itself. Their mail reaches no one it couldn't before.

use std::path::{Path, PathBuf};

use mailcraft_model::{AiTool, AiToolCall};
use serde_json::{Value, json};

use super::super::*;
use super::Outcome;
use super::documents::Origin;
use super::made::{CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, MadeFile};
use super::size_text;
use crate::{AiLogEntry, SaveFolder, SaveMode, Session};

mod disk;
#[cfg(test)]
mod tests;

/// The tool's name.
pub(in crate::session::ai::assistant) const SAVE_TO_FOLDER: &str = "save_to_folder";
/// What the record says a save was for.
const SAVE_PURPOSE: &str = "save to folder";
/// The most characters of a folder's own name the model is told.
const NAME_CHARS: usize = 80;
/// Types of files that run code, whatever their names say.
const RUNNABLE_TYPES: [&str; 8] = [
    "application/x-msdownload",
    "application/x-dosexec",
    "application/x-executable",
    "application/x-mach-binary",
    "application/x-sh",
    "application/x-shellscript",
    "application/x-msi",
    "application/vnd.microsoft.portable-executable",
];

/// `save_to_folder` as the model is told it, naming the folders granted.
pub(in crate::session::ai::assistant) fn tool(folders: &[SaveFolder]) -> AiTool {
    let listed: Vec<String> = folders
        .iter()
        .map(|f| {
            let how = match f.mode {
                SaveMode::Allowed => "saved at once",
                SaveMode::Ask => "the person approves each call",
            };
            format!("{} “{}” ({how})", f.id, f.name().chars().take(NAME_CHARS).collect::<String>())
        })
        .collect();
    let first = folders.first().map_or("a1b2c3d4", |f| f.id.as_str());
    AiTool {
        name: SAVE_TO_FOLDER.into(),
        description: format!(
            "Save this chat's files into a folder the person granted: those make_file made or chrome_download brought, by id, each at a path inside the folder that you choose. Subfolders are made; a name already there gets a number (name (2).pdf), nothing is written over, and nothing is opened. Name each from what it is, with the date first. Save several in one call. Gives each one's path and size. find_messages finds them again: give their source and ids. Folders: {}. Example: {{\"folder\": \"{first}\", \"source\": \"PostScan Mail\", \"files\": [{{\"file\": \"f1\", \"path\": \"2026/American Express/2026-12-17_American-Express_197299.pdf\", \"id\": \"197299\"}}]}}.",
            listed.join(", ")
        ),
        schema: json!({"type": "object", "properties": {
            "folder": {"type": "string", "description": "The folder's id, from the list"},
            "source": {"type": "string", "description": "Where they're from (PostScan Mail)"},
            "files": {"type": "array", "minItems": 1, "maxItems": CHAT_FILES_MOST, "items": {"type": "object", "properties": {
                "file": {"type": "string", "description": "The file's id in this chat (f1)"},
                "path": {"type": "string", "description": "Where in the folder: subfolders, then the file's name"},
                "id": {"type": "string", "description": "Its id at the source"},
                "date": {"type": "string", "description": "Its day: YYYY-MM-DD"}},
                "required": ["file", "path"], "additionalProperties": false}}},
            "required": ["folder", "files"], "additionalProperties": false}),
    }
}

/// Whether a file runs code: by its name (an extension that runs), its type, or its first bytes
/// (a program, or a script that names what runs it).
fn runnable(names: &[&str], mime: &str, data: &[u8]) -> bool {
    let program =
        [&b"MZ"[..], b"\x7fELF", b"\xfe\xed\xfa\xce", b"\xfe\xed\xfa\xcf", b"\xce\xfa\xed\xfe", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"#!"];
    names.iter().any(|n| mailcraft_mime::runs_code(n))
        || RUNNABLE_TYPES.contains(&mime.trim().to_ascii_lowercase().as_str())
        || program.iter().any(|m| data.starts_with(m))
}

/// What a model given `tools` is told of saving: that the chat's files reach the person's disk
/// through the folders granted, where it has the tool.
pub(in crate::session::ai::assistant) fn saving_said(tools: &[AiTool]) -> &'static str {
    if tools.iter().any(|t| t.name == SAVE_TO_FOLDER) {
        "\nFiles you make or download stay in this chat until the person attaches or saves them: save_to_folder saves them into the folders the person granted, several in one call, each named from what it is."
    } else {
        ""
    }
}

/// One file a call asks to save: the chat's file, the names inside the folder it goes at, and
/// what the call says of where it's from (the item's id at its source, and its day as written).
struct Asked<'a> {
    file: &'a MadeFile,
    parts: Vec<String>,
    item: String,
    day: String,
}

/// The folder granted `input.folder` names: by its id, or (as a small model may write it) by its
/// own name where only one has it.
fn folder_of(folders: &[SaveFolder], input: &Value) -> Result<SaveFolder, String> {
    let given = input.get("folder").and_then(Value::as_str).map(str::trim).unwrap_or_default();
    if given.is_empty() {
        return Err("give `folder`: a folder's id, from save_to_folder's list".into());
    }
    if let Some(f) = folders.iter().find(|f| f.id == given) {
        return Ok(f.clone());
    }
    match folders.iter().filter(|f| f.name().eq_ignore_ascii_case(given)).collect::<Vec<_>>().as_slice() {
        [one] => Ok((*one).clone()),
        _ => Err(format!("no folder granted is `{}`: save_to_folder lists them by id", given.chars().take(40).collect::<String>())),
    }
}

/// The files `input.files` asks to save, each one of `chat`'s with a path checked.
fn files_of<'a>(chat: &'a Chat, input: &Value) -> Result<Vec<Asked<'a>>, String> {
    let given = input.get("files").and_then(Value::as_array).filter(|l| !l.is_empty());
    let given = given.ok_or("give `files`: a list of {file, path}, the file's id in this chat and where in the folder it goes")?;
    if given.len() > CHAT_FILES_MOST {
        return Err(format!("`files`: at most {CHAT_FILES_MOST} in one call"));
    }
    let mut asked = Vec::new();
    for item in given {
        let id = item.get("file").and_then(Value::as_str).map(str::trim).ok_or("`files`: each has `file`, the file's id in this chat")?;
        let file = chat
            .files
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| format!("there's no file {} in this chat", id.chars().take(40).collect::<String>()))?;
        let path = item.get("path").and_then(Value::as_str).ok_or_else(|| format!("{id}: give `path`, where in the folder it goes"))?;
        let parts = disk::parts_of(path).map_err(|why| format!("{id}: {why}"))?;
        if file.data.len() > CHAT_FILES_BYTES_MOST {
            return Err(format!("{id} is over {} MB", CHAT_FILES_BYTES_MOST >> 20));
        }
        let said = |k: &str| item.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        asked.push(Asked { file, parts, item: said("id"), day: said("date") });
    }
    Ok(asked)
}

/// What a card asking to save says: each file by its name, the folder and the path.
fn asked_line(folder: &SaveFolder, asked: &[Asked]) -> Phrase {
    let name = folder.name();
    match asked {
        [one] => {
            phrase!("Save {file} in the folder {folder} as {path}", file = one.file.name.as_str(), folder = name.as_str(), path = one.parts.join("/"))
        }
        many => {
            let files: Vec<String> = many.iter().map(|a| format!("{} → {}", a.file.name, a.parts.join("/"))).collect();
            phrase!("Save {count} files in the folder {folder}: {files}", count = many.len(), folder = name.as_str(), files = files.join("; "))
        }
    }
}

impl Session {
    /// Why `chat` may not save files into folders now; none when it may.
    pub(in crate::session::ai::assistant) fn saving_refused(&self, chat: &Chat) -> Option<String> {
        if chat.started_by_mail {
            return Some(format!("{SAVE_TO_FOLDER} isn't given to a run arriving mail started"));
        }
        if chat.helper.is_some() {
            return Some("a helper doesn't save files: the chat that started it does".into());
        }
        if let Some(whose) = self.reads_only_whose(chat) {
            return Some(format!("{whose}: nothing is saved under it"));
        }
        if self.prefs.ai.save_folders.is_empty() {
            return Some("no folder is granted: the person adds one in AI settings › Always allowed, or saves the file from the chat".into());
        }
        // Its agent's folders alone, of those the settings hold (`kept/agents/granting.rs`).
        if self.folders_granted(chat).is_empty() {
            return Some(self.folders_ungranted(chat));
        }
        None
    }

    /// `save_to_folder`, for `chat`, when it may save: told the folders its agent is granted.
    pub(in crate::session::ai::assistant) fn saving_offered(&self, chat: &Chat) -> Vec<AiTool> {
        if self.saving_refused(chat).is_none() { vec![tool(&self.folders_granted(chat))] } else { Vec::new() }
    }

    /// The folder `input` names, one `chat`'s agent is granted as things are now; or why not,
    /// said of the agent where the settings hold it and the agent isn't granted it.
    fn folder_for(&self, chat: &Chat, input: &Value) -> Result<SaveFolder, String> {
        let given = input.get("folder").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        folder_of(&self.folders_granted(chat), input).map_err(|why| self.folder_ungranted(chat, given).unwrap_or(why))
    }

    /// `save_to_folder`'s `call` in `chat`: saved at once, or proposed where the folder asks
    /// each time; or why not.
    pub(in crate::session::ai::assistant) fn tool_save_to_folder(&mut self, chat: &Chat, call: &AiToolCall) -> Outcome {
        let what = phrase!("Save files in a folder");
        if let Some(why) = self.saving_refused(chat) {
            return Outcome::failed(what, why);
        }
        let folder = match self.folder_for(chat, &call.input) {
            Ok(f) => f,
            Err(why) => return Outcome::failed(what, why),
        };
        let asked = match files_of(chat, &call.input) {
            Ok(a) => a,
            Err(why) => return Outcome::failed(what, why),
        };
        if folder.mode == SaveMode::Ask {
            return Outcome::Proposed { what: asked_line(&folder, &asked), messages: Vec::new() };
        }
        self.saved(&folder, &asked, &call.input)
    }

    /// The person approved `call`, `save_to_folder`'s in `chat`: saved, checked again as it is
    /// now (the folder still granted, the files still the chat's); or why not.
    pub(in crate::session::ai::assistant) fn save_approved(&mut self, chat: &Chat, call: &AiToolCall) -> (RunState, String) {
        if let Some(why) = self.saving_refused(chat) {
            return (RunState::Failed, why);
        }
        let asked = self.folder_for(chat, &call.input).and_then(|f| files_of(chat, &call.input).map(|a| (f, a)));
        let (folder, asked) = match asked {
            Ok(a) => a,
            Err(why) => return (RunState::Failed, why),
        };
        match self.saved(&folder, &asked, &call.input) {
            Outcome::Ran { result, .. } => (RunState::Done, result),
            Outcome::Failed { result, .. } => (RunState::Failed, result),
            _ => (RunState::Failed, "it couldn't be saved".into()),
        }
    }

    /// Where the file `a` asks to save is from, as `input` says it: the source the call names
    /// with the item's id and day; with none named, where the file itself came from.
    fn origin_of(&self, input: &Value, a: &Asked) -> Origin {
        let source = input.get("source").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        // A day alone: its noon, so it's that day wherever it's read (as a filed message's).
        let date = crate::session::pim::parse_local(&a.day, &self.clock)
            .map(|(at, day)| if day { self.clock.utc(at.saturating_add(12 * 3600)) } else { at });
        let date = date.map(|at| at.clamp(0, self.clock.now));
        if source.is_empty() { Origin::of_file(&a.file.from, &a.item, date) } else { Origin::named(source, &a.item, date) }
    }

    /// `asked` saved in `folder`, each file on its own, each in the record: what was saved and
    /// what wasn't, for the model and a script. What's saved is indexed as it's saved
    /// (`documents.rs`): on this computer, asking no model.
    fn saved(&mut self, folder: &SaveFolder, asked: &[Asked], input: &Value) -> Outcome {
        let root = PathBuf::from(&folder.path);
        let own = self.own_data_folders();
        let name = folder.name();
        let (mut saved, mut failed, mut lines) = (Vec::new(), Vec::new(), Vec::new());
        let mut indexed_bytes = 0u64;
        for a in asked {
            let placed = disk::place(&root, &a.parts, &a.file.data, &own);
            self.ai_record(AiLogEntry {
                at: self.clock.now,
                purpose: SAVE_PURPOSE.into(),
                server: name.clone(),
                sent: u64::try_from(a.file.data.len()).unwrap_or(u64::MAX),
                outcome: if placed.is_ok() { "saved" } else { "failed" }.into(),
                ..AiLogEntry::default()
            });
            match placed {
                Ok(p) => {
                    let saved_name = p.path.rsplit('/').next().unwrap_or_default().to_string();
                    let runs = runnable(&[a.file.name.as_str(), saved_name.as_str()], &a.file.mime, &a.file.data);
                    crate::cmd::mark_from_internet(&root.join(Path::new(&p.path)), &a.file.data);
                    let origin = self.origin_of(input, a);
                    let document = self.document_saved(folder, &p.path, &a.file.data, &origin);
                    if document.is_some() {
                        indexed_bytes = indexed_bytes.saturating_add(u64::try_from(p.bytes).unwrap_or(u64::MAX));
                    }
                    let mut line = format!("- {} → {} ({})", a.file.id, p.path, size_text(p.bytes));
                    if p.renamed {
                        line.push_str(": its name was taken, so a number was added");
                    }
                    if runs {
                        line.push_str(": it could run a program, so it was saved without permission to run, and not opened");
                    }
                    if let Some(id) = &document {
                        line.push_str(&format!(": found again as document {id}"));
                    }
                    lines.push(line);
                    saved
                        .push(json!({"file": a.file.id, "path": p.path, "bytes": p.bytes, "renamed": p.renamed, "runs": runs, "document": document}));
                }
                Err(why) => {
                    lines.push(format!("- {}: not saved: {why}", a.file.id));
                    failed.push(json!({"file": a.file.id, "why": why}));
                }
            }
        }
        if indexed_bytes > 0 {
            self.ai_record(AiLogEntry {
                at: self.clock.now,
                purpose: super::documents::INDEX_PURPOSE.into(),
                server: name.clone(),
                sent: indexed_bytes,
                outcome: "indexed".into(),
                ..AiLogEntry::default()
            });
        }
        let head = format!("In the folder {} ({}):", name, folder.id);
        let result = format!("{head}\n{}", lines.join("\n"));
        let data = json!({"folder": folder.id, "saved": saved, "failed": failed});
        match (saved.len(), asked) {
            (0, _) => Outcome::failed(phrase!("Save files in a folder"), result),
            (_, [one]) => {
                let path = one.parts.join("/");
                let path = saved.first().and_then(|s| s["path"].as_str()).map_or(path, str::to_string);
                Outcome::ran(phrase!("Saved {path} in the folder {folder}", path = path, folder = name.as_str()), Vec::new(), result, data)
            }
            (n, _) => {
                Outcome::ran(phrase!("Saved {count} files in the folder {folder}", count = n, folder = name.as_str()), Vec::new(), result, data)
            }
        }
    }
}
