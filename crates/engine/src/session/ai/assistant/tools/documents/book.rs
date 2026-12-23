//! The documents indexed, as kept with MailCraft's data: each one's record (`ai-documents.json`:
//! its folder, its path inside it, its source and the item's id there, its dates, size and kind)
//! and what it says (`ai-documents-text.json`, by the document's id), as a message's files' text
//! is kept beside the mail. Both files are read as hostile: a record whose id isn't its folder's
//! and path's, whose path isn't one inside a folder, or past the most kept is left out, and so
//! is text of no record or past the most kept. A file that can't be read is not saved over.

use std::collections::BTreeMap;

use mailcraft_mime::FileKind;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Session;
use crate::session::ai::assistant::links;

/// The most documents indexed, in every folder together.
pub const DOCUMENTS_MOST: usize = 5_000;
/// The most text kept of all the documents together, in bytes.
pub const TEXT_BYTES_MOST: usize = 16 << 20;
/// The files the records and the text are kept in.
const DOCS_DOC: &str = "ai-documents.json";
const TEXT_DOC: &str = "ai-documents-text.json";
/// The biggest text file read back, in bytes: JSON may double what it holds.
const TEXT_DOC_MOST: u64 = 48 << 20;
/// How often the index is saved while a folder is being looked through, in seconds.
const SAVE_EVERY: i64 = 60;
/// The longest path inside a folder, in characters, and the most names in it: saving's bounds.
pub(super) const PATH_CHARS_MOST: usize = 512;
pub(super) const DEPTH_MOST: usize = 8;
/// The longest source slug, source name and item id kept, in characters.
const SOURCE_MOST: usize = 80;
const ID_MOST: usize = 120;
/// The source of a file found in a folder, which nothing MailCraft's AI did put there.
pub(in crate::session::ai::assistant) const FOLDER_SOURCE: &str = "folder";
/// The source of a file MailCraft's AI saved from a chat, when none was named for it.
pub(in crate::session::ai::assistant) const SAVED_SOURCE: &str = "saved";

/// What kind of file a document is, for its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DocKind {
    /// A text file (HTML as text).
    Text,
    /// A PDF with text.
    Pdf,
    /// A Word, Excel, PowerPoint or OpenDocument file.
    Office,
    /// A picture: no text; the model for pictures may look at it, when asked.
    Picture,
    /// A PDF whose pages are pictures: no text; looked at when asked.
    Scan,
    /// Too big to read, or past the most text kept: listed by its name alone.
    Unread,
    /// A kind of file with no text to read, or one that couldn't be read.
    #[default]
    Other,
}

impl DocKind {
    pub fn from_file(kind: FileKind) -> DocKind {
        match kind {
            FileKind::Text => DocKind::Text,
            FileKind::Pdf => DocKind::Pdf,
            FileKind::Office => DocKind::Office,
            FileKind::Picture => DocKind::Picture,
            FileKind::Scan => DocKind::Scan,
            FileKind::Unread => DocKind::Unread,
            FileKind::Message | FileKind::Other => DocKind::Other,
        }
    }

    /// What it's called, in a line for the model.
    pub fn name(self) -> &'static str {
        match self {
            DocKind::Text => "text",
            DocKind::Pdf => "PDF",
            DocKind::Office => "document",
            DocKind::Picture => "picture",
            DocKind::Scan => "scanned PDF",
            DocKind::Unread => "not read",
            DocKind::Other => "file",
        }
    }

    /// Its word, as the agents' store keeps it.
    pub fn code(self) -> &'static str {
        match self {
            DocKind::Text => "text",
            DocKind::Pdf => "pdf",
            DocKind::Office => "office",
            DocKind::Picture => "picture",
            DocKind::Scan => "scan",
            DocKind::Unread => "unread",
            DocKind::Other => "other",
        }
    }
}

/// A document indexed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Document {
    /// What the tools call it (`s0123456789`): from its folder and path, so the same file is
    /// the same document however often it's read.
    pub id: String,
    /// The id of the folder granted it's in.
    pub folder: String,
    /// Its path inside the folder, `/` between names.
    pub path: String,
    /// Where it came from: the source's slug (`postscan-mail`, as a filed message's), or
    /// `folder` for a file found there.
    pub source: String,
    /// The source's name as it was given (PostScan Mail); empty for a file found there.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source_name: String,
    /// The item's id at the source; empty: it gave none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source_id: String,
    /// The item's own day where the source gave one, else when the file was last changed.
    pub date: i64,
    /// The file's size in bytes and when it was last changed, as last read: what tells that
    /// it changed.
    pub size: u64,
    pub modified: i64,
    /// When it was read for the index.
    pub indexed: i64,
    /// The first 16 bytes of the file's SHA-256, in hex: the hash a filed message's record has.
    pub hash: String,
    pub kind: DocKind,
    /// A PDF's pages, all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    /// Some of its text isn't in the index: pages or text past the most read of a file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

impl Document {
    /// The file's own name: the last of its path.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// Where a document came from: the source's slug, its name as it was given, the item's id
/// there, and the item's own day (none: the file's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::session::ai::assistant) struct Origin {
    pub slug: String,
    pub name: String,
    pub id: String,
    pub date: Option<i64>,
}

