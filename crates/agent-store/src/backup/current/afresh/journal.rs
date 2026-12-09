//! The record, beside the store, of starting afresh: the step a swap of folders is at, written
//! (whole, and to the disk) before each step's first rename, so the next start finishes or undoes
//! it from what the record says rather than from what the folders are called; and the folders
//! set aside that the window hasn't yet said where they are. Only numbers and the folders' own
//! identities are kept: every path is made from the store's, never read from the file.
use super::super::{SET_ASIDE, SET_ASIDE_MOST, sibling, write_private};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Beside the store's folder while a start afresh is under way, or one's notice is owed.
pub(super) const JOURNAL: &str = "agent-store-afresh.json";
/// What the new store's folder, made beside the old one before that's set aside, is called
/// after: `agent-store-afresh-N`, N the number the old one is set aside under.
const AFRESH: &str = "-afresh-";
/// The most of the record read: a few numbers.
const JOURNAL_MAX: u64 = 16 << 10;
/// The most folders set aside whose notice is owed at once.
const OWED_MOST: usize = 64;

/// The step a swap is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Step {
    /// The new store is being made beside the old one, which is still in its place.
    Making,
    /// The old store goes aside, its backup with it, and the new one takes its place.
    Swapping,
    /// The new store didn't open: it goes back to its own name, the old one back to its place.
    PuttingBack,
}

/// A swap under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Swap {
    pub(super) step: Step,
    /// The number of the names: `agent-store-set-aside-N`, `agent-store-afresh-N`.
    pub(super) n: u32,
    /// The old store's folder's identity on its disk, as it was in its place: a copy of these
    /// folders is never taken for them.
    pub(super) old: u64,
    /// The new store's, once it's made.
    #[serde(default)]
    pub(super) new: Option<u64>,
}

/// What the record says.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Journal {
    #[serde(default)]
    pub(super) swap: Option<Swap>,
    /// The numbers of the folders set aside whose notice the window hasn't confirmed, oldest
    /// first.
    #[serde(default)]
    pub(super) owed: Vec<u32>,
}

impl Journal {
    /// The swap `n` done: its folder set aside is owed a notice.
    pub(super) fn done(mut self, n: u32) -> Self {
        self.swap = None;
        self.owed.retain(|&owed| owed != n);
        self.owed.push(n);
        let over = self.owed.len().saturating_sub(OWED_MOST);
        self.owed.drain(..over);
        self
    }

    fn valid(&self) -> bool {
        let number = |n: &u32| (1..=SET_ASIDE_MOST).contains(n);
        self.swap.is_none_or(|swap| number(&swap.n)) && self.owed.len() <= OWED_MOST && self.owed.iter().all(number)
    }
}

fn path(cluster: &Path) -> io::Result<PathBuf> {
    Ok(cluster.parent().ok_or(io::ErrorKind::InvalidInput)?.join(JOURNAL))
}

/// Where the store in `cluster` is set aside under the number `n`.
pub(super) fn aside(cluster: &Path, n: u32) -> io::Result<PathBuf> {
    sibling(cluster, &format!("{SET_ASIDE}{n}"))
}

/// Where the new store for the swap `n` is made.
pub(super) fn made(cluster: &Path, n: u32) -> io::Result<PathBuf> {
    sibling(cluster, &format!("{AFRESH}{n}"))
}

/// A folder's identity on its disk; `None` when it isn't there.
pub(super) fn identity(folder: &Path) -> io::Result<Option<u64>> {
    match std::fs::symlink_metadata(folder) {
        Ok(meta) => Ok(Some(meta.ino())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The record beside `cluster`: none when there's no file. One that doesn't read as this build
/// writes it is an error, and nothing is moved on its word.
pub(super) fn read(cluster: &Path) -> io::Result<Journal> {
    let file = match std::fs::File::open(path(cluster)?) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Journal::default()),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(JOURNAL_MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > JOURNAL_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let journal = serde_json::from_slice::<Journal>(&bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    if !journal.valid() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(journal)
}

/// Write the record beside `cluster` whole, and to the disk; with nothing in it, it goes.
pub(super) fn write(cluster: &Path, journal: &Journal) -> io::Result<()> {
    let path = path(cluster)?;
    if journal.swap.is_none() && journal.owed.is_empty() {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        return sync_parent(&path);
    }
    write_private(&path, &serde_json::to_vec(journal).map_err(io::Error::other)?)
}

/// That the names in the folder holding `path` changed is on the disk.
pub(super) fn sync_parent(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    craft_atomic::sync_file(&std::fs::File::open(parent)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back_and_one_that_doesnt_is_refused() -> io::Result<()> {
        let parent = tempfile::tempdir()?;
        let cluster = parent.path().join("agent-store");
        assert_eq!(read(&cluster)?, Journal::default(), "none");
        let journal = Journal { swap: Some(Swap { step: Step::Swapping, n: 3, old: 7, new: Some(9) }), owed: vec![1] };
        write(&cluster, &journal)?;
        assert_eq!(read(&cluster)?, journal);
        write(&cluster, &Journal::default())?;
        assert!(!parent.path().join(JOURNAL).exists(), "an empty record goes");
        for bad in [&b"{"[..], b"7", b"{\"owed\":[0]}", b"{\"owed\":[1000]}", b"{\"swap\":{\"step\":\"other\",\"n\":1,\"old\":1}}"] {
            std::fs::write(parent.path().join(JOURNAL), bad)?;
            assert_eq!(read(&cluster).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData), "{}", String::from_utf8_lossy(bad));
        }
        std::fs::write(parent.path().join(JOURNAL), vec![b' '; JOURNAL_MAX as usize + 1])?;
        assert_eq!(read(&cluster).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData), "too long");
        Ok(())
    }

    #[test]
    fn a_notice_is_owed_once_and_the_oldest_give_way() {
        let journal = Journal { swap: None, owed: vec![2, 1] }.done(2);
        assert_eq!(journal.owed, [1, 2]);
        let many = (1..=OWED_MOST as u32 + 1).fold(Journal::default(), Journal::done);
        assert_eq!(many.owed.len(), OWED_MOST);
        assert_eq!(many.owed.first(), Some(&2));
    }
}
