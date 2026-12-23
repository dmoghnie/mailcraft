//! Looking through a folder granted, a step a tick, so the window never waits for a folder:
//! one subfolder listed, or a few known files looked at again, or one file read and its text
//! taken into the index. A folder the person turned indexing on for is walked (its files found,
//! links never followed); any other has only the files MailCraft's AI saved into it looked at
//! again, so nothing it didn't save is read. A file that changed (its size or when) is read
//! again, one that's gone is forgotten; while the folder itself can't be reached (a drive
//! unplugged) nothing is forgotten. A folder is looked through as MailCraft starts, when its
//! switch is turned on, and again every [`RESCAN_EVERY`].
//!
//! The caps, and what's said of what they left out ([`FolderStatus`]): a file over the most
//! read is listed by its name, unread; a folder's files past [`FOLDER_FILES_MOST`], and
//! documents past the most the index holds, aren't taken.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use mailcraft_mime::FileCaps;
use serde::Serialize;
use serde_json::{Value, json};

use super::book::{DocKind, Document, FOLDER_SOURCE, Origin, hash_of, id_of};
use super::disk::{self, Looked, Read1, Seen};
use super::{Documents, INDEX_PURPOSE};
use crate::{AiLogEntry, SaveFolder, Session};

/// The most files of one folder looked at for the index.
pub const FOLDER_FILES_MOST: usize = 2_000;
/// The most entries of a folder's subfolders listed in one look, files or not.
const WALK_ENTRIES_MOST: usize = 20_000;
/// How many known files are looked at again a tick.
const CHECKS_A_TICK: usize = 64;
/// How often a folder is looked through again, in seconds.
const RESCAN_EVERY: i64 = 15 * 60;
/// The most steps taken when a look is run to its end at once (tests, the command line).
const STEPS_MOST: usize = 2_000_000;

/// How a folder's index stands: what's in it, and what the last look left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderStatus {
    /// Its documents in the index.
    pub indexed: usize,
    /// Files over the most read: listed by name, unread.
    pub too_big: usize,
    /// Files not taken: past the most of a folder, or of the index.
    pub past_most: usize,
    /// Links, never followed.
    pub links: usize,
    /// Names and files that couldn't be looked at or read.
    pub unreadable: usize,
    /// When it was last looked through (Unix seconds; 0: not yet).
    pub looked_at: i64,
    /// It's being looked through now.
    pub indexing: bool,
    /// Why the last look couldn't go on, when it couldn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

impl FolderStatus {
    /// How many files the last look left out or left unread.
    pub fn skipped(&self) -> usize {
        self.too_big.saturating_add(self.past_most).saturating_add(self.links).saturating_add(self.unreadable)
    }
}

/// A look through one folder, as far as it has got.
struct Pass {
    folder: String,
    /// The folder's own name, for the record.
    name: String,
    root: PathBuf,
    own: Vec<PathBuf>,
    /// Its files are found, not only those known looked at again.
    walk: bool,
    /// Subfolders still to list, and how many entries were listed so far.
    dirs: Vec<String>,
    entries: usize,
    seen: Vec<Seen>,
    compared: bool,
    /// Known documents the walk didn't see, to look at again one by one.
    check: Vec<String>,
    /// Files to read, the newest last.
    todo: Vec<Seen>,
    said: FolderStatus,
    bytes: u64,
    forgotten: usize,
}

/// The looks through the folders: the one running, when each was last looked through, and how
/// each stands.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct Passes {
    now: Option<Pass>,
    looked: HashMap<String, i64>,
    /// The folders whose last look walked them.
    walked: HashSet<String>,
    status: HashMap<String, FolderStatus>,
    /// Before this nothing is due (0: to be worked out).
    next_at: i64,
    /// The index was matched to the folders granted, once since MailCraft started.
    settled: bool,
}

impl Passes {
    pub(super) fn running(&self) -> bool {
        self.now.is_some()
    }
}

