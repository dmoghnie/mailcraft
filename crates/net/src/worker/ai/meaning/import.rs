//! Search by meaning's vectors as the files beside the word index kept them ([`Meanings`]),
//! taken where they're kept now when that's elsewhere ([`MeaningVectors::kept_in_files`]): of
//! the messages a pass would send the model, those whose vector the files hold, made by the
//! same model, are kept from the files instead, at no cost. The files are left as they are,
//! never written again nor deleted: they're there to take from again should the vectors kept
//! elsewhere be lost (a store carried on from a backup, or set aside), and for an older
//! MailCraft. Damaged ones are set aside, as [`Meanings::open`] does; those that can't be read
//! otherwise are passed over, and the mail embedded. So is a vector no model could have made
//! (a part changed on the disk).

use std::collections::HashSet;
use std::sync::Mutex;

use mailcraft_model::search::meaning::could_be_quantized;
use mailcraft_store::Store;
use mailcraft_store::search::Meanings;

use super::super::super::lock;
use super::{MeaningVectors, Todo, VectorsState};

/// Vectors kept a call: each call's request and answer stay small, and one cut short loses
/// little.
pub(super) const BATCH: usize = 64;

/// The accounts whose files were taken from this run, each with its model: read again only
/// where the vectors kept elsewhere lost that model's set. A large mailbox's files are read
/// whole, so they aren't read for every pass.
#[derive(Default)]
pub(in crate::worker) struct FilesTaken(Mutex<HashSet<(String, String)>>);

impl FilesTaken {
    fn has(&self, account: &str, model: &str) -> bool {
        lock(&self.0).contains(&(account.to_string(), model.to_string()))
    }

    fn done(&self, account: &str, model: &str) {
        lock(&self.0).insert((account.to_string(), model.to_string()));
    }
}

/// Where a pass takes from the files, and keeps what it takes.
pub(super) struct Taking<'a> {
    pub store: &'a Store,
    pub vectors: &'a dyn MeaningVectors,
    pub files: &'a FilesTaken,
    pub account: &'a str,
    /// The model whose vectors are taken (its server and name).
    pub model: &'a str,
}

impl Taking<'_> {
    /// Of `todo`, the messages whose vector the files hold kept from them, [`BATCH`] at a time
    /// (`taken` told how many each time, as the pass's progress); those left returned, to
    /// embed. `state` is what the vectors kept elsewhere hold now; `whole`, whether every
    /// folder's list was read (only then is a message not in `todo` sure to have a vector).
    pub(super) fn take_from_files(
        &self,
        state: &VectorsState,
        todo: Vec<Todo>,
        whole: bool,
        stop: &crate::ai::Stop,
        taken: &mut dyn FnMut(usize),
    ) -> Result<Vec<Todo>, String> {
        if self.vectors.kept_in_files() || todo.is_empty() {
            return Ok(todo);
        }
        // A set of this model's kept elsewhere, and the files taken from since this run began:
        // they've nothing more (they're never written now). One lost, they're read again.
        let holds_set = state.model == self.model && state.count > 0;
        if holds_set && self.files.has(self.account, self.model) {
            return Ok(todo);
        }
        // Files that can't be read (no permission, a page the meta names gone) are passed over:
        // only a source now, never written nor mended, they'd fail every pass the same way.
        let kept = match Meanings::open(self.store, self.account) {
            Ok(kept) => kept,
            Err(e) => {
                log::warn!("search by meaning's vectors kept in files couldn't be read, and are passed over: {e}");
                return Ok(todo);
            }
        };
        let dims = kept.vectors().next().map_or(0, |(_, v)| v.len());
        // Another model's can't be compared with this one's, nor those of another length than
        // the set kept (a model changed under its name): left alone, and the mail embedded anew.
        let usable = kept.model() == self.model && dims > 0 && (!holds_set || state.dims == 0 || state.dims == dims);
        let wanted: HashSet<u64> = if usable { todo.iter().map(|t| t.id).filter(|id| kept.has(*id)).collect() } else { HashSet::new() };
        let mut took = HashSet::with_capacity(wanted.len());
        let mut batch = Vec::with_capacity(BATCH);
        // Guard: the files' parts aren't checked as they're read, and where the vectors are kept
        // now refuses a whole batch for one it can't take (a part out of range, or longer than a
        // unit vector's), every pass the same way. Such a vector isn't taken: its message is
        // embedded anew.
        let mut found = kept.vectors().filter(|(id, v)| wanted.contains(id) && could_be_quantized(v));
        while !stop.stopped() {
            batch.extend(found.by_ref().take(BATCH).map(|(id, v)| (id, v.to_vec())));
            if batch.is_empty() {
                break;
            }
            let ids: Vec<u64> = batch.iter().map(|(id, _)| *id).collect();
            self.vectors.add(self.account, self.model, std::mem::take(&mut batch)).map_err(|e| e.to_string())?;
            taken(ids.len());
            took.extend(ids);
        }
        if whole && !stop.stopped() {
            self.files.done(self.account, self.model);
        }
        Ok(todo.into_iter().filter(|t| !took.contains(&t.id)).collect())
    }
}
