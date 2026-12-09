//! The record, beside the store, of starting afresh: the step a swap of folders is at, written
//! (whole, and to the disk) before each step's first rename, so the next start finishes or undoes
//! it from what the record says rather than from what the folders are called; and the folders
//! set aside that the window hasn't yet said where they are. Only numbers and the folders' own
//! identities are kept: every path is made from the store's, never read from the file. A folder
//! owed its notice is the very one set aside: another that takes its name later (a carry-on's)
//! never is. When the record was copied with its folders (the data folder restored from a backup,
//! moved to another computer or disk), those owed are the copies under their names.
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

/// A folder set aside whose notice the window hasn't confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Owed {
    /// Its number: `agent-store-set-aside-N`.
    pub(super) n: u32,
    /// Its identity on its disk.
    pub(super) folder: u64,
}

/// What the record says.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Journal {
    #[serde(default)]
    pub(super) swap: Option<Swap>,
    /// The folders set aside whose notice the window hasn't confirmed, oldest first.
    #[serde(default)]
    pub(super) owed: Vec<Owed>,
    /// The identity of the folder holding the store when the record was written: another one
    /// says the record, and the folders it names, are copies.
    #[serde(default)]
    pub(super) home: Option<u64>,
}

impl Journal {
    /// The swap `n` done: its folder set aside, `folder`, is owed a notice.
    pub(super) fn done(mut self, n: u32, folder: u64) -> Self {
        self.swap = None;
        self.owed.retain(|owed| owed.n != n);
        self.owed.push(Owed { n, folder });
        let over = self.owed.len().saturating_sub(OWED_MOST);
        self.owed.drain(..over);
        self
    }

    fn valid(&self) -> bool {
        let number = |n: &u32| (1..=SET_ASIDE_MOST).contains(n);
        self.swap.is_none_or(|swap| number(&swap.n)) && self.owed.len() <= OWED_MOST && self.owed.iter().all(|owed| number(&owed.n))
    }
}

fn path(cluster: &Path) -> io::Result<PathBuf> {
    Ok(cluster.parent().ok_or(io::ErrorKind::InvalidInput)?.join(JOURNAL))
}

/// The identity of the folder holding the store in `cluster`.
fn home(cluster: &Path) -> io::Result<Option<u64>> {
    identity(cluster.parent().ok_or(io::ErrorKind::InvalidInput)?)
}

/// Where the store in `cluster` is set aside under the number `n`.
pub(super) fn aside(cluster: &Path, n: u32) -> io::Result<PathBuf> {
    sibling(cluster, &format!("{SET_ASIDE}{n}"))
}

/// The folder set aside that `owed` names, when it's the one there under its name.
pub(super) fn holds(cluster: &Path, owed: &Owed) -> Option<PathBuf> {
    let aside = aside(cluster, owed.n).ok()?;
    (identity(&aside).ok()?? == owed.folder).then_some(aside)
}

/// Whether the folder set aside that `owed` names is gone from its name: nothing is there, or
/// another folder is (the person removed or moved it). One that can't be looked at (permissions,
/// a disk not there) may still be, and isn't gone.
pub(super) fn gone(cluster: &Path, owed: &Owed) -> bool {
    aside(cluster, owed.n).and_then(|aside| identity(&aside)).is_ok_and(|there| there != Some(owed.folder))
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
/// writes it is an error, and nothing is moved on its word. One copied with its folders owes the
/// copies of those it owed, under their names (as they are when it's first read where it is now:
/// [`Journal::copied`]); its swap still names the originals.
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
    if journal.home == home(cluster)? {
        return Ok(journal);
    }
    let copies = |owed: Owed| Some(Owed { folder: identity(&aside(cluster, owed.n).ok()?).ok()??, ..owed });
    Ok(Journal { owed: journal.owed.into_iter().filter_map(copies).collect(), ..journal })
}

