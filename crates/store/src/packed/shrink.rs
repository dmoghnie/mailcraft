//! A data file made smaller, giving its free room back to the drive: compacted in place by the
//! database, or copied into a new file that takes its place.
//!
//! Either way the account's file is had to itself at the end ([`Packs::take`]): taken out of the
//! open files with the account marked as opening, so whoever asks for it meanwhile (a sync, a
//! removal, letting it go) waits until it's back (but for a read from the window's thread, refused
//! at once: [`super::no_waiting`]), and taken up only once nothing holds it (a call
//! under way holds it for milliseconds; one that holds it longer than [`TAKE_WAIT`] has it given
//! back, and the compaction refused). Should it fail or panic meanwhile, the file is closed rather
//! than given back, and opened again (checked, when it has to be) the next time it's asked for.
//!
//! In place ([`Packs::compact_in_place`]), the database moves what it keeps to the front of the
//! file and cuts off the end, which can't be stopped and has the file the whole time (125 s,
//! cold, on a 44 GB file). The commit after it is sealed (the compaction records nowhere what's
//! free), and how long it took against the measured cost is kept as the file's pace
//! (`compact.pace` in `META`) for the next one's estimate.
//!
//! By a copy ([`Packs::compact_by_copy`]), every file goes into a new database beside it in key
//! order, in batches as a background writer makes them, compressed again on the way when kept raw
//! (as a build before 0.32 kept attachments): the account goes on being read and written
//! meanwhile, and the copy can be stopped at any batch (it's thrown away). Every key written
//! meanwhile is noted ([`Journal`]); once the copy has every file, the account's file is had to
//! itself, those keys are copied again (compressed as the batches are), the copy sealed, and put
//! in its place, with what recompressing had counted in the old file's `META`. A crash before that
//! leaves the old file as it was (and the copy, removed when the data files next open); the
//! rename that puts it in place is the drive's own, all or nothing, tried again while another
//! program has the file open for a moment, and made to last (`crate::atomic::rename`). A file in
//! pieces that don't add up (damaged) can't be copied as it is: the copy is refused rather than
//! made without it.

use std::time::{Duration, Instant};

use mailcraft_model::job::{PACE_ONE, Work, compact_ms, next_pace};
use redb::CompactionMode;

use super::compact::count;
use super::snapshot::{Copied, replay_journal, seal_copy};
use super::*;
use crate::Shrunk;

/// How long a data file is waited for to be let go of by whoever holds it.
const TAKE_WAIT: Duration = Duration::from_secs(5);
/// How the database compacts a data file in place: what it keeps moved to the front and the end
/// cut off, its pages kept as they are (as before redb 5). Packing its part-filled pages too
/// (`Maximum`) gave nothing back on mail, which is mostly in values bigger than a page: on an
/// imported 1.1 GB file with a folder deleted, 4.6 MiB less given back and a slower compaction.
pub(super) const COMPACTION: CompactionMode = CompactionMode::Balanced;
/// A copy being made of a data file: `<name>.compacting` beside it.
const COPY_EXTENSION: &str = "compacting";

/// An account's data file had to itself ([`Packs::take`]), until it's given back, or closed.
struct Taken<'a> {
    packs: &'a Packs,
    account: &'a str,
    db: Option<Database>,
    /// Dropped last: those waiting for the file look again.
    _opening: Opening<'a>,
}

impl Taken<'_> {
    /// The file open again for everyone, as it is.
    fn give_back(mut self) {
        if let Some(db) = self.db.take() {
            lock(&self.packs.open).dbs.insert(self.account.to_string(), Arc::new(db));
        }
    }
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        // Not given back (an error, a panic, or a copy put in its place): closed, opened again
        // when next asked for (after a panic the database writes nothing, and it's checked then).
        if let Some(db) = self.db.take() {
            lock(&self.packs.open).caches.remove(self.account);
            drop(db);
        }
    }
}

/// A copy being made, removed unless it took the data file's place (or, a backup's, was made
/// whole).
pub(super) struct CopyFile {
    pub(super) path: PathBuf,
    pub(super) kept: bool,
}

impl Drop for CopyFile {
    fn drop(&mut self) {
        if !self.kept
            && let Err(e) = fs::remove_file(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("{}: not removed: {e}", self.path.display());
        }
    }
}

/// Where a copy of the data file at `path` is made.
pub(super) fn copy_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(".");
    name.push(COPY_EXTENSION);
    path.with_file_name(name)
}

/// Whether `name` is a copy a compaction is making, or left when it didn't end (a crash). The
/// data file's extension is matched in any case, as data files are taken (`Archive.MailCraft`,
/// named in the data files' folder as written, and its copy after it); the copy's own is always
/// written as [`copy_path`] writes it.
pub(crate) fn is_copy(name: &str) -> bool {
    let Some(data_file) = name.strip_suffix(COPY_EXTENSION).and_then(|n| n.strip_suffix('.')) else { return false };
    let at = data_file.len().saturating_sub(EXTENSION.len());
    let extension = data_file.get(at..).is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION));
    extension && data_file.get(..at).and_then(|n| n.strip_suffix('.')).is_some_and(|stem| !stem.is_empty())
}

