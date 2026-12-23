//! Documents in the assistant's tools, beside the mail: `find_messages` ranks them for a
//! search's words, `grep_messages` looks for its pattern in what they say, `everything_with`
//! lists those naming the person's address, and `read_file` reads one by its id (from its file,
//! checked again as it's read, so by its pages and past what the index keeps). Each is given
//! with its id (`s0123456789`, a link the window opens its folder by), its path inside its
//! folder, the folder's own name, its source and the item's id there.
//!
//! Who may be given them ([`Session::documents_for`]): a document has no account, so it's taken
//! as mail of every account, and goes only to a model that every account's mail may go to
//! (an account kept from MailCraft's AI keeps them from every model; one let go to local models
//! alone keeps them from the others). Given, every account's mail is in the chat from then on,
//! so what the chat may do next is weighed as if it held them all. Never in a run arriving mail
//! started, and only of the folders the chat's agent is granted.

use mailcraft_mime::FileCaps;
use regex::Regex;
use serde_json::{Value, json};

use super::super::Outcome;
use super::super::files::{no_text, piece, piece_asked, size_text};
use super::book::{DocKind, Document};
use super::disk::{self, Read1};
use super::rank;
use crate::session::ai::AiProfile;
use crate::session::ai::assistant::Chat;
use crate::session::ai::assistant::links::{Found, LINK};
use crate::{SaveFolder, Session};
use mailcraft_model::phrase;

/// The most documents a search gives beside the mail, and the most lines given of one grep
/// found, each at most so many characters.
const FOUND_MOST: usize = 10;
const GREP_LINES: usize = 3;
const LINE_CHARS: usize = 200;
/// The most of a folder's own name given, in characters.
const NAME_CHARS: usize = 80;

/// Whether `name` is a document's id as the tools give it (`s` and ten hex digits), or its link.
pub(in crate::session::ai::assistant) fn is_document_id(name: &str) -> bool {
    let name = name.trim();
    let name = name.strip_prefix(LINK).unwrap_or(name);
    name.len() == 11 && name.starts_with('s') && name.chars().skip(1).all(|c| c.is_ascii_hexdigit())
}

/// What a model that may be given documents is told of them.
fn documents_said() -> &'static str {
    "\nfind_messages and grep_messages also give the documents in the folders the person granted, beside the mail: saved scans, statements and other files, each with an id (like s0123456789), its path, its source and the item's id there. read_file reads one by its id; look_at_files looks at one that's a picture or a scan. Link to one as to a message: [its name](mailcraft:s0123456789)."
}

/// Why a chat is given no documents: with nothing to say (there are none for it), or said.
pub(in crate::session::ai::assistant) enum NoDocuments {
    Quiet,
    Said(String),
}

/// Documents found, for a tool's answer: a line each, each as a script has it, and each as
/// what the chat has seen (its links open them).
#[derive(Default)]
pub(in crate::session::ai::assistant) struct DocsFound {
    pub lines: Vec<String>,
    pub data: Vec<Value>,
    pub found: Vec<Found>,
    /// How many there were in all.
    pub total: usize,
}

impl DocsFound {
    pub(in crate::session::ai::assistant) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The lines under their heading, for the end of a search's answer.
    pub(in crate::session::ai::assistant) fn section(&self, heading: &str) -> Vec<String> {
        if self.is_empty() {
            return Vec::new();
        }
        let more = if self.total > self.data.len() { format!(", the {} best", self.data.len()) } else { String::new() };
        let mut out =
            vec![format!("\n{heading} ({} found{more}; read_file reads one by its id, look_at_files looks at a picture or a scan):", self.total)];
        out.extend(self.lines.iter().cloned());
        out
    }
}

impl Session {
    /// The folders whose documents `chat` may be given, asked of `profile`; or why none.
    pub(in crate::session::ai::assistant) fn documents_for(&self, chat: &Chat, profile: &AiProfile) -> Result<Vec<SaveFolder>, NoDocuments> {
        if self.ai.assistant.documents.book.is_empty() {
            return Err(NoDocuments::Quiet);
        }
        if chat.started_by_mail {
            return Err(NoDocuments::Said("documents aren't given to a run arriving mail started".into()));
        }
        let folders = self.folders_granted(chat);
        if folders.is_empty() {
            return Err(NoDocuments::Quiet);
        }
        // A document is taken as mail of every account: the model must be allowed them all.
        let every = self.accounts.iter().all(|a| self.prefs.ai.allows(profile, Some(&a.config.id)));
        if !every || (self.accounts.is_empty() && !self.prefs.ai.allows(profile, None)) {
            return Err(NoDocuments::Said(format!(
                "the documents in the folders granted aren't given to {}: a document is taken as mail of every account, and not every account's mail may go to this model (the person decides that in AI settings › Accounts)",
                profile.name
            )));
        }
        Ok(folders)
    }

