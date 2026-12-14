//! A data file copied while it goes on being read and written: every file goes into a new
//! database in key order, a batch at a time ([`Packs::copy_batches`]), with the data file let go
//! of between batches, so a sync, a removal or a write from the window goes first. Every key
//! written meanwhile is noted ([`Journal`]), to be copied again once the batches are done, as a
//! compaction by a copy does at its end (`shrink.rs`). Only one copy of an account's data file is
//! made at a time.
//!
//! A backup's copy ([`Packs::snapshot`]) is of the file as it was at one moment, without ever
//! having it to itself: once the batches are done, one read transaction is begun (the moment),
//! then the keys noted so far are taken and copied again from that transaction, with `META`.
//! A key not noted wasn't written after its batch was read, so its batch has it as it was at the
//! moment; every key written was noted before its commit (`commit.rs`), so each commit the moment
//! sees is in what's taken. One noted for a commit after the moment is read as it was at the
//! moment too. The transaction lasts only while the noted keys are copied, so a removal, or the
//! file's growing, doesn't wait on it.

use std::collections::BTreeSet;
use std::fs::OpenOptions;

use mailcraft_model::job::Work;
use redb::backends::FileBackend;

use super::compact::{BIGGEST, Next, batch_after, compress, count};
use super::shrink::CopyFile;
use super::*;
use crate::Snapshot;

/// The most keys a copy notes as written meanwhile: past it, so much changed that the copy is
/// given up (and tried again later).
pub(super) const JOURNAL_MAX: usize = 200_000;
/// A batch of a copy holds at most this much as kept (one file bigger alone), and this many files.
const COPY_BYTES: usize = crate::BACKGROUND_COMMIT;
const COPY_FILES: usize = 4096;

/// The end of the name of the copy a backup locked with a password makes of a data file beside
/// it, to seal (`.zoe@studio.example.mailcraft.locking.partial`): unsealed mail, never left.
const SEALING_COPY: &str = ".locking.partial";

/// Where a locked backup makes its copy of the data file at `data_file`, to seal it.
pub(crate) fn sealing_copy_path(data_file: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(data_file.file_name().unwrap_or_default());
    name.push(SEALING_COPY);
    data_file.with_file_name(name)
}

/// Whether `name` is a copy [`sealing_copy_path`] names: of a data file (its extension in any
/// case, as data files are taken).
fn is_sealing_copy(name: &str) -> bool {
    let Some(data_file) = name.strip_prefix('.').and_then(|n| n.strip_suffix(SEALING_COPY)) else { return false };
    let at = data_file.len().saturating_sub(EXTENSION.len());
    let extension = data_file.get(at..).is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION));
    extension && data_file.get(..at).and_then(|n| n.strip_suffix('.')).is_some_and(|stem| !stem.is_empty())
}

impl Packs {
    /// Copies a locked backup made to seal and didn't remove (MailCraft ended as it sealed),
    /// removed: they hold the mail unsealed, which is in the data files still, or was removed
    /// with its account since.
    pub(super) fn remove_sealing_copies(&self) {
        let Ok(rd) = fs::read_dir(&self.dir) else { return };
        for e in rd.flatten() {
            if !(e.file_name().to_str().is_some_and(is_sealing_copy) && e.file_type().is_ok_and(|t| t.is_file())) {
                continue;
            }
            match fs::remove_file(e.path()) {
                Ok(()) => log::info!("{}: a copy left by a locked backup that didn't end, removed", e.path().display()),
                Err(e2) => log::warn!("{}: not removed: {e2}", e.path().display()),
            }
        }
    }
}

/// The keys written to an account's data file while it's copied.
#[derive(Debug, Default)]
pub(super) struct Journal {
    keys: BTreeSet<String>,
    /// More than [`JOURNAL_MAX`]: the copy is given up.
    pub(super) full: bool,
}

/// An account's copy noting what's written, given up however the copy ends.
pub(super) struct Journaling<'a>(&'a Packs, &'a str);

impl Drop for Journaling<'_> {
    fn drop(&mut self) {
        lock(&self.0.copying).remove(self.1);
    }
}

