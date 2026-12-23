//! The folders MailCraft's AI may save the chat's files into (fork issue 212, owner approved
//! 2026-12-21): each one the person picked with the system's folder picker (the window asks; the
//! command takes the folder it chose), kept as its full path with links resolved, and saved into
//! at once (Allowed) or asked each time (Ask), on a card naming each file, the folder and the path.
//! With none, nothing is saved. Adding one, and letting one save without asking, is the person's
//! alone (`agents::PERSON_ONLY`): an agent or a script granting a folder would ask no one.
//! Removing one only narrows what may be written, so an agent may ask to, as with Chrome's Forget.
//! The tool that saves is `assistant/tools/saving.rs`.
//!
//! What's saved into one is indexed, to be found beside the mail (fork issue 213,
//! `assistant/tools/documents.rs`). The files already in a folder are read only once the person
//! turns that on for it (`ai.saveFolderIndex`, off until then): reading what an agent never saved
//! is theirs alone to allow, as granting the folder is; turning it off only narrows what's read.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI settings";
/// The most folders granted.
pub const SAVE_FOLDERS_MOST: usize = 20;
/// The longest path kept, in bytes: longer is a damaged settings file's.
const PATH_MOST: usize = 4096;

/// How MailCraft's AI saves into a folder granted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveMode {
    /// Saved at once, the chat's card saying what was saved where.
    #[default]
    Allowed,
    /// A card for each call, naming each file, the folder and the path: saved once approved.
    Ask,
}

impl SaveMode {
    pub const ALL: [SaveMode; 2] = [SaveMode::Allowed, SaveMode::Ask];

    pub fn code(self) -> &'static str {
        match self {
            SaveMode::Allowed => "allowed",
            SaveMode::Ask => "ask",
        }
    }

    fn from_code(code: &str) -> Option<SaveMode> {
        SaveMode::ALL.into_iter().find(|m| m.code() == code)
    }

    pub fn is_default(&self) -> bool {
        *self == SaveMode::Allowed
    }
}

/// A folder granted: its id (from its path, so a folder removed and another added never take
/// each other's), its full path with links resolved, and how it's saved into.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SaveFolder {
    pub id: String,
    pub path: String,
    #[serde(skip_serializing_if = "SaveMode::is_default")]
    pub mode: SaveMode,
    /// The files already in it are indexed too, not only what MailCraft's AI saved there: off
    /// until the person turns it on (fork issue 213).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub index_existing: bool,
}