/// The pages a copy is grown to before anything is copied into it ([`grow_first`]), its file's
/// header page apart. Its database then doubles it as it fills, so it lands on this many times a
/// power of two, which [`super::health::settled`] counts on. redb starts a database at 17 pages
/// (64 KiB, and a page for its region tracker; 1 MiB and that page before 4.6, #259), and an
/// allocation of 128 pages there grows it to 17 + 2 × 128.
pub(super) const COPY_GROWN_PAGES: u64 = 273;
/// A table the first growth is written in and taken out of, in one transaction.
const GROWING: TableDefinition<u32, &[u8]> = TableDefinition::new("copy.growing");
/// One value its database gives an allocation of 128 pages (it needs more than 64).
const GROWING_VALUE: usize = 400_000;

/// Grow a new copy to [`COPY_GROWN_PAGES`]: one value of [`GROWING_VALUE`], taken out again in the
/// same transaction. It isn't made durable, so the database doesn't trim the file's end, where
/// the copy goes on. From redb 4.6's start alone, a copy grew by 17 × 2ⁿ pages, and a copy that
/// ended just past a doubling had the end of its file free when it was closed: the database
/// trimmed it then, and doubled it at its next write. Grown this way, the free block a doubling
/// leaves at the file's end is among the first it fills (as from 4.5's start), so a copy keeps
/// the size it was given, which is what Compact said it would give back.
pub(super) fn grow_first(db: &Database) -> io::Result<()> {
    let mut tx = db.begin_write().map_err(disk)?;
    tx.set_durability(redb::Durability::None).map_err(other)?;
    {
        let mut t = tx.open_table(GROWING).map_err(disk)?;
        t.insert(0, vec![0u8; GROWING_VALUE].as_slice()).map_err(disk)?;
    }
    tx.delete_table(GROWING).map_err(disk)?;
    tx.commit().map_err(disk)
}