/// The document a file read is: what it says as far as it's indexed, and its record, with
/// where it came from (`origin`; one only found there keeps the source it had `before`).
fn indexed(folder: &str, seen: &Seen, data: &[u8], origin: &Origin, before: Option<&Document>, now: i64) -> (Document, String) {
    let name = seen.path.rsplit('/').next().unwrap_or(&seen.path);
    let read = mailcraft_mime::loose_file_text(name, "", data, &FileCaps::INDEX, None);
    // One with nothing to read says so: a kind with text has some, so text that didn't come
    // back from the index's file is told from text that never was.
    let kind = match DocKind::from_file(read.kind) {
        DocKind::Text | DocKind::Pdf | DocKind::Office if read.text.trim().is_empty() => DocKind::Other,
        kind => kind,
    };
    let text = if read.text.trim().is_empty() { String::new() } else { read.text };
    let doc = Document {
        kind,
        pages: read.pages.map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
        cut: read.cut,
        hash: hash_of(data),
        ..listed(folder, seen, origin, before, now)
    };
    (doc, text)
}

/// A file's record with nothing read of it.
fn listed(folder: &str, seen: &Seen, origin: &Origin, before: Option<&Document>, now: i64) -> Document {
    // Read again where it was found, one MailCraft's AI saved keeps the source it was saved with.
    let kept = before.filter(|b| b.source != FOLDER_SOURCE && origin.slug == FOLDER_SOURCE);
    let (source, source_name, source_id, date) = match kept {
        Some(b) => (b.source.clone(), b.source_name.clone(), b.source_id.clone(), b.date),
        None => (origin.slug.clone(), origin.name.clone(), origin.id.clone(), origin.date.unwrap_or(seen.modified)),
    };
    Document {
        id: id_of(folder, &seen.path),
        folder: folder.to_string(),
        path: seen.path.clone(),
        source,
        source_name,
        source_id,
        date,
        size: seen.size,
        modified: seen.modified,
        indexed: now,
        hash: String::new(),
        kind: DocKind::Unread,
        pages: None,
        cut: true,
    }
}

impl Documents {
    /// `doc` and its text taken into the index, and on its way to the agents' store: whether it
    /// was taken (not when the index is full).
    pub(super) fn take(&mut self, doc: Document, text: String) -> bool {
        let record = doc.clone();
        match self.book.put(doc, text) {
            Ok(left_out) => {
                // As the index keeps it: marked unread where its text was left out.
                let kept = if left_out { self.book.get(&record.id).cloned().unwrap_or(record) } else { record };
                self.mirror.put(kept);
                true
            }
            Err(_) => false,
        }
    }

    pub(super) fn forget(&mut self, id: &str) -> bool {
        let gone = self.book.forget(id).is_some();
        if gone {
            self.mirror.drop_one(id);
        }
        gone
    }

    /// How many documents of `folder` the index holds, written into how it stands.
    pub(super) fn recount(&mut self, folder: &str) {
        let n = self.book.of_folder(folder).count();
        self.passes.status.entry(folder.to_string()).or_default().indexed = n;
    }
}

impl Session {
    /// Whether a folder is being looked through: the window asks for frames meanwhile.
    pub fn documents_indexing(&self) -> bool {
        self.ai.assistant.documents.passes.running()
    }

    /// How folder `folder`'s index stands.
    pub fn documents_status(&self, folder: &str) -> FolderStatus {
        let passes = &self.ai.assistant.documents.passes;
        let mut status = passes.status.get(folder).cloned().unwrap_or_default();
        status.indexing = passes.now.as_ref().is_some_and(|p| p.folder == folder);
        status
    }

    /// The same, as the commands answer it.
    pub(crate) fn documents_of_folder(&self, folder: &str) -> Value {
        json!(self.documents_status(folder))
    }

    /// How many documents the index holds.
    pub fn documents_count(&self) -> usize {
        self.ai.assistant.documents.book.len()
    }