impl SaveFolder {
    /// The folder's own name, the last part of its path: what the model, the cards and the
    /// record are told, never the path (it names the person's own folders above it).
    pub fn name(&self) -> String {
        Path::new(&self.path).file_name().map_or_else(|| self.path.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// Its path as the person reads it: without the `\\?\` Windows puts before a path with its
    /// links resolved.
    pub fn shown(&self) -> &str {
        self.path.strip_prefix(r"\\?\").unwrap_or(&self.path)
    }
}

/// The id of the folder at `path`: 8 hex digits of its hash.
fn id_of(path: &str) -> String {
    let digest = Sha256::digest(path.as_bytes());
    digest.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// The folders granted as kept: at most [`SAVE_FOLDERS_MOST`], each with a path and the id it
/// gives (one edited by hand, or damaged, is left out).
pub(crate) fn folders_in<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SaveFolder>, D::Error> {
    let Value::Array(given) = Value::deserialize(d)? else { return Ok(Vec::new()) };
    let mut kept: Vec<SaveFolder> = Vec::new();
    for f in given.into_iter().filter_map(|v| serde_json::from_value::<SaveFolder>(v).ok()) {
        let whole = Path::new(&f.path).is_absolute() && f.path.len() <= PATH_MOST;
        if whole && f.id == id_of(&f.path) && !kept.iter().any(|k| k.id == f.id) && kept.len() < SAVE_FOLDERS_MOST {
            kept.push(f);
        }
    }
    Ok(kept)
}

/// The folders as the commands answer them.
pub(crate) fn folders_shown(s: &Session) -> Value {
    let folders: Vec<Value> = s
        .prefs
        .ai
        .save_folders
        .iter()
        .map(|f| json!({"id": f.id, "path": f.path, "name": f.name(), "mode": f.mode.code(), "indexExisting": f.index_existing, "documents": s.documents_of_folder(&f.id)}))
        .collect();
    json!({"folders": folders})
}

/// `path` with every link resolved, when it's a folder there.
fn folder_at(path: &str) -> Result<PathBuf, CmdError> {
    let given = Path::new(path.trim());
    if !given.is_absolute() {
        return Err(CmdError::Params("`path` is a folder's full path".into()));
    }
    let found = std::fs::canonicalize(given).map_err(|e| CmdError::Failed(format!("{}: {e}", given.display())))?;
    if !found.is_dir() {
        return Err(CmdError::Params(format!("{} isn't a folder", given.display())));
    }
    Ok(found)
}

impl Session {
    /// MailCraft's own folders (its data, and its data files' folder), links resolved: never a
    /// folder granted, nor one saved into.
    pub(crate) fn own_data_folders(&self) -> Vec<PathBuf> {
        let own = self.store.as_ref().map(|s| s.own_folders()).unwrap_or_default();
        own.iter().map(|f| std::fs::canonicalize(f).unwrap_or_else(|_| f.clone())).collect()
    }

    /// `ai.saveFolderAdd`: the folder the window's picker gave, granted (saved into at once).
    fn save_folder_add(&mut self, v: &Value) -> CmdResult {
        let found = folder_at(p::req_str(v, "path")?)?;
        if found.parent().is_none() {
            return Err(CmdError::Params("a whole drive can't be granted: choose a folder on it".into()));
        }
        if self.own_data_folders().iter().any(|own| found.starts_with(own)) {
            return Err(CmdError::Params("that folder is in MailCraft's own data: choose another".into()));
        }
        let path = found.to_string_lossy().into_owned();
        if path.len() > PATH_MOST {
            return Err(CmdError::Params("that folder's path is too long".into()));
        }
        let folders = &self.prefs.ai.save_folders;
        let id = id_of(&path);
        if folders.iter().any(|f| f.path == path) {
            return Err(CmdError::Params(format!("{path} is granted already")));
        }
        if folders.len() >= SAVE_FOLDERS_MOST {
            return Err(CmdError::Params(format!("at most {SAVE_FOLDERS_MOST} folders are granted: remove one first")));
        }
        // Two paths whose ids are the same (one in four billion): the second can't be told apart.
        if folders.iter().any(|f| f.id == id) {
            return Err(CmdError::Params("a folder granted already has that folder's id: remove it first".into()));
        }
        let added = SaveFolder { id, path, mode: SaveMode::Allowed, index_existing: false };
        self.prefs.ai.save_folders = folders.iter().cloned().chain([added]).collect();
        Ok(folders_shown(self))
    }

    /// The folder granted that `v.folder` names, by its id: its place in the list.
    fn save_folder_named(&self, v: &Value) -> Result<usize, CmdError> {
        let id = p::req_str(v, "folder")?;
        self.prefs.ai.save_folders.iter().position(|f| f.id == id).ok_or_else(|| CmdError::Params("no folder granted has that id".into()))
    }
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.saveFolderAdd", "Let MailCraft's AI save files into a folder", WHERE, |s, v| s.save_folder_add(v))
            .params(r#"{"path": string (a folder's full path, as the system's folder picker gave it)} (saved into at once; ai.saveFolderMode makes it ask each time)"#),
        CommandSpec::new("ai.saveFolderMode", "Choose whether MailCraft's AI asks before saving into a folder", WHERE, |s, v| {
            let at = s.save_folder_named(v)?;
            let mode = p::req_str(v, "mode").ok().and_then(SaveMode::from_code).ok_or_else(|| CmdError::Params("`mode`: allowed or ask".into()))?;
            let folders = s.prefs.ai.save_folders.iter().enumerate().map(|(n, f)| if n == at { SaveFolder { mode, ..f.clone() } } else { f.clone() });
            s.prefs.ai.save_folders = folders.collect();
            Ok(folders_shown(s))
        })
        .params(r#"{"folder": string (its id), "mode": "allowed"|"ask"} (allowed: saved into at once; ask: a card for each, naming the file, the folder and the path)"#),
        CommandSpec::new("ai.saveFolderIndex", "Choose whether the files already in a folder are indexed for MailCraft's AI", WHERE, |s, v| {
            let at = s.save_folder_named(v)?;
            let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on`: true or false".into()))?;
            let folders = s.prefs.ai.save_folders.iter().enumerate().map(|(n, f)| if n == at { SaveFolder { index_existing: on, ..f.clone() } } else { f.clone() });
            s.prefs.ai.save_folders = folders.collect();
            // On: its files are looked through from the next tick. Off: what was read of the
            // files MailCraft's AI didn't save there is forgotten.
            s.documents_folders_changed();
            Ok(folders_shown(s))
        })
        .params(r#"{"folder": string (its id), "on": bool} (on: the files already there are read on this computer and found beside the mail, within the most MailCraft indexes; off, as at first: only what its AI saved there. Nothing is sent anywhere by indexing)"#),
        CommandSpec::new("ai.saveFolderLook", "Look through the folders' files again for MailCraft's AI", WHERE, |s, _| {
            s.documents_look_again();
            Ok(folders_shown(s))
        })
        .params(r#"{} (the folders granted are looked through again from now, a step at a time: what changed is read again, what's gone is forgotten. Only what's indexed already, or in a folder whose files are indexed, is read)"#),
        CommandSpec::new("ai.saveFolderRemove", "Stop MailCraft's AI saving files into a folder", WHERE, |s, v| {
            let at = s.save_folder_named(v)?;
            s.prefs.ai.save_folders = s.prefs.ai.save_folders.iter().enumerate().filter(|(n, _)| *n != at).map(|(_, f)| f.clone()).collect();
            // What was indexed of it is forgotten: nothing is read where nothing is granted.
            s.documents_folders_changed();
            Ok(folders_shown(s))
        })
        .params(r#"{"folder": string (its id)} (nothing saved there is touched; what was indexed of it is forgotten)"#),
    ]
}