impl Journal {
    /// Whether this record, read beside `cluster`, was written elsewhere: then what it owes is
    /// written again, before any other folder can take those names.
    pub(super) fn copied(&self, cluster: &Path) -> bool {
        home(cluster).is_ok_and(|home| home != self.home)
    }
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
    let journal = Journal { home: home(cluster)?, ..journal.clone() };
    write_private(&path, &serde_json::to_vec(&journal).map_err(io::Error::other)?)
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
        let journal = Journal {
            swap: Some(Swap { step: Step::Swapping, n: 3, old: 7, new: Some(9) }),
            owed: vec![Owed { n: 1, folder: 5 }],
            home: home(&cluster)?,
        };
        write(&cluster, &journal)?;
        assert_eq!(read(&cluster)?, journal);
        write(&cluster, &Journal::default())?;
        assert!(!parent.path().join(JOURNAL).exists(), "an empty record goes");
        for bad in [
            &b"{"[..],
            b"7",
            b"{\"owed\":[{\"n\":0,\"folder\":1}]}",
            b"{\"owed\":[{\"n\":1000,\"folder\":1}]}",
            b"{\"owed\":[1]}",
            b"{\"swap\":{\"step\":\"other\",\"n\":1,\"old\":1}}",
        ] {
            std::fs::write(parent.path().join(JOURNAL), bad)?;
            assert_eq!(read(&cluster).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData), "{}", String::from_utf8_lossy(bad));
        }
        std::fs::write(parent.path().join(JOURNAL), vec![b' '; JOURNAL_MAX as usize + 1])?;
        assert_eq!(read(&cluster).map_err(|e| e.kind()), Err(io::ErrorKind::InvalidData), "too long");
        Ok(())
    }

    #[test]
    fn a_notice_is_owed_once_and_the_oldest_give_way() {
        let owed = |n| Owed { n, folder: u64::from(n) };
        let journal = Journal { owed: vec![owed(2), owed(1)], ..Journal::default() }.done(2, 9);
        assert_eq!(journal.owed, [owed(1), Owed { n: 2, folder: 9 }]);
        let many = (1..=OWED_MOST as u32 + 1).fold(Journal::default(), |journal, n| journal.done(n, u64::from(n)));
        assert_eq!(many.owed.len(), OWED_MOST);
        assert_eq!(many.owed.first(), Some(&owed(2)));
    }

    /// A folder owed its notice that's gone from its name is gone: one that can't be looked at
    /// may still be there.
    #[test]
    fn an_owed_folder_is_gone_only_when_its_name_has_none_or_another() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let parent = tempfile::tempdir()?;
        let data = parent.path().join("data");
        let cluster = data.join("agent-store");
        let first = aside(&cluster, 1)?;
        std::fs::create_dir_all(&first)?;
        let owed = Owed { n: 1, folder: identity(&first)?.ok_or(io::ErrorKind::NotFound)? };
        assert!(!gone(&cluster, &owed), "there");
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o000))?;
        let unreadable = gone(&cluster, &owed);
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))?;
        assert!(!unreadable, "can't be looked at: may still be there");
        std::fs::rename(&first, parent.path().join("elsewhere"))?;
        assert!(gone(&cluster, &owed), "nothing under its name");
        std::fs::create_dir(&first)?;
        assert!(gone(&cluster, &owed), "another under its name");
        Ok(())
    }

    /// A folder owed its notice is the very one set aside: another under its name isn't. In a
    /// copy of the data folder, the copies are, under their names, once.
    #[test]
    fn what_is_owed_is_the_folder_set_aside_or_its_copy() -> io::Result<()> {
        let parent = tempfile::tempdir()?;
        let data = parent.path().join("data");
        let cluster = data.join("agent-store");
        let (first, second) = (aside(&cluster, 1)?, aside(&cluster, 2)?);
        std::fs::create_dir_all(&first)?;
        std::fs::create_dir(&second)?;
        let folder = |path: &Path| identity(path)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound));
        let journal = Journal::default().done(1, folder(&first)?).done(2, folder(&second)?);
        write(&cluster, &journal)?;
        assert!(!read(&cluster)?.copied(&cluster));
        assert_eq!(journal.owed.iter().filter_map(|owed| holds(&cluster, owed)).collect::<Vec<_>>(), [first.clone(), second.clone()]);
        // Another folder under the first one's name.
        std::fs::rename(&first, parent.path().join("elsewhere"))?;
        std::fs::create_dir(&first)?;
        let read_back = read(&cluster)?;
        assert_eq!(read_back.owed.iter().filter_map(|owed| holds(&cluster, owed)).collect::<Vec<_>>(), [second]);

        // The data folder copied, without the second.
        let copy = parent.path().join("copy");
        std::fs::create_dir(&copy)?;
        std::fs::rename(&data, parent.path().join("original"))?;
        std::fs::rename(&copy, &data)?;
        std::fs::create_dir(&first)?;
        std::fs::copy(parent.path().join("original").join(JOURNAL), data.join(JOURNAL))?;
        let copied = read(&cluster)?;
        assert!(copied.copied(&cluster));
        assert_eq!(copied.owed, [Owed { n: 1, folder: folder(&first)? }], "the copy of the first; the second isn't there");
        write(&cluster, &copied)?;
        assert!(!read(&cluster)?.copied(&cluster), "home again once written");
        Ok(())
    }
}