/// Text the model gave, on one line, at most `most` characters.
fn one_line(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

impl Origin {
    /// A file found in a folder: nothing MailCraft's AI did put it there.
    pub(in crate::session::ai::assistant) fn found() -> Origin {
        Origin { slug: FOLDER_SOURCE.into(), name: String::new(), id: String::new(), date: None }
    }

    /// A source the model named (PostScan Mail), with the item's id there and its day: its slug
    /// is a filed message's (`mailcraft_mime::filed_slug`), so a document and the message it
    /// was filed as name the same source.
    pub(in crate::session::ai::assistant) fn named(name: &str, id: &str, date: Option<i64>) -> Origin {
        let name = one_line(name, SOURCE_MOST);
        Origin { slug: mailcraft_mime::filed_slug(&name), name, id: one_line(id, ID_MOST), date }
    }

    /// A file of a chat saved with no source named: where the file itself came from
    /// (`chrome:<site>`, a download), else [`SAVED_SOURCE`].
    pub(in crate::session::ai::assistant) fn of_file(from: &str, id: &str, date: Option<i64>) -> Origin {
        let from: String = from.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '.' | '-')).take(SOURCE_MOST).collect();
        let slug = if from.is_empty() { SAVED_SOURCE.to_string() } else { from.to_ascii_lowercase() };
        Origin { slug, name: String::new(), id: one_line(id, ID_MOST), date }
    }
}

/// The id of the document at `path` in folder `folder`.
pub(in crate::session::ai::assistant) fn id_of(folder: &str, path: &str) -> String {
    links::name('s', &format!("document:{folder}:{path}"))
}

/// The first 16 bytes of `data`'s SHA-256, in hex: what tells the same file again, as the list
/// of filed messages tells it (`changes/filing.rs`).
pub(in crate::session::ai::assistant) fn hash_of(data: &[u8]) -> String {
    Sha256::digest(data).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Whether `path` is one inside a folder as the index keeps it: names with `/` between them,
/// none empty, `.` or `..`, no `\` or control character, within the bounds saving has.
pub(super) fn path_ok(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    !path.is_empty()
        && path.chars().count() <= PATH_CHARS_MOST
        && parts.len() <= DEPTH_MOST
        && parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', ':']) && !p.chars().any(char::is_control))
        && !path.starts_with('~')
}

/// Why a document wasn't taken into the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Full {
    /// The index holds [`DOCUMENTS_MOST`] already.
    Documents,
}

/// The index as it runs.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct Book {
    docs: BTreeMap<String, Document>,
    texts: BTreeMap<String, String>,
    text_bytes: usize,
    /// The texts were read from their file (or there's none to read).
    texts_read: bool,
    changed: bool,
    texts_changed: bool,
    /// A file couldn't be read: neither is saved over.
    unread: bool,
    /// When it was last saved (Unix seconds).
    saved_at: i64,
}

impl Book {
    pub(super) fn len(&self) -> usize {
        self.docs.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub(super) fn get(&self, id: &str) -> Option<&Document> {
        self.docs.get(id)
    }

    /// Every document, by id.
    pub(super) fn all(&self) -> impl Iterator<Item = &Document> {
        self.docs.values()
    }

    /// The documents of folder `folder`.
    pub(super) fn of_folder<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = &'a Document> {
        self.docs.values().filter(move |d| d.folder == folder)
    }

    /// Whether the file seen with `size`, last changed at `modified`, is to be read (again): one
    /// not known at `id`, one that changed, or one whose text didn't come back from its file.
    pub(super) fn stale(&self, id: &str, size: u64, modified: i64) -> bool {
        self.docs.get(id).is_none_or(|d| d.size != size || d.modified != modified || d.indexed == 0)
    }

    /// What document `id` says, as far as it's indexed.
    pub(super) fn text(&self, id: &str) -> &str {
        self.texts.get(id).map_or("", String::as_str)
    }

    /// `doc` and what it says taken in, in place of what was kept of it. Text past the most kept
    /// of all the documents is left out, the document then marked as not read whole (`true`:
    /// its text was left out). Refused when the index is full and it's a new one.
    pub(super) fn put(&mut self, mut doc: Document, text: String) -> Result<bool, Full> {
        if !self.docs.contains_key(&doc.id) && self.docs.len() >= DOCUMENTS_MOST {
            return Err(Full::Documents);
        }
        let before = self.texts.remove(&doc.id).map_or(0, |t| t.len());
        self.text_bytes = self.text_bytes.saturating_sub(before);
        self.texts_changed |= before > 0 || !text.is_empty();
        let left_out = !text.is_empty() && self.text_bytes.saturating_add(text.len()) > TEXT_BYTES_MOST;
        if left_out {
            (doc.kind, doc.cut) = (DocKind::Unread, true);
        } else if !text.is_empty() {
            self.text_bytes = self.text_bytes.saturating_add(text.len());
            self.texts.insert(doc.id.clone(), text);
        }
        self.docs.insert(doc.id.clone(), doc);
        self.changed = true;
        Ok(left_out)
    }