impl Packs {
    /// `account`'s data file had to itself: opened first (checked, if it has to be), then taken
    /// from the open files once nothing holds it (`None`: it has none, or was let go of). Refused
    /// ([`io::ErrorKind::ResourceBusy`]) when something holds it past [`TAKE_WAIT`].
    fn take<'a>(&'a self, account: &'a str) -> io::Result<Option<Taken<'a>>> {
        if self.db(account, false)?.is_none() {
            return Ok(None);
        }
        let mut open = self.settled(account);
        let Some(mut db) = open.dbs.remove(account) else { return Ok(None) };
        open.opening.insert(account.to_string());
        open.taken.insert(account.to_string());
        drop(open);
        let opening = Opening { packs: self, account };
        // The sealing thread lets go of it (a seal under way ends first); nothing waits to seal it.
        self.seals.forget(account);
        let end = Instant::now().checked_add(TAKE_WAIT);
        loop {
            match Arc::try_unwrap(db) {
                Ok(db) => return Ok(Some(Taken { packs: self, account, db: Some(db), _opening: opening })),
                Err(held) if end.is_some_and(|end| Instant::now() < end) => {
                    db = held;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(held) => {
                    lock(&self.open).dbs.insert(account.to_string(), held);
                    return Err(io::Error::new(io::ErrorKind::ResourceBusy, "the data file is in use; try again in a moment"));
                }
            }
        }
    }

    /// `account`'s data file compacted in place by the database ([`crate::Store::compact_data_file`]);
    /// `None` when it has none.
    pub(crate) fn compact_in_place(&self, account: &str) -> io::Result<Option<Shrunk>> {
        let Some(path) = self.file(account) else { return Ok(None) };
        let Some(mut taken) = self.take(account)? else { return Ok(None) };
        let Some(db) = taken.db.as_mut() else { return Ok(None) };
        let start = Instant::now();
        let before = fs::metadata(&path)?.len();
        let pace = read_meta(&db.begin_read().map_err(disk)?)?.pace;
        #[cfg(test)]
        if let Some(hook) = lock(&self.compact_hook).as_ref() {
            hook()?;
        }
        db.compact(COMPACTION).map_err(other)?;
        let took = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        let moved = before.saturating_sub(fs::metadata(&path)?.len());
        let live = walk(&db.begin_read().map_err(disk)?, false)?.live;
        let pace = next_pace(pace, took, compact_ms(before, moved, PACE_ONE));
        // The compaction records nowhere what's free: sealed, a crash after it reopens at once.
        seal_with(db, &self.seals, account, |tx| write_meta(tx, &[(PACE, pace.to_le_bytes().as_slice())]))?;
        // What the file has over what it keeps, measured once that's written: the database fills
        // out its last region again for it (+1.17 GB on a 16 GB file). Measured before, the card
        // went on to offer that room, which no compaction gives back (issue #221).
        let overhead = overhead_ppm(live, fs::metadata(&path)?.len());
        seal_with(db, &self.seals, account, |tx| write_meta(tx, &[(OVERHEAD, overhead.to_le_bytes().as_slice())]))?;
        let after = fs::metadata(&path)?.len();
        taken.give_back();
        Ok(Some(Shrunk { before, after, elapsed_ms: took, ..Shrunk::default() }))
    }

    /// `account`'s data file copied into a new one that takes its place
    /// ([`crate::Store::copy_data_file`]); `None` when it has none, or is removed meanwhile.
    /// `go_on` hears how far it has come before each batch, and stops it by saying no; `swap`
    /// hears it's about to have the file to itself, and stops it too by saying no.
    pub(crate) fn compact_by_copy(
        &self,
        account: &str,
        go_on: &mut dyn FnMut(Work) -> bool,
        swap: &mut dyn FnMut() -> bool,
    ) -> io::Result<Option<Shrunk>> {
        let Some(path) = self.file(account) else { return Ok(None) };
        let Some(db) = self.db(account, false)? else { return Ok(None) };
        let start = Instant::now();
        let before = fs::metadata(&path)?.len();
        let mut copy = CopyFile { path: copy_path(&path), kept: false };
        match fs::remove_file(&copy.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let _journaling = self.journal(account, &db)?;
        let work = count(&db, None)?;
        drop(db);
        let new = Database::builder().set_cache_size(CACHE).create(&copy.path).map_err(other)?;
        grow_first(&new)?;
        let cancelled = Shrunk { before, after: before, elapsed_ms: 0, cancelled: true, ..Shrunk::default() };
        match self.copy_batches(account, &new, work, go_on)? {
            Copied::All => {}
            Copied::Stopped => return Ok(Some(cancelled)),
            Copied::Gone => return Ok(None),
        }
        // The rest with the file to itself: what was written meanwhile copied again, the copy
        // sealed, closed and put in its place.
        if !swap() {
            return Ok(Some(cancelled));
        }
        let Some(mut taken) = self.take(account)? else { return Ok(None) };
        let journal = self.journaled(account);
        if journal.full {
            taken.give_back();
            return Err(io::Error::other("too much was written to the data file while it was copied; it's tried again later"));
        }
        let Some(db) = taken.db.take() else { return Ok(None) };
        let meta = replay_journal(&db, &new, &journal)?;
        seal_copy(&new, &meta)?;
        drop(new);
        drop(db);
        self.swap_in(account, &mut copy, &path, taken)?;
        let after = fs::metadata(&path)?.len();
        let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        Ok(Some(Shrunk { before, after, elapsed_ms, copied: true, ..Shrunk::default() }))
    }

    /// The copy at `copy` put in the place of `account`'s data file at `path` (had to itself:
    /// `taken`, let go of once it's there), and measured.
    fn swap_in(&self, account: &str, copy: &mut CopyFile, path: &Path, taken: Taken<'_>) -> io::Result<()> {
        // A test's: something holding the file as it's put in place.
        #[cfg(test)]
        if let Some(hook) = lock(&self.compact_hook).as_ref() {
            hook()?;
        }
        crate::atomic::rename(&copy.path, path)?;
        copy.kept = true;
        crate::atomic::sync_folder_of(path);
        drop(taken);
        // What the new file has over what it keeps is the least it can have.
        if let Err(e) = self.compacted(account) {
            log::warn!("{account}: its data file was copied, but what it has over its mail wasn't measured: {e}");
        }
        Ok(())
    }

    /// Copies left by compactions that didn't end (a crash), removed: the data files they were of
    /// are as they were.
    /// Those beside an Outlook data file too (each looked for by its own name: the folder is the
    /// user's).
    pub(super) fn remove_copies(&self) {
        let remove = |path: &Path| match fs::remove_file(path) {
            Ok(()) => log::info!("{}: a copy left by a compaction that didn't end, removed", path.display()),
            Err(e) => log::warn!("{}: not removed: {e}", path.display()),
        };
        if let Ok(rd) = fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                if e.file_name().to_str().is_some_and(is_copy) && e.file_type().is_ok_and(|t| t.is_file()) {
                    remove(&e.path());
                }
            }
        }
        let beside: Vec<PathBuf> = lock(&self.names).values().map(Path::new).filter(|p| p.is_absolute()).map(copy_path).collect();
        for copy in beside {
            if fs::symlink_metadata(&copy).is_ok_and(|m| m.is_file()) {
                remove(&copy);
            }
        }
    }
}