    /// The folders granted changed (one removed, one's switch turned): what's indexed of a
    /// folder no longer granted is forgotten, and so is what MailCraft's AI didn't save itself
    /// in a folder whose files aren't indexed; a look that may no longer go on stops, and a
    /// folder newly switched on is looked through from the next tick.
    pub(crate) fn documents_folders_changed(&mut self) {
        let folders = self.prefs.ai.save_folders.clone();
        let d = &mut self.ai.assistant.documents;
        let granted = |id: &str| folders.iter().find(|f| f.id == id);
        let gone: Vec<String> = d
            .book
            .all()
            .filter(|doc| granted(&doc.folder).is_none_or(|f| !f.index_existing && doc.source == FOLDER_SOURCE))
            .map(|doc| doc.id.clone())
            .collect();
        for id in &gone {
            d.forget(id);
        }
        if d.passes.now.as_ref().is_some_and(|p| granted(&p.folder).is_none_or(|f| p.walk != f.index_existing)) {
            d.passes.now = None;
        }
        d.passes.status.retain(|id, _| granted(id).is_some());
        d.passes.looked.retain(|id, _| granted(id).is_some_and(|f| !f.index_existing || d.passes.walked.contains(id)));
        d.passes.walked.retain(|id| granted(id).is_some_and(|f| f.index_existing));
        let ids: Vec<String> = folders.iter().map(|f| f.id.clone()).collect();
        for id in &ids {
            d.recount(id);
        }
        (d.passes.next_at, d.passes.settled) = (0, true);
    }

    /// Every folder is due to be looked through again, from the next tick (`ai.saveFolderLook`).
    pub(crate) fn documents_look_again(&mut self) {
        let p = &mut self.ai.assistant.documents.passes;
        p.looked.clear();
        p.next_at = 0;
    }

    /// The folders looked through to the end, now: for tests and the command line, where no
    /// window ticks.
    pub fn documents_look_now(&mut self) {
        self.documents_look_again();
        for _ in 0..STEPS_MOST {
            self.documents_step();
            let p = &self.ai.assistant.documents.passes;
            if p.now.is_none() && p.next_at > self.clock.now {
                break;
            }
        }
    }

    /// A tick: a step of the look running, or the next folder due begun. Left for later while
    /// what's done ahead of need waits.
    pub(crate) fn documents_due(&mut self) {
        if self.low_power() {
            return;
        }
        let p = &self.ai.assistant.documents.passes;
        if p.now.is_none() && p.settled && p.next_at > self.clock.now {
            return;
        }
        self.documents_step();
    }

    /// The folder due to be looked through, if one is; when the next is due noted otherwise.
    fn documents_next(&mut self) -> Option<SaveFolder> {
        // Once since MailCraft started, and whenever the settings were replaced whole (a profile
        // read again) and a folder indexed is no longer granted: nothing of it is kept.
        let folders = &self.prefs.ai.save_folders;
        let stray = self.ai.assistant.documents.book.all().any(|doc| !folders.iter().any(|f| f.id == doc.folder));
        if stray || !self.ai.assistant.documents.passes.settled {
            self.documents_folders_changed();
        }
        let now = self.clock.now;
        let d = &self.ai.assistant.documents;
        let holding: HashSet<&str> = d.book.all().map(|doc| doc.folder.as_str()).collect();
        let mut soonest = i64::MAX;
        let mut due: Option<&SaveFolder> = None;
        for f in self.prefs.ai.save_folders.iter().filter(|f| f.index_existing || holding.contains(f.id.as_str())) {
            match d.passes.looked.get(&f.id) {
                Some(at) if now.saturating_sub(*at) < RESCAN_EVERY => soonest = soonest.min(at.saturating_add(RESCAN_EVERY)),
                _ => {
                    due = due.or(Some(f));
                }
            }
        }
        let due = due.cloned();
        if due.is_none() {
            self.ai.assistant.documents.passes.next_at = soonest;
        }
        due
    }

