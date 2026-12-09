//! The store: an account's data file made smaller, giving the room it has free back to the drive,
//! or copied as it was at one moment for a backup (the native data files only: a store in memory
//! has nothing to give back, nor a data file to copy).

use mailcraft_model::job::Work;

use crate::*;

/// What making a data file smaller did ([`Store::compact_data_file`], [`Store::copy_data_file`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shrunk {
    /// The file's size before and after.
    pub before: u64,
    pub after: u64,
    pub elapsed_ms: u64,
    /// It was copied into a new file that took its place.
    pub copied: bool,
    /// The copy was stopped: thrown away, the file as it was.
    pub cancelled: bool,
}

/// How copying a data file as it was at one moment ended ([`Store::snapshot_data_file`]). Only
/// [`Snapshot::Made`] leaves a file at the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snapshot {
    /// The copy is at the target, every file in it as it was at one moment: its size.
    Made { size: u64 },
    /// Stopped by whoever asked for it.
    Stopped,
    /// The account has no data file, or was removed meanwhile.
    Gone,
    /// The data file is being copied already (a compaction, or another backup): tried again later.
    Busy,
    /// So much was written to the data file meanwhile that what changed wasn't kept track of:
    /// tried again later.
    TooMuchWritten,
    /// This many files in the data file are damaged (pieces missing), and a copy would be
    /// without them, so none was made: the data file is copied byte for byte instead.
    Damaged(u64),
}

impl Store {
    /// An account's data file compacted in place: everything it keeps moved to the front and the
    /// end given back to the drive. Nothing else of the account is read or written meanwhile
    /// (whoever asks waits for it), and it can't be stopped: 125 s, cold, for a 44 GB file, so
    /// it's asked for knowing how long it may take ([`DataFileHealth::exclusive_ms`]). A kill
    /// meanwhile loses nothing; the file is checked as it next opens. Refused when something holds
    /// the file for seconds (`ResourceBusy`); `None` when the account has no data file.
    pub fn compact_data_file(&self, account: &str) -> Result<Option<Shrunk>> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((x, a)) = self.in_data_file(account) {
            return x.compact_in_place(&a).map_err(|source| StoreError::Io { path: a, source });
        }
        let _ = account;
        Ok(None)
    }

    /// An account's data file copied into a new one beside it that takes its place, compressing
    /// again on the way what a build before 0.32 kept raw: the account is read and written as
    /// ever meanwhile (what's written is copied again at the end, with the file to itself for
    /// that and the swap). It needs room for the copy on the drive. `go_on` hears how far it has
    /// come before each batch, and stops it by saying no (the copy is thrown away); `swap` hears
    /// just before the file is had to itself for the end, and stops it too by saying no. `None`
    /// when the account has no data file, or is removed meanwhile. Refused when files in it are
    /// damaged (a copy would be without them).
    pub fn copy_data_file(&self, account: &str, go_on: &mut dyn FnMut(Work) -> bool, swap: &mut dyn FnMut() -> bool) -> Result<Option<Shrunk>> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((x, a)) = self.in_data_file(account) {
            return x.compact_by_copy(&a, go_on, swap).map_err(|source| StoreError::Io { path: a, source });
        }
        let _ = (account, go_on, swap);
        Ok(None)
    }

    /// The accounts kept in a data file now, each with its data file (which may not be made yet):
    /// what a backup copies with [`Store::snapshot_data_file`]. None for a store without data files.
    pub fn data_files_kept(&self) -> Vec<(String, std::path::PathBuf)> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(x) = self.data_files() {
            return x.files().into_iter().filter(|(account, _)| !self.is_online_only(account)).collect();
        }
        Vec::new()
    }

    /// An account's data file copied into a new file at `target`, every file in it as it was at
    /// one moment, while the account goes on being read and written as ever: nothing has the
    /// file to itself, not even at the end, so a read from the window is never refused. What's
    /// kept raw is compressed on the way, as a compaction's copy is, and the copy is still the
    /// account's (its owner record). `go_on` hears how far it has come before each batch, and
    /// stops it by saying no. Whatever way it ends but [`Snapshot::Made`], the file it made at
    /// `target` is removed; a file already there is never touched (`AlreadyExists`).
    pub fn snapshot_data_file(&self, account: &str, target: &std::path::Path, go_on: &mut dyn FnMut(Work) -> bool) -> Result<Snapshot> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((x, a)) = self.in_data_file(account) {
            return x.snapshot(&a, target, go_on).map_err(|source| StoreError::Io { path: a, source });
        }
        let _ = (account, target, go_on);
        Ok(Snapshot::Gone)
    }
}
