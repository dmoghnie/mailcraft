//! Documents as a source (fork issue 213): the files in the folders the person granted
//! MailCraft's AI (`settings/folders.rs`), indexed on this computer as a message's files are, so
//! the assistant finds a saved scan or statement with the tools it finds mail with.
//!
//! What's indexed: what `save_to_folder` saved (as it's saved, `saving.rs`), and, for a folder
//! the person turned it on for (`ai.saveFolderIndex`, theirs alone), the files already in it.
//! A PDF's, an office file's and a text file's text is read with the readers a message's files
//! are read with (`mailcraft_mime::loose_file_text`, no reader of its own); a picture and a scan
//! have no text, so they're listed by name and looked at by the model for pictures only when
//! the assistant asks (`look_at_files`, owner decision 14). Each document keeps where it came
//! from (the source's slug, as a filed message's: `postscan-mail`; `folder` for a file found
//! there), the item's id at the source, its dates and its path inside the folder (`book.rs`).
//!
//! Nothing is read outside the folders granted: no full path, no `..`, no link, never
//! MailCraft's own data, checked again right before each file is read (`disk.rs`, the checks
//! saving makes). A folder is looked through a step a tick (`pass.rs`): what changed is read
//! again, what's gone is forgotten. Each file, the files of a folder, all the documents and
//! their text are capped, and what was left out is counted and said ([`FolderStatus`]).
//!
//! Indexing asks no model and sends nothing off this computer. A document's text reaches a
//! model only through the tools (`found.rs`), and a document has no account: it is taken as
//! mail of every account, so it goes only to a model every account's mail may go to, never in
//! a run arriving mail started, and only of the folders the chat's agent is granted. The record
//! of what went where keeps the folder's own name, sizes and how it went: never a file's name,
//! its path or what it says.
//!
//! The documents' records (never their text) are also kept in the agents' store, where it
//! runs (`mirror.rs`): the index here is what's searched, the store's copy what agents' own
//! tables can refer to.

mod book;
mod disk;
mod found;
mod mirror;
mod pass;
mod rank;
#[cfg(test)]
mod tests;

pub(in crate::session::ai::assistant) use book::{Book, Origin};
pub use book::{DOCUMENTS_MOST, DocKind, Document, TEXT_BYTES_MOST};
pub(in crate::session::ai::assistant) use found::is_document_id;
pub use mirror::{DOC_WRITES_MOST, DocWrite, DocsNotKept};
use pass::Passes;
pub use pass::{FOLDER_FILES_MOST, FolderStatus};

/// What the record says indexing was for.
pub(in crate::session::ai::assistant) const INDEX_PURPOSE: &str = "index documents";

/// The documents as the session holds them: the index, the folders being looked through, and
/// what's on its way to the agents' store.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct Documents {
    pub(super) book: Book,
    pub(super) passes: Passes,
    pub(super) mirror: mirror::Mirror,
}