/// A file's bytes as kept (`v`, its value in `FILES`: whole, or the note of one in pieces read
/// from `pieces`); `None` when it's damaged.
fn kept_bytes<P>(key: &str, v: &[u8], pieces: Option<&P>) -> io::Result<Option<Vec<u8>>>
where
    P: ReadableTable<(&'static str, u32), &'static [u8]>,
{
    let mut out = Vec::with_capacity(kept_room(v));
    let len = kept_of(key, v, pieces, |piece| out.extend_from_slice(piece))?;
    Ok(len.map(|_| out))
}

/// The files of a copy's batch, as kept, and where it got to.
#[derive(Default)]
struct CopyBatch {
    files: Vec<(String, Vec<u8>)>,
    last: Option<String>,
    looked_bytes: u64,
    /// Damaged files (pieces missing): a copy would be without them, so none is made.
    damaged: u64,
    end: bool,
}

/// Files in pieces that don't add up (damaged), as many as this: a copy would be without them.
#[derive(Debug)]
struct DamagedFiles(u64);

impl std::fmt::Display for DamagedFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} file(s) in the data file are damaged and a copy would be without them, so it wasn't copied", self.0)
    }
}

impl std::error::Error for DamagedFiles {}

/// A copy refused because the data file has files in pieces that don't add up.
fn damaged_refused(damaged: u64) -> io::Error {
    io::Error::other(DamagedFiles(damaged))
}

/// How many damaged files refused a copy, when that's why `e` came.
fn damaged_in(e: &io::Error) -> Option<u64> {
    e.get_ref().and_then(|inner| inner.downcast_ref::<DamagedFiles>()).map(|d| d.0)
}

/// `files` (key, as kept) written to a copy, what an earlier build kept raw compressed on the way.
fn put_copied(t: &mut Tables<'_>, files: &[(String, Vec<u8>)]) -> io::Result<()> {
    let raw: Vec<usize> = files.iter().enumerate().filter(|(_, (k, v))| to_compress(k, v)).map(|(i, _)| i).collect();
    let packed = compress(&raw.iter().filter_map(|i| files.get(*i).map(|(_, v)| v.as_slice())).collect::<Vec<_>>());
    let mut packed = raw.into_iter().zip(packed).filter_map(|(i, p)| Some((i, p?))).peekable();
    for (i, (key, kept)) in files.iter().enumerate() {
        match packed.next_if(|(at, _)| *at == i) {
            Some((_, p)) => t.put_kept(key, &p)?,
            None => t.put_kept(key, kept)?,
        }
    }
    Ok(())
}

/// The next batch of every file after `after` (from the start: `None`), up to [`COPY_BYTES`] (one
/// file bigger alone) and [`COPY_FILES`].
fn read_copy_batch(db: &Database, after: Option<&str>) -> io::Result<CopyBatch> {
    let mut b = CopyBatch::default();
    let tx = db.begin_read().map_err(disk)?;
    let Some(files) = files_of(&tx).map_err(disk)? else { return Ok(CopyBatch { end: true, ..b }) };
    let pieces = pieces_of(&tx).map_err(disk)?;
    let mut bytes = 0usize;
    let (last, end) = batch_after(&files, after, |key, v| {
        let kept = usize::try_from(pieced_len(v).unwrap_or(v.len() as u64)).unwrap_or(usize::MAX);
        if b.files.len() >= COPY_FILES || (!b.files.is_empty() && bytes.saturating_add(kept) > COPY_BYTES) {
            return Ok(Next::Full);
        }
        b.looked_bytes = b.looked_bytes.saturating_add(kept as u64);
        match kept_bytes(key, v, pieces.as_ref())? {
            Some(file) => {
                bytes = bytes.saturating_add(file.len());
                b.files.push((key.to_string(), file));
            }
            None => b.damaged = b.damaged.saturating_add(1),
        }
        Ok(Next::Took)
    })?;
    Ok(CopyBatch { last, end, ..b })
}

/// Every batch a copy of `db` would read, as many as it takes (the fuzz target's), with how
/// many files they hold.
pub(super) fn read_all_batches(db: &Database) -> io::Result<usize> {
    let (mut after, mut files) = (None::<String>, 0usize);
    loop {
        let b = read_copy_batch(db, after.as_deref())?;
        files = files.saturating_add(b.files.len());
        // Each batch moves on, or ends: a key repeated would be a loop.
        if b.end || b.last.is_none() || b.last == after {
            return Ok(files);
        }
        after = b.last;
    }
}