    /// Document `id` forgotten, with what it says.
    pub(super) fn forget(&mut self, id: &str) -> Option<Document> {
        let doc = self.docs.remove(id)?;
        if let Some(t) = self.texts.remove(id) {
            self.text_bytes = self.text_bytes.saturating_sub(t.len());
            self.texts_changed = true;
        }
        self.changed = true;
        Some(doc)
    }

    /// The records, and the texts once read (`None`: not yet), from their files, as far as they
    /// hold together.
    pub(super) fn kept_from(read: Vec<Document>, texts: Option<BTreeMap<String, String>>) -> Book {
        let mut book = Book { texts_read: texts.is_some(), ..Book::default() };
        for d in read {
            let whole = d.id == id_of(&d.folder, &d.path)
                && path_ok(&d.path)
                && !d.folder.is_empty()
                && d.folder.len() <= 64
                && d.source.chars().count() <= SOURCE_MOST
                && d.source_name.chars().count() <= SOURCE_MOST
                && d.source_id.chars().count() <= ID_MOST
                && d.hash.len() <= 64;
            if whole && !book.docs.contains_key(&d.id) && book.docs.len() < DOCUMENTS_MOST {
                book.docs.insert(d.id.clone(), d);
            }
        }
        let Some(texts) = texts else { return book };
        for (id, text) in texts {
            let room = TEXT_BYTES_MOST.saturating_sub(book.text_bytes);
            if book.docs.contains_key(&id) && !text.is_empty() && text.len() <= room {
                book.text_bytes = book.text_bytes.saturating_add(text.len());
                book.texts.insert(id, text);
            }
        }
        // One whose text didn't come back says so, rather than be taken as read whole, and is
        // read again at the next look ([`Book::stale`]).
        let wordless: Vec<String> = book
            .docs
            .values()
            .filter(|d| matches!(d.kind, DocKind::Text | DocKind::Pdf | DocKind::Office) && !book.texts.contains_key(&d.id))
            .map(|d| d.id.clone())
            .collect();
        for id in wordless {
            if let Some(d) = book.docs.get_mut(&id) {
                (d.cut, d.indexed) = (true, 0);
            }
        }
        book
    }
}

impl Session {
    /// The index, as the last run left it: its records at once, its text when first needed. A
    /// damaged file is set aside by the store; one that can't be read is not written over.
    pub(crate) fn load_documents(&mut self) {
        let Some(store) = self.store.clone() else { return };
        match store.load_doc::<Vec<Document>>(DOCS_DOC) {
            Ok(read) => {
                self.ai.assistant.documents.book = Book::kept_from(read, None);
            }
            Err(e) => {
                log::warn!("the list of documents indexed for MailCraft's AI couldn't be read: {e}");
                self.ai.assistant.documents.book.unread = true;
            }
        }
    }

    /// The documents' text read from its file, the first time it's needed.
    pub(in crate::session::ai::assistant) fn documents_texts(&mut self) {
        if self.ai.assistant.documents.book.texts_read {
            return;
        }
        let read = match &self.store {
            Some(store) => store.load_doc_at_most::<BTreeMap<String, String>>(TEXT_DOC, TEXT_DOC_MOST),
            None => Ok(BTreeMap::new()),
        };
        let book = &mut self.ai.assistant.documents.book;
        match read {
            Ok(texts) => {
                let (unread, changed, saved_at) = (book.unread, book.changed, book.saved_at);
                let records: Vec<Document> = std::mem::take(&mut book.docs).into_values().collect();
                *book = Book::kept_from(records, Some(texts));
                (book.unread, book.changed, book.saved_at) = (unread, changed, saved_at);
            }
            Err(e) => {
                log::warn!("the text of the documents indexed for MailCraft's AI couldn't be read: {e}");
                (book.unread, book.texts_read) = (true, true);
            }
        }
    }

    /// The index saved, once it changed: its records and its text together, so neither is kept
    /// without the other. While a folder is being looked through, once a while rather than at
    /// each file: the text is megabytes, written whole.
    pub(crate) fn save_documents(&mut self) {
        let now = self.clock.now;
        let passing = self.ai.assistant.documents.passes.running();
        let book = &mut self.ai.assistant.documents.book;
        if book.unread || !(book.changed || book.texts_changed) {
            return;
        }
        if passing && now.saturating_sub(book.saved_at) < SAVE_EVERY {
            return;
        }
        book.saved_at = now;
        let (records, texts) = (std::mem::take(&mut book.changed), std::mem::take(&mut book.texts_changed) && book.texts_read);
        let Some(store) = &self.store else { return };
        if texts && let Err(e) = store.save_doc(TEXT_DOC, &book.texts) {
            log::warn!("the text of the documents indexed for MailCraft's AI couldn't be saved: {e}");
        }
        if records {
            let list: Vec<&Document> = book.docs.values().collect();
            if let Err(e) = store.save_doc(DOCS_DOC, &list) {
                log::warn!("the list of documents indexed for MailCraft's AI couldn't be saved: {e}");
            }
        }
    }
}
