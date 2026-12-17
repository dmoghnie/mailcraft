//! The memory book as this run has it, kept in `memory.json`: sealed with the chats' key where
//! the session has the keychain (`assistant/kept/lock.rs`), plain where it has none (the CLI,
//! the browser, the phones), as the chats are. A book sealed with a key this keychain hasn't, or
//! written by a newer MailCraft, is locked: neither given to a model nor written over. Each write
//! reads the file again and merges with it (`merging.rs`), so a copy the login agent wrote
//! meanwhile isn't lost.

use super::book::{Book, Change, FACTS_MOST};
use super::writing::{MemoryError, Wrote};
pub(in crate::session::ai) use crate::session::ai::assistant::MEMORY_DOC;
use crate::session::ai::assistant::{Kept, write_sealed};
use crate::{CmdError, Session};

/// What a write is refused with while the book is locked.
pub(super) const LOCKED: &str = "memory is locked: its key isn't in this computer's keychain";

/// The book as this run has it: read from its file when first wanted.
#[derive(Debug, Default)]
pub(crate) struct MemoryState {
    book: Book,
    /// The file as last read or written here: what a write merges against.
    base: Book,
    read: bool,
    /// Sealed with a key this keychain hasn't, or a newer MailCraft's: left as it is.
    locked: bool,
    /// What each chat's model was told of it (`summary.rs`).
    pub(super) tell: super::summary::TellState,
    /// The vectors its facts are recalled by (`vectors.rs`).
    pub(super) vectors: super::vectors::VectorState,
}

impl MemoryState {
    /// The book as this run has it (empty before it's read, or while it's locked).
    pub(super) fn book(&self) -> &Book {
        &self.book
    }

    /// Whether it's read, and not locked: what a model may be given of it.
    pub(super) fn readable(&self) -> bool {
        self.read && !self.locked
    }
}

impl Session {
    /// The book, read from its file the first time (the window reads it as AI settings open).
    pub fn memory_load(&mut self) {
        if self.ai.memory.read {
            return;
        }
        self.ai.memory.read = true;
        match self.memory_file() {
            Ok(Some(book)) => {
                self.ai.memory.base = book.clone();
                self.ai.memory.book = book;
                self.style_move_in();
            }
            Ok(None) => self.ai.memory.locked = true,
            Err(e) => log::warn!("what MailCraft's AI remembers couldn't be read: {e}"),
        }
    }

    /// The book in its file now: none when it's locked (or a newer MailCraft's).
    fn memory_file(&mut self) -> Result<Option<Book>, CmdError> {
        match self.chat_file::<Book>(MEMORY_DOC)? {
            Kept::Read(book) if !book.newer => Ok(Some(book)),
            Kept::Read(_) | Kept::Locked => Ok(None),
        }
    }

    /// Everything remembered, read from its file the first time; none while it's locked.
    pub fn memory_book(&mut self) -> Option<&Book> {
        self.memory_load();
        let m = &self.ai.memory;
        (!m.locked).then_some(&m.book)
    }

    /// Whether the book is sealed with a key this computer's keychain hasn't (or a newer
    /// MailCraft's).
    pub fn memory_locked(&mut self) -> bool {
        self.memory_load();
        self.ai.memory.locked
    }

    /// Everything remembered, as the window shows it: none before it's read
    /// ([`Session::memory_load`]) or while it's locked.
    pub fn memory_shown(&self) -> Option<&Book> {
        let m = &self.ai.memory;
        (m.read && !m.locked).then_some(&m.book)
    }

    /// Whether the book was read and found locked, as the window shows it.
    pub fn memory_shown_locked(&self) -> bool {
        self.ai.memory.read && self.ai.memory.locked
    }

    /// The book written with `write`, now, kept, and the change it journaled.
    pub(crate) fn memory_write(&mut self, write: impl FnOnce(&Book, i64) -> Result<Wrote, MemoryError>) -> Result<Change, CmdError> {
        self.memory_ready()?;
        let Wrote { book, change } = write(&self.ai.memory.book, self.clock.now).map_err(memory_error)?;
        self.memory_keep(book)?;
        Ok(change)
    }

    /// The book made `book`, merged with its file as it is now, and written.
    pub(crate) fn memory_keep(&mut self, book: Book) -> Result<(), CmdError> {
        self.memory_keep_then(book, |merged| merged)
    }

    /// [`Session::memory_keep`], with `then` done to the merged book too: what must hold for all
    /// of it (deleting everything, a removed account's facts going) holds for what another copy
    /// wrote to the file since this one read it, which the merge brings in.
    pub(super) fn memory_keep_then(&mut self, book: Book, then: impl FnOnce(Book) -> Book) -> Result<(), CmdError> {
        self.memory_ready()?;
        let Some(store) = self.store.clone() else {
            let book = then(book);
            self.ai.memory.base = book.clone();
            self.ai.memory.book = book;
            return Ok(());
        };
        let Some(file) = self.memory_file()? else {
            self.ai.memory.locked = true;
            return Err(CmdError::Disabled(LOCKED.into()));
        };
        let merged = then(book.merge(&file, &self.ai.memory.base, self.clock.now));
        // Two copies that each added facts near the most hold more together than a file read
        // keeps (the first by id): this write is refused rather than some fact lost unseen.
        if merged.facts.len() > FACTS_MOST {
            return Err(memory_error(MemoryError::Full));
        }
        let key = self.chat_key_to_write();
        write_sealed(&store, MEMORY_DOC, &merged, key.as_ref())?;
        self.ai.memory.base = merged.clone();
        self.ai.memory.book = merged;
        Ok(())
    }

    /// Read, and not locked.
    fn memory_ready(&mut self) -> Result<(), CmdError> {
        self.memory_load();
        if self.ai.memory.locked { Err(CmdError::Disabled(LOCKED.into())) } else { Ok(()) }
    }

    /// A removed account's facts go with it, their changes and counts too: this copy's, and
    /// those another copy wrote to the file since this one read it.
    pub(crate) fn memory_forget_account(&mut self, account: &str) {
        self.memory_load();
        if self.ai.memory.locked {
            return;
        }
        let now = self.clock.now;
        let sizes = |b: &Book| (b.facts.len(), b.changes.len(), b.tallies.len(), b.writing_style().is_some());
        let holds = |b: &Book| sizes(&b.forget_account(account, now)) != sizes(b);
        let in_file = match self.memory_file() {
            Ok(file) => file.as_ref().is_some_and(holds),
            Err(e) => {
                log::warn!("what MailCraft's AI remembers couldn't be read to delete a removed account's memories: {e}");
                return;
            }
        };
        if !in_file && !holds(&self.ai.memory.book) {
            return;
        }
        let book = self.ai.memory.book.forget_account(account, now);
        if let Err(e) = self.memory_keep_then(book, |merged| merged.forget_account(account, now)) {
            log::warn!("a removed account's memories couldn't be deleted: {e}");
        }
        self.memory_vectors_forget();
    }
}

/// A write refused, as a command says it: what was given that can't be, or why it can't be done.
fn memory_error(e: MemoryError) -> CmdError {
    match e {
        MemoryError::Empty | MemoryError::TooLong | MemoryError::BadScope | MemoryError::BadLinks | MemoryError::BadDue => {
            CmdError::Params(e.to_string())
        }
        _ => CmdError::Failed(e.to_string()),
    }
}