/// Whether a file as kept is kept raw and would be compressed again on the way.
fn to_compress(key: &str, kept: &[u8]) -> bool {
    kept.len() >= DEFLATE_MIN && kept.len() as u64 <= BIGGEST && !kept.starts_with(DEFLATED) && !key.starts_with(SEARCH)
}

/// How copying a data file's batches ended ([`Packs::copy_batches`]).
pub(super) enum Copied {
    /// Every file is in the copy.
    All,
    /// Stopped by whoever asked for it.
    Stopped,
    /// The account's data file is gone (the account removed).
    Gone,
}

/// The keys `journal` noted as written to the data file `db` (had to itself) while it was copied,
/// copied again into `new` (those gone, removed from it): what `db`'s `META` has, to carry over.
pub(super) fn replay_journal(db: &Database, new: &Database, journal: &Journal) -> io::Result<Meta> {
    replay_from(&db.begin_read().map_err(disk)?, new, journal)
}

/// The keys `journal` noted, copied again into `new` as the data file's read transaction `tx`
/// has them (those it hasn't, removed from it): what its `META` has, to carry over.
fn replay_from(tx: &redb::ReadTransaction, new: &Database, journal: &Journal) -> io::Result<Meta> {
    let files = tx.open_table(FILES).map_err(disk)?;
    let pieces = pieces_of(tx).map_err(disk)?;
    let (mut now, mut gone) = (Vec::new(), Vec::new());
    for key in &journal.keys {
        match files.get(key.as_str()).map_err(disk)? {
            Some(v) => match kept_bytes(key, v.value(), pieces.as_ref())? {
                Some(kept) => now.push((key.clone(), kept)),
                None => return Err(damaged_refused(1)),
            },
            None => gone.push(key),
        }
    }
    write_copy(new, |t| {
        put_copied(t, &now)?;
        for key in gone {
            t.remove(key)?;
        }
        Ok(())
    })?;
    read_meta(tx)
}

/// The copy `new` sealed, and on the disk: everything in it is kept as this build keeps it, with
/// what recompressing counted in the old file (its `meta`) carried over, and whose it is.
pub(super) fn seal_copy(new: &Database, meta: &Meta) -> io::Result<()> {
    let mut tx = new.begin_write().map_err(disk)?;
    tx.set_quick_repair(true);
    let counted = [(DEFLATE, DEFLATE_NOW), (PACE, meta.pace), (STAYED_RAW, meta.stayed_raw), (SAVED, meta.saved), (PASSED, meta.passed)];
    let counted: Vec<(&str, [u8; 8])> = counted.iter().map(|(k, v)| (*k, v.to_le_bytes())).collect();
    let mut values: Vec<(&str, &[u8])> = counted.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    // Still the account of the data folder it was.
    if let Some(owner) = &meta.owner {
        values.push((OWNER, owner.as_slice()));
    }
    write_meta(&tx, &values)?;
    tx.commit().map_err(disk)
}

