//! What MailCraft's AI filed as messages, kept with its data (`ai-filed.json`): for each
//! document, its account, the source's slug and the item's id there, a hash of the file, the
//! folder it went into, its message's Message-ID and when. Never the file's name, its subject
//! nor what it says.
//!
//! This list, not the folder, says whether an item was filed already. A message says nothing
//! MailCraft can trust of itself (anyone can send one with the header), a filed one the person
//! moved to another folder is still filed, and one a server hasn't listed yet is too. The same
//! item is known by its source and id, or, whatever it's called this time, by its bytes.
//!
//! It's also what lets Undo delete a message: only one listed here, that still has the address
//! filed documents are from. An Undo record naming any other message removes nothing.

use serde::{Deserialize, Serialize};

use super::*;
use crate::CmdError;
use crate::session::Filed as FiledSaid;

/// The file the list is kept in.
const FILED_DOC: &str = "ai-filed.json";
/// The most documents remembered: the oldest go first.
const FILED_MOST: usize = 5_000;
/// How long after it was filed a server's folder may not list a message yet, in seconds.
const LISTED_WITHIN: i64 = 120;

/// One document filed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::session::ai::assistant) struct FiledEntry {
    pub(super) account: String,
    /// The source's slug (`postscan-mail`), and its name as it was given.
    pub(super) source: String,
    pub(super) name: String,
    /// The item's id at the source; empty: it gave none.
    pub(super) id: String,
    /// The file's SHA-256, its first 16 bytes in hex.
    pub(super) hash: String,
    pub(super) folder: String,
    pub(super) message_id: String,
    pub(super) at: i64,
    /// In the folder: at once on this computer, on a server once it says so.
    pub(super) done: bool,
    /// Its line in the record of what went where, while its server's answer is awaited.
    #[serde(skip)]
    pub(super) line: Option<u64>,
}

/// The list as it runs.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct FiledKept {
    entries: Vec<FiledEntry>,
    changed: bool,
    /// The file couldn't be read: it isn't saved over.
    unread: bool,
}

/// A message MailCraft's AI filed, as the reading pane says it: the source's name, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiledMark {
    pub source: String,
    pub at: i64,
}

impl FiledKept {
    /// The document of `account` that is the same item: from source `slug` with id `id`, or
    /// with the same bytes (`hash`).
    pub(super) fn before(&self, account: &str, slug: &str, id: &str, hash: &str) -> Option<&FiledEntry> {
        self.entries.iter().find(|e| e.account == account && ((!id.is_empty() && e.source == slug && e.id == id) || e.hash == hash))
    }

    pub(super) fn add(&mut self, entry: FiledEntry) {
        self.entries.push(entry);
        let over = self.entries.len().saturating_sub(FILED_MOST);
        self.entries.drain(..over);
        self.changed = true;
    }

    fn by_message(&self, account: &str, message_id: &str) -> Option<&FiledEntry> {
        let id = mailcraft_model::thread::norm_id(message_id);
        self.entries.iter().find(|e| e.account == account && !id.is_empty() && mailcraft_model::thread::norm_id(&e.message_id) == id)
    }

    fn forget(&mut self, account: &str, message_id: &str) -> Option<FiledEntry> {
        let id = mailcraft_model::thread::norm_id(message_id);
        let at = self.entries.iter().position(|e| e.account == account && mailcraft_model::thread::norm_id(&e.message_id) == id)?;
        self.changed = true;
        Some(self.entries.remove(at))
    }
}

impl Session {
    /// Whether message `m` is one MailCraft's AI filed here, for the reading pane to say so:
    /// by this computer's own list, never by what the message says of itself.
    pub fn filed_by_ai(&self, m: &mailcraft_model::Summary) -> Option<FiledMark> {
        if !mailcraft_mime::is_filed_address(&m.from.email) {
            return None;
        }
        self.ai.assistant.filed.by_message(&m.key.account, &m.message_id).map(|e| FiledMark { source: e.name.clone(), at: e.at })
    }

    /// The list, as the last run left it: a damaged file is set aside, and not written over.
    /// What a server hadn't answered for as MailCraft closed never got there: no job outlives it.
    pub(crate) fn load_filed(&mut self) {
        let Some(store) = self.store.clone() else { return };
        match store.load_doc::<Vec<FiledEntry>>(FILED_DOC) {
            Ok(read) => {
                let kept: Vec<FiledEntry> = read.into_iter().filter(|e| e.done && !e.message_id.is_empty()).collect();
                let skip = kept.len().saturating_sub(FILED_MOST);
                self.ai.assistant.filed.entries = kept.into_iter().skip(skip).collect();
            }
            Err(e) => {
                log::warn!("the list of what MailCraft's AI filed couldn't be read: {e}");
                self.ai.assistant.filed.unread = true;
            }
        }
    }