    /// What `profile` is told of documents in `chat`, where it may be given some.
    pub(in crate::session::ai::assistant) fn documents_told(&self, chat: &Chat, profile: &AiProfile) -> &'static str {
        if self.documents_for(chat, profile).is_ok() { documents_said() } else { "" }
    }

    /// Documents were given to `chat`: every account's mail is in it from now on.
    fn documents_held(&self, chat: &mut Chat) {
        for a in &self.accounts {
            chat.holds(&a.config.id);
        }
    }

    /// A document found, in a line (its id first, as the tools take it) and as a script has it.
    fn document_row(&self, doc: &Document, folder: &SaveFolder, said: &str) -> (String, Value) {
        let when = mailcraft_model::dates::full_time(doc.date, &self.clock);
        let folder_name: String = folder.name().chars().take(NAME_CHARS).collect();
        let source = if doc.source_name.is_empty() { doc.source.as_str() } else { doc.source_name.as_str() };
        let item = if doc.source_id.is_empty() { String::new() } else { format!(", id {}", doc.source_id) };
        let pages = doc.pages.map(|n| format!(", {n} page{}", if n == 1 { "" } else { "s" })).unwrap_or_default();
        let size = size_text(usize::try_from(doc.size).unwrap_or(usize::MAX));
        let said_part = if said.is_empty() { String::new() } else { format!(" | {said}") };
        let line = format!(
            "[{}] document | {when} | {} | folder “{folder_name}” | source: {source}{item} | {}{pages}, {size}{said_part}",
            doc.id,
            doc.path,
            doc.kind.name()
        );
        let data = json!({
            "id": doc.id, "document": true, "folder": doc.folder, "folderName": folder_name, "path": doc.path, "name": doc.name(),
            "source": doc.source, "sourceName": doc.source_name, "sourceId": doc.source_id, "date": doc.date, "when": when,
            "size": doc.size, "kind": doc.kind.code(), "pages": doc.pages, "cut": doc.cut, "snippet": said,
        });
        (line, data)
    }

    /// The documents `chat` may be given, each with its folder and what it says.
    fn documents_readable<'a>(&'a self, folders: &'a [SaveFolder]) -> Vec<(&'a Document, &'a SaveFolder, &'a str)> {
        let book = &self.ai.assistant.documents.book;
        book.all().filter_map(|d| folders.iter().find(|f| f.id == d.folder).map(|f| (d, f, book.text(&d.id)))).collect()
    }

    /// `find_messages`' documents: those ranked best for `query`, at most `most` (and
    /// [`FOUND_MOST`]); none where the search is narrowed to what only mail has, or the chat is
    /// given none (said, where there's a reason to say).
    pub(in crate::session::ai::assistant) fn documents_found(
        &mut self,
        chat: &mut Chat,
        profile: &AiProfile,
        query: &str,
        most: usize,
    ) -> (DocsFound, Option<String>) {
        let Some(q) = rank::doc_query(query) else { return (DocsFound::default(), None) };
        let folders = match self.documents_for(chat, profile) {
            Ok(f) => f,
            Err(NoDocuments::Quiet) => return (DocsFound::default(), None),
            // A run arriving mail started is told nothing of documents, not even that there are some.
            Err(NoDocuments::Said(_)) if chat.started_by_mail => return (DocsFound::default(), None),
            Err(NoDocuments::Said(why)) => return (DocsFound::default(), Some(why)),
        };
        self.documents_texts();
        let readable = self.documents_readable(&folders);
        let pairs: Vec<(&Document, &str)> = readable.iter().map(|(d, _, t)| (*d, *t)).collect();
        let hits = rank::ranked(&q, &pairs);
        let mut found = DocsFound { total: hits.len(), ..DocsFound::default() };
        for h in hits.iter().take(most.min(FOUND_MOST)) {
            let Some((_, folder, text)) = readable.iter().find(|(d, _, _)| d.id == h.doc.id) else { continue };
            let said = if text.is_empty() { String::new() } else { rank::snippet(text, &q.typed) };
            let (mut line, mut data) = self.document_row(h.doc, folder, &said);
            if h.by_id {
                line.push_str(" [by the item's id]");
                data["bySourceId"] = json!(true);
            }
            found.lines.push(line);
            found.data.push(data);
            found.found.push(Found::Document { id: h.doc.id.clone() });
        }
        if !found.is_empty() {
            self.documents_held(chat);
        }
        (found, None)
    }

    /// `grep_messages`' documents: those with lines `re` matches, the newest first, at most
    /// `most` (and [`FOUND_MOST`]), each with its first lines that match.
    pub(in crate::session::ai::assistant) fn documents_grepped(
        &mut self,
        chat: &mut Chat,
        profile: &AiProfile,
        re: &Regex,
        most: usize,
    ) -> DocsFound {
        let Ok(folders) = self.documents_for(chat, profile) else { return DocsFound::default() };
        self.documents_texts();
        let mut readable = self.documents_readable(&folders);
        readable.sort_by(|a, b| b.0.date.cmp(&a.0.date).then_with(|| a.0.id.cmp(&b.0.id)));
        let mut found = DocsFound::default();
        for (doc, folder, text) in &readable {
            // Its path and source are looked in too, as a message's subject and sender are.
            let head = format!("{} {} {} {}", doc.path, doc.source, doc.source_name, doc.source_id);
            let lines: Vec<&str> = std::iter::once(head.as_str()).chain(text.lines()).filter(|l| re.is_match(l)).collect();
            if lines.is_empty() {
                continue;
            }
            found.total = found.total.saturating_add(1);
            if found.data.len() >= most.min(FOUND_MOST) {
                continue;
            }
            let shown: Vec<String> = lines.iter().take(GREP_LINES).map(|l| l.trim().chars().take(LINE_CHARS).collect()).collect();
            let (mut line, mut data) = self.document_row(doc, folder, "");
            line.push_str(&shown.iter().map(|l| format!("\n  > {l}")).collect::<String>());
            let more = lines.len().saturating_sub(shown.len());
            if more > 0 {
                line.push_str(&format!("\n  ({more} more lines match: read_file reads it whole)"));
            }
            data["lines"] = json!(shown);
            data["matched"] = json!(lines.len());
            found.lines.push(line);
            found.data.push(data);
            found.found.push(Found::Document { id: doc.id.clone() });
        }
        if !found.is_empty() {
            self.documents_held(chat);
        }
        found
    }

    /// `everything_with`'s documents: those that name `email` in what they say, narrowed to
    /// those `query` finds when given, the newest first, at most `most`.
    pub(in crate::session::ai::assistant) fn documents_naming(
        &mut self,
        chat: &mut Chat,
        profile: &AiProfile,
        email: &str,
        query: Option<&str>,
        most: usize,
    ) -> DocsFound {
        let Ok(folders) = self.documents_for(chat, profile) else { return DocsFound::default() };
        let address = email.trim().to_lowercase();
        if address.is_empty() {
            return DocsFound::default();
        }
        self.documents_texts();
        let readable = self.documents_readable(&folders);
        let mut naming: Vec<&(&Document, &SaveFolder, &str)> =
            readable.iter().filter(|(_, _, text)| text.to_lowercase().contains(&address)).collect();
        if let Some(q) = query {
            let Some(q) = rank::doc_query(q) else { return DocsFound::default() };
            let pairs: Vec<(&Document, &str)> = naming.iter().map(|(d, _, t)| (*d, *t)).collect();
            let kept: Vec<String> = rank::ranked(&q, &pairs).iter().map(|h| h.doc.id.clone()).collect();
            naming.retain(|(d, _, _)| kept.contains(&d.id));
        }
        naming.sort_by(|a, b| b.0.date.cmp(&a.0.date).then_with(|| a.0.id.cmp(&b.0.id)));
        let mut found = DocsFound { total: naming.len(), ..DocsFound::default() };
        for (doc, folder, text) in naming.into_iter().take(most.min(FOUND_MOST)) {
            let (line, data) = self.document_row(doc, folder, &rank::snippet(text, std::slice::from_ref(&address)));
            found.lines.push(format!("- {line}"));
            found.data.push(data);
            found.found.push(Found::Document { id: doc.id.clone() });
        }
        if !found.is_empty() {
            self.documents_held(chat);
        }
        found
    }

    /// The document `id` names that `chat` may be given, with its folder; or why not. One of a
    /// folder the chat isn't granted is, to the model, no document at all.
    pub(in crate::session::ai::assistant) fn document_named(
        &self,
        chat: &Chat,
        profile: &AiProfile,
        id: &str,
    ) -> Result<(Document, SaveFolder), String> {
        let id = id.trim();
        let id = id.strip_prefix(LINK).unwrap_or(id);
        let none = || format!("there's no document {}: find_messages gives documents' ids", id.chars().take(40).collect::<String>());
        let folders = match self.documents_for(chat, profile) {
            Ok(f) => f,
            Err(NoDocuments::Quiet) => return Err(none()),
            Err(NoDocuments::Said(why)) => return Err(why),
        };
        let doc = self.ai.assistant.documents.book.get(id).cloned().ok_or_else(none)?;
        let folder = folders.into_iter().find(|f| f.id == doc.folder).ok_or_else(none)?;
        Ok((doc, folder))
    }

    /// Document `doc`'s file read from `folder`, at most `most` bytes, every check made again
    /// as it's read; or why not. One that's gone is forgotten.
    pub(in crate::session::ai::assistant) fn document_bytes(&mut self, doc: &Document, folder: &SaveFolder, most: usize) -> Result<Vec<u8>, String> {
        let root = std::path::PathBuf::from(&folder.path);
        let own = self.own_data_folders();
        match disk::read(&root, &doc.path, &own, u64::try_from(most).unwrap_or(u64::MAX)) {
            Ok(Read1::Is { data, .. }) => Ok(data),
            Ok(Read1::TooBig(_)) => Err(format!("it's too big to read here (over {})", size_text(most))),
            Ok(Read1::Gone) => {
                self.document_gone(&doc.id);
                Err("its file isn't in its folder any more (moved, renamed or deleted): it's forgotten".into())
            }
            Err(why) => Err(why),
        }
    }

    /// `read_file` on a document: what its file says, a piece of it, read from the file as it
    /// is now.
    pub(in crate::session::ai::assistant) fn tool_read_document(&mut self, chat: &mut Chat, profile: &AiProfile, input: &Value) -> Outcome {
        // What the window says of it is what it says of a message's file.
        let what = phrase!("Read a file");
        let id = input.get("id").and_then(Value::as_str).unwrap_or_default();
        let asked = match piece_asked(input) {
            Ok(a) => a,
            Err(why) => return Outcome::failed(what, why),
        };
        let (doc, folder) = match self.document_named(chat, profile, id) {
            Ok(found) => found,
            Err(why) => return Outcome::failed(what, why),
        };
        let data = match self.document_bytes(&doc, &folder, FileCaps::TOOL.file_bytes) {
            Ok(d) => d,
            Err(why) => return Outcome::failed(what, why),
        };
        let f = mailcraft_mime::loose_file_text(doc.name(), "", &data, &FileCaps::TOOL, asked.pages);
        self.documents_held(chat);
        let what = phrase!("Read “{name}”", name = doc.name().chars().take(80).collect::<String>());
        let folder_name: String = folder.name().chars().take(NAME_CHARS).collect();
        let source = if doc.source_name.is_empty() { doc.source.as_str() } else { doc.source_name.as_str() };
        let mut head = format!("Name: {}\nPath: {}\nFolder: {folder_name}\nSource: {source}", doc.name(), doc.path);
        if !doc.source_id.is_empty() {
            head.push_str(&format!("\nItem id: {}", doc.source_id));
        }
        head.push_str(&format!(
            "\nDate: {}\nType: {}\nSize: {}",
            mailcraft_model::dates::full_time(doc.date, &self.clock),
            f.mime,
            size_text(f.size)
        ));
        if let Some(n) = f.pages {
            head.push_str(&format!("\nPages: {n}"));
        }
        let (body, next) = match no_text(&f) {
            Some(why) => (why, None),
            None => {
                let (text, next) = piece(&f.text, asked.offset, asked.chars);
                (if text.is_empty() { "(Nothing past that offset.)".to_string() } else { text.to_string() }, next)
            }
        };
        let mut tail = String::new();
        if let Some(n) = next {
            tail.push_str(&format!("\n\n[More: call again with offset {n}.]"));
        } else if f.cut && no_text(&f).is_none() {
            tail.push_str("\n\n[The rest wasn't read: it's past the most MailCraft reads of a file, or the pages asked for.]");
        }
        let result = format!("<file document=\"{}\">\n{head}\n\n{body}{tail}\n</file>", doc.id);
        let data = json!({
            "id": doc.id, "document": true, "name": doc.name(), "path": doc.path, "folder": doc.folder, "source": doc.source,
            "sourceId": doc.source_id, "type": f.mime, "size": f.size, "kind": DocKind::from_file(f.kind).code(),
            "pages": f.pages, "text": body, "next_offset": next, "cut": f.cut,
        });
        Outcome::Ran { what, messages: Vec::new(), found: vec![Found::Document { id: doc.id.clone() }], result, data }
    }

    /// Document `id`'s file is gone: forgotten, here and in the agents' store.
    fn document_gone(&mut self, id: &str) {
        let d = &mut self.ai.assistant.documents;
        let folder = d.book.get(id).map(|doc| doc.folder.clone());
        if d.forget(id)
            && let Some(folder) = folder
        {
            d.recount(&folder);
        }
    }

    /// Where a document an answer links to is, for the window to show its folder: its folder's
    /// full path and its own path inside it, when it's still indexed and its folder granted.
    pub(in crate::session::ai::assistant) fn document_place(&self, id: &str) -> Option<(String, String)> {
        let doc = self.ai.assistant.documents.book.get(id)?;
        let folder = self.prefs.ai.save_folders.iter().find(|f| f.id == doc.folder)?;
        Some((folder.path.clone(), doc.path.clone()))
    }
}