/// A write transaction of the copy `db`, not waited for to the disk (the seal at its end is).
fn write_copy(db: &Database, f: impl FnOnce(&mut Tables<'_>) -> io::Result<()>) -> io::Result<()> {
    let mut tx = db.begin_write().map_err(disk)?;
    tx.set_durability(redb::Durability::None).map_err(other)?;
    {
        let mut t = Tables { files: tx.open_table(FILES).map_err(disk)?, pieces: tx.open_table(PIECES).map_err(disk)?, touched: None };
        f(&mut t)?;
    }
    tx.commit().map_err(disk)
}

impl Packs {
    /// Whether `account`'s data file is being copied: what's written to it is noted.
    pub(super) fn copying(&self, account: &str) -> bool {
        lock(&self.copying).contains_key(account)
    }

    /// `keys` were written to `account`'s data file while it's copied.
    pub(super) fn copied_again(&self, account: &str, keys: Vec<String>) {
        if let Some(j) = lock(&self.copying).get_mut(account) {
            j.keys.extend(keys);
            if j.keys.len() > JOURNAL_MAX {
                j.full = true;
                j.keys.clear();
            }
        }
    }

    /// What's written to `account`'s data file `db` noted from here on, until the guard is
    /// dropped. Refused ([`io::ErrorKind::ResourceBusy`]) while it's being copied already.
    pub(super) fn journal<'a>(&'a self, account: &'a str, db: &Database) -> io::Result<Journaling<'a>> {
        // The writer taken once after: a write that began before and didn't see it has committed
        // by then, and the copy reads what it wrote.
        {
            let mut copying = lock(&self.copying);
            // Refused before anything is put in: the copy under way keeps the keys it noted.
            if copying.contains_key(account) {
                return Err(io::Error::new(io::ErrorKind::ResourceBusy, "the data file is being copied already"));
            }
            copying.insert(account.to_string(), Journal::default());
        }
        let journaling = Journaling(self, account);
        drop(db.begin_write().map_err(disk)?);
        Ok(journaling)
    }

    /// The keys noted as written to `account`'s data file so far, taken: it goes on noting
    /// from none.
    pub(super) fn journaled(&self, account: &str) -> Journal {
        lock(&self.copying).get_mut(account).map(std::mem::take).unwrap_or_default()
    }

    /// Every file of `account`'s data file copied into `new`, a batch at a time, with the file let
    /// go of between them; `go_on` hears how far it has come (out of `work`) before each.
    pub(super) fn copy_batches(&self, account: &str, new: &Database, mut work: Work, go_on: &mut dyn FnMut(Work) -> bool) -> io::Result<Copied> {
        let (mut after, mut damaged) = (None::<String>, 0u64);
        loop {
            if !go_on(work) {
                return Ok(Copied::Stopped);
            }
            // Let go of between batches: a removal, or a write from the window, goes first.
            let Some(db) = self.db(account, false)? else { return Ok(Copied::Gone) };
            let batch = read_copy_batch(&db, after.as_deref())?;
            drop(db);
            damaged = damaged.saturating_add(batch.damaged);
            if damaged > 0 {
                return Err(damaged_refused(damaged));
            }
            write_copy(new, |t| put_copied(t, &batch.files))?;
            work.done = work.done.saturating_add(batch.files.len() as u64).saturating_add(batch.damaged).min(work.total);
            work.bytes_done = work.bytes_done.saturating_add(batch.looked_bytes).min(work.bytes_total);
            if batch.last.is_some() {
                after = batch.last;
            }
            if batch.end {
                return Ok(Copied::All);
            }
            std::thread::yield_now();
        }
    }

    /// `account`'s data file copied into a new file at `target`, as it was at one moment (see the
    /// module's notes), never had to itself ([`crate::Store::snapshot_data_file`]).
    pub(crate) fn snapshot(&self, account: &str, target: &Path, go_on: &mut dyn FnMut(Work) -> bool) -> io::Result<Snapshot> {
        let Some(db) = self.db(account, false)? else { return Ok(Snapshot::Gone) };
        let _journaling = match self.journal(account, &db) {
            Ok(j) => j,
            Err(e) if e.kind() == io::ErrorKind::ResourceBusy => return Ok(Snapshot::Busy),
            Err(e) => return Err(e),
        };
        let work = count(&db, None)?;
        drop(db);
        // Made new: a file already there is someone's, and is never removed.
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(target)?;
        let mut copy = CopyFile { path: target.to_path_buf(), kept: false };
        // Dropped (closed) before `copy` removes the file.
        let new = Database::builder().set_cache_size(CACHE).create_with_backend(FileBackend::new(file)).map_err(other)?;
        let damaged = |e: io::Error| damaged_in(&e).map(Snapshot::Damaged).ok_or(e);
        match self.copy_batches(account, &new, work, go_on) {
            Ok(Copied::All) => {}
            Ok(Copied::Stopped) => return Ok(Snapshot::Stopped),
            Ok(Copied::Gone) => return Ok(Snapshot::Gone),
            Err(e) => return damaged(e),
        }
        let Some(db) = self.db(account, false)? else { return Ok(Snapshot::Gone) };
        // The moment the copy is of: every commit it sees noted what it wrote before it committed.
        let tx = db.begin_read().map_err(disk)?;
        #[cfg(test)]
        if let Some(hook) = lock(&self.snapshot_hook).as_ref() {
            hook();
        }
        let journal = self.journaled(account);
        if journal.full {
            return Ok(Snapshot::TooMuchWritten);
        }
        let meta = match replay_from(&tx, &new, &journal) {
            Ok(meta) => meta,
            Err(e) => return damaged(e),
        };
        drop(tx);
        drop(db);
        seal_copy(&new, &meta)?;
        drop(new);
        let size = fs::metadata(target)?.len();
        copy.kept = true;
        Ok(Snapshot::Made { size })
    }
}