    /// One step: of the look running, or the first of the next folder due.
    fn documents_step(&mut self) {
        let Some(mut pass) = self.ai.assistant.documents.passes.now.take() else {
            let Some(folder) = self.documents_next() else { return };
            self.documents_texts();
            let pass = Pass {
                name: folder.name(),
                root: PathBuf::from(&folder.path),
                own: self.own_data_folders(),
                walk: folder.index_existing,
                dirs: if folder.index_existing { vec![String::new()] } else { Vec::new() },
                entries: 0,
                seen: Vec::new(),
                compared: false,
                check: Vec::new(),
                todo: Vec::new(),
                said: FolderStatus::default(),
                bytes: 0,
                forgotten: 0,
                folder: folder.id,
            };
            self.ai.assistant.documents.passes.now = Some(pass);
            return;
        };
        let more = if let Some(dir) = pass.dirs.pop() {
            self.documents_list(&mut pass, &dir)
        } else if !pass.compared {
            self.documents_compare(&mut pass);
            true
        } else if !pass.check.is_empty() {
            self.documents_check(&mut pass);
            true
        } else if let Some(seen) = pass.todo.pop() {
            self.documents_read(&mut pass, &seen);
            true
        } else {
            false
        };
        if more {
            self.ai.assistant.documents.passes.now = Some(pass);
        } else {
            self.documents_finish(pass);
        }
    }

    /// Subfolder `dir` listed: whether the look goes on (not when the folder itself can't be
    /// read: nothing is known of it then, so nothing is forgotten).
    fn documents_list(&mut self, pass: &mut Pass, dir: &str) -> bool {
        let room = WALK_ENTRIES_MOST.saturating_sub(pass.entries);
        match disk::list(&pass.root, dir, &pass.own, room) {
            Ok(l) => {
                pass.entries = pass.entries.saturating_add(l.files.len()).saturating_add(l.dirs.len()).saturating_add(l.links);
                pass.said.links = pass.said.links.saturating_add(l.links);
                pass.said.unreadable = pass.said.unreadable.saturating_add(l.unreadable);
                if l.more {
                    pass.said.past_most = pass.said.past_most.saturating_add(1);
                }
                for f in l.files {
                    if pass.seen.len() < FOLDER_FILES_MOST {
                        pass.seen.push(f);
                    } else {
                        pass.said.past_most = pass.said.past_most.saturating_add(1);
                    }
                }
                if pass.entries < WALK_ENTRIES_MOST {
                    pass.dirs.extend(l.dirs.into_iter().rev());
                } else {
                    pass.said.past_most = pass.said.past_most.saturating_add(l.dirs.len());
                }
                true
            }
            Err(why) if dir.is_empty() => {
                pass.said.failed = Some(why);
                false
            }
            Err(_) => {
                pass.said.unreadable = pass.said.unreadable.saturating_add(1);
                true
            }
        }
    }

    /// What the walk saw against what's known: new and changed files to read, the newest
    /// first, and known ones it didn't see to look at one by one.
    fn documents_compare(&mut self, pass: &mut Pass) {
        pass.compared = true;
        let book = &self.ai.assistant.documents.book;
        let seen: HashSet<&str> = pass.seen.iter().map(|s| s.path.as_str()).collect();
        pass.check = book.of_folder(&pass.folder).filter(|d| !seen.contains(d.path.as_str())).map(|d| d.path.clone()).collect();
        let mut todo: Vec<Seen> = pass.seen.iter().filter(|s| book.stale(&id_of(&pass.folder, &s.path), s.size, s.modified)).cloned().collect();
        todo.sort_by(|a, b| a.modified.cmp(&b.modified).then_with(|| b.path.cmp(&a.path)));
        pass.todo = todo;
        pass.seen = Vec::new();
    }

    /// A few known files looked at again: one gone is forgotten, one changed is to be read.
    fn documents_check(&mut self, pass: &mut Pass) {
        let from = pass.check.len().saturating_sub(CHECKS_A_TICK);
        let paths: Vec<String> = pass.check.drain(from..).collect();
        for path in paths {
            let id = id_of(&pass.folder, &path);
            match disk::look(&pass.root, &path, &pass.own) {
                Ok(Looked::Is(seen)) => {
                    if self.ai.assistant.documents.book.stale(&id, seen.size, seen.modified) {
                        pass.todo.push(seen);
                    }
                }
                Ok(Looked::Gone) => {
                    if self.ai.assistant.documents.forget(&id) {
                        pass.forgotten = pass.forgotten.saturating_add(1);
                    }
                }
                // The folder can't be reached now: what's known of it stays.
                Err(why) => pass.said.failed = Some(why),
            }
        }
    }