    /// The list saved, once it changed.
    pub(crate) fn save_filed(&mut self) {
        let f = &mut self.ai.assistant.filed;
        if !f.changed || f.unread {
            return;
        }
        f.changed = false;
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(FILED_DOC, &self.ai.assistant.filed.entries)
        {
            log::warn!("the list of what MailCraft's AI filed couldn't be saved: {e}");
        }
    }

    /// An account gone: what was filed in it is no one's to remember.
    pub(crate) fn filed_forget_account(&mut self, account: &str) {
        let f = &mut self.ai.assistant.filed;
        let had = f.entries.len();
        f.entries.retain(|e| e.account != account);
        f.changed |= f.entries.len() != had;
    }

    /// The network layer's answer ([`mailcraft_model::Event::MadeFiled`]): those in the folder
    /// are filed; those that aren't are forgotten, to be filed again, and said to the person.
    pub(crate) fn made_filed(&mut self, account: &str, folder: &str, done: Vec<String>, failed: Vec<(String, String)>) {
        for id in done {
            let line = {
                let f = &mut self.ai.assistant.filed;
                let at = f.entries.iter().position(|e| e.account == account && e.message_id == id);
                at.and_then(|at| {
                    f.changed = true;
                    let e = f.entries.get_mut(at)?;
                    e.done = true;
                    e.line.take()
                })
            };
            if let Some(line) = line {
                self.ai_settle(line, "filed", 0);
            }
        }
        let mut said = Vec::new();
        for (id, why) in failed {
            let Some(e) = self.ai.assistant.filed.forget(account, &id) else { continue };
            if let Some(line) = e.line {
                self.ai_settle(line, "failed", 0);
            }
            said.push((e.name, why));
        }
        if !said.is_empty() && self.filed.len() < 100 {
            self.filed.push(FiledSaid { account: account.to_string(), folder: folder.to_string(), added: 0, failed: said });
        }
    }

    /// Documents MailCraft's AI filed in `folder` of `account` at `at`, by their messages'
    /// Message-IDs, deleted again (Undo). Only messages this computer's list says it filed
    /// there, still from the address filed documents are from: a record naming any other
    /// message deletes nothing. Refused, with whether to try again: a server's folder may not
    /// list them yet, for a couple of minutes.
    pub(crate) fn filed_back(&mut self, account: &str, folder: &str, message_ids: &[String], at: i64) -> Result<Value, (CmdError, bool)> {
        let failed = |why: &str| CmdError::Failed(why.to_string());
        let ours: Vec<String> = message_ids
            .iter()
            .filter(|id| self.ai.assistant.filed.by_message(account, id).is_some_and(|e| e.folder == folder))
            .map(|id| mailcraft_model::thread::norm_id(id))
            .collect();
        if ours.is_empty() {
            return Err((failed("MailCraft's AI filed nothing there that's still listed as its own, so nothing is deleted"), false));
        }
        if self.folder(account, folder).is_none() {
            return Err((failed("the folder isn't there any more, so what was filed is left as it is"), false));
        }
        self.import_holds(account).map_err(|e| (e, true))?;
        self.folders_ready(&[(account.to_string(), folder.to_string())]).map_err(|e| (e, true))?;
        let there: Vec<(MessageKey, String)> = self
            .folder_state(account, folder)
            .messages
            .iter()
            .map(|m| (m, mailcraft_model::thread::norm_id(&m.message_id)))
            .filter(|(m, id)| mailcraft_mime::is_filed_address(&m.from.email) && ours.contains(id))
            .map(|(m, id)| (m.key.clone(), id))
            .collect();
        if there.is_empty() {
            let server = self.account(account).is_some_and(|a| !a.is_local());
            let pending = ours.iter().any(|id| self.ai.assistant.filed.by_message(account, id).is_some_and(|e| !e.done));
            if server && (pending || self.clock.now.saturating_sub(at) < LISTED_WITHIN) {
                return Err((failed("it's still being filed; try Undo again in a moment"), true));
            }
            return Err((failed("what was filed isn't in that folder any more, so it's left as it is"), false));
        }
        let (keys, gone): (Vec<MessageKey>, Vec<String>) = there.into_iter().unzip();
        let removed = keys.len();
        self.apply_op_checked(account, mailcraft_model::Op::Expunge { keys }).map_err(|e| (CmdError::Failed(e), false))?;
        // One the person moved elsewhere since stays theirs, and stays filed.
        for id in &gone {
            self.ai.assistant.filed.forget(account, id);
        }
        Ok(json!({ "undone": "filed", "removed": removed }))
    }
}