    /// One file read, checked again right before, and taken into the index.
    fn documents_read(&mut self, pass: &mut Pass, seen: &Seen) {
        let now = self.clock.now;
        let most = u64::try_from(FileCaps::INDEX.file_bytes).unwrap_or(u64::MAX);
        let id = id_of(&pass.folder, &seen.path);
        let d = &mut self.ai.assistant.documents;
        let before = d.book.get(&id).cloned();
        let none = Origin::found();
        let taken = match disk::read(&pass.root, &seen.path, &pass.own, most) {
            Ok(Read1::Is { seen, data }) => {
                pass.bytes = pass.bytes.saturating_add(seen.size);
                let (doc, text) = indexed(&pass.folder, &seen, &data, &none, before.as_ref(), now);
                d.take(doc, text)
            }
            Ok(Read1::TooBig(seen)) => {
                pass.said.too_big = pass.said.too_big.saturating_add(1);
                d.take(listed(&pass.folder, &seen, &none, before.as_ref(), now), String::new())
            }
            Ok(Read1::Gone) => {
                if d.forget(&id) {
                    pass.forgotten = pass.forgotten.saturating_add(1);
                }
                true
            }
            Err(_) => {
                pass.said.unreadable = pass.said.unreadable.saturating_add(1);
                true
            }
        };
        if !taken {
            pass.said.past_most = pass.said.past_most.saturating_add(1);
        }
    }

    /// The look ended: how the folder stands, and a line in the record where it read or forgot
    /// anything (the folder's own name and the bytes read: never a file's name or path).
    fn documents_finish(&mut self, pass: Pass) {
        let now = self.clock.now;
        let failed = pass.said.failed.is_some();
        let d = &mut self.ai.assistant.documents;
        let before = d.passes.status.get(&pass.folder).cloned().unwrap_or_default();
        // A look that couldn't go on says so, and keeps what the last whole one counted.
        let said = if failed { FolderStatus { failed: pass.said.failed.clone(), ..before } } else { pass.said.clone() };
        d.passes.status.insert(pass.folder.clone(), FolderStatus { looked_at: now, indexing: false, ..said });
        d.recount(&pass.folder);
        d.passes.looked.insert(pass.folder.clone(), now);
        if pass.walk {
            d.passes.walked.insert(pass.folder.clone());
        }
        d.passes.next_at = 0;
        if pass.bytes > 0 || pass.forgotten > 0 || failed {
            self.ai_record(AiLogEntry {
                at: now,
                purpose: INDEX_PURPOSE.into(),
                server: pass.name,
                sent: pass.bytes,
                outcome: if failed { "failed" } else { "indexed" }.into(),
                ..AiLogEntry::default()
            });
        }
    }

    /// A file `save_to_folder` just saved at `path` in `folder`, taken into the index from the
    /// bytes saved (`data`), with where it came from: the document's id, when it was taken.
    pub(in crate::session::ai::assistant) fn document_saved(
        &mut self,
        folder: &SaveFolder,
        path: &str,
        data: &[u8],
        origin: &Origin,
    ) -> Option<String> {
        self.documents_texts();
        let now = self.clock.now;
        let root = PathBuf::from(&folder.path);
        let own = self.own_data_folders();
        // As the system has it now, so the next look finds it unchanged.
        let seen = match disk::look(&root, path, &own) {
            Ok(Looked::Is(seen)) => seen,
            _ => return None,
        };
        let most = FileCaps::INDEX.file_bytes;
        let d = &mut self.ai.assistant.documents;
        let before = d.book.get(&id_of(&folder.id, path)).cloned();
        let (doc, text) = if data.len() > most {
            (listed(&folder.id, &seen, origin, before.as_ref(), now), String::new())
        } else {
            indexed(&folder.id, &seen, data, origin, before.as_ref(), now)
        };
        let id = doc.id.clone();
        let taken = d.take(doc, text);
        d.recount(&folder.id);
        d.passes.next_at = 0;
        taken.then_some(id)
    }
}
