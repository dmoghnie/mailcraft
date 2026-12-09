//! The folders' moves of starting afresh, each made of renames only and each skipped when it was
//! already done, so the next start can take a swap cut short at any point from the record's
//! step: on, or back. The store's place is never empty while its old folder is half-way back,
//! nor a folder deleted that the record doesn't name as the new store. A folder is taken for the
//! record's only when it's the very one (its identity on the disk): a copy of them never is.
use super::super::{CURRENT, path as backup_path};
use super::journal::{self, Swap};
use std::io;
use std::path::Path;

/// How a step went.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// As the record says: the new store in its place (on), or the old one (back).
    Done,
    /// The folders aren't the ones the record names: nothing was moved.
    NotOurs,
    /// The old store is set aside, but something the record doesn't name is in its place: that
    /// stays, and the old one stays aside.
    Displaced,
}

fn there(path: &Path) -> io::Result<bool> {
    journal::identity(path).map(|identity| identity.is_some())
}

/// Rename `from` to `to`, never over something there, and make it last: in both the folders
/// whose names changed.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if there(to)? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)?;
    journal::sync_parent(to)?;
    if from.parent() != to.parent() {
        journal::sync_parent(from)?;
    }
    Ok(())
}

/// Move the file `from` to `to` when it's there and nothing is at `to`.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(from) {
        Ok(meta) if meta.is_file() && !there(to)? => rename(from, to),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The swap `swap` on: the old store aside, the backup beside it (which doesn't restore, and
/// which the new store's would replace) in it, the new store in its place.
pub(super) fn on(cluster: &Path, swap: &Swap) -> io::Result<Outcome> {
    let aside = journal::aside(cluster, swap.n)?;
    let made = journal::made(cluster, swap.n)?;
    let Some(new) = swap.new else { return Ok(Outcome::NotOurs) };
    match journal::identity(&aside)? {
        Some(identity) if identity == swap.old => {}
        Some(_) => return Ok(Outcome::NotOurs),
        None if journal::identity(cluster)? == Some(swap.old) => rename(cluster, &aside)?,
        None => return Ok(Outcome::NotOurs),
    }
    // Until the swap is recorded done, a backup beside the store is the old one's: the new store
    // keeps none before it's opened.
    if let Some(backup) = backup_path(cluster) {
        move_file(&backup, &aside.join(CURRENT))?;
    }
    match journal::identity(cluster)? {
        Some(identity) if identity == new => Ok(Outcome::Done),
        Some(_) => Ok(Outcome::Displaced),
        None if journal::identity(&made)? == Some(new) => rename(&made, cluster).map(|()| Outcome::Done),
        None => Ok(Outcome::Displaced),
    }
}

/// The swap `swap` back: the new store to its own name, the backup set aside back beside the
/// store, the old store in its place again; then the new store, the record's own, goes.
pub(super) fn back(cluster: &Path, swap: &Swap) -> io::Result<Outcome> {
    let aside = journal::aside(cluster, swap.n)?;
    let made = journal::made(cluster, swap.n)?;
    match journal::identity(&aside)? {
        Some(identity) if identity == swap.old => {
            match journal::identity(cluster)? {
                None => {}
                Some(identity) if Some(identity) == swap.new => rename(cluster, &made)?,
                Some(_) => return Ok(Outcome::Displaced),
            }
            if let Some(backup) = backup_path(cluster) {
                move_file(&aside.join(CURRENT), &backup)?;
            }
            rename(&aside, cluster)?;
        }
        Some(_) => return Ok(Outcome::NotOurs),
        // Back already.
        None => {}
    }
    remove_made(&made, swap.new)?;
    Ok(Outcome::Done)
}

/// For a swap whose folders aren't the record's (a copy of them, as restoring the data folder
/// from a backup makes): none is moved as the record's, but the folder set aside under its
/// number, when there, holds the old store, or its copy, and is owed its notice: its identity.
/// While the store's place is empty, the backup beside it (the old store's, which doesn't
/// restore) goes in with it, so a new store opens there rather than that backup being tried at
/// every start.
pub(super) fn leave(cluster: &Path, swap: &Swap) -> io::Result<Option<u64>> {
    let aside = journal::aside(cluster, swap.n)?;
    match std::fs::symlink_metadata(&aside) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    if journal::identity(cluster)?.is_none()
        && let Some(backup) = backup_path(cluster)
    {
        move_file(&backup, &aside.join(CURRENT))?;
    }
    journal::identity(&aside)
}

/// The new store at `made`, when it's the one the record names (`new`), goes.
pub(super) fn remove_made(made: &Path, new: Option<u64>) -> io::Result<()> {
    match journal::identity(made)? {
        Some(identity) if Some(identity) == new => std::fs::remove_dir_all(made),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::journal::Step;
    use super::*;
    use std::path::PathBuf;

    /// A folder with a file in it saying what it is.
    fn folder(path: &Path, what: &str) -> io::Result<u64> {
        std::fs::create_dir(path)?;
        std::fs::write(path.join("what"), what)?;
        journal::identity(path)?.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn what(path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path.join("what"))
    }

    struct Place {
        _parent: tempfile::TempDir,
        cluster: PathBuf,
        aside: PathBuf,
        made: PathBuf,
        backup: PathBuf,
    }

    fn place() -> io::Result<Place> {
        let parent = tempfile::tempdir()?;
        let cluster = parent.path().join("agent-store");
        let (aside, made) = (journal::aside(&cluster, 1)?, journal::made(&cluster, 1)?);
        let backup = parent.path().join(CURRENT);
        Ok(Place { _parent: parent, cluster, aside, made, backup })
    }

    /// Cut short after any of its renames, the swap goes on from there, and back from there.
    #[test]
    fn a_swap_goes_on_or_back_from_wherever_it_stopped() -> io::Result<()> {
        for renamed in 0..=3 {
            let p = place()?;
            let old = folder(&p.cluster, "old")?;
            let new = folder(&p.made, "new")?;
            std::fs::write(&p.backup, "the old one's")?;
            let swap = Swap { step: Step::Swapping, n: 1, old, new: Some(new) };
            // What a swap cut short after `renamed` renames left.
            if renamed >= 1 {
                std::fs::rename(&p.cluster, &p.aside)?;
            }
            if renamed >= 2 {
                std::fs::rename(&p.backup, p.aside.join(CURRENT))?;
            }
            if renamed >= 3 {
                std::fs::rename(&p.made, &p.cluster)?;
            }
            assert_eq!(on(&p.cluster, &swap)?, Outcome::Done, "on after {renamed}");
            assert_eq!(what(&p.cluster)?, "new");
            assert_eq!(what(&p.aside)?, "old");
            assert_eq!(std::fs::read_to_string(p.aside.join(CURRENT))?, "the old one's");
            assert!(!p.made.exists() && !p.backup.exists());
            assert_eq!(on(&p.cluster, &swap)?, Outcome::Done, "again");

            // Back, cut short after each of its renames too.
            for undone in 0..=3 {
                let q = place()?;
                let old = folder(&q.aside, "old")?;
                std::fs::write(q.aside.join(CURRENT), "the old one's")?;
                let new = folder(&q.cluster, "new")?;
                let swap = Swap { step: Step::PuttingBack, n: 1, old, new: Some(new) };
                if undone >= 1 {
                    std::fs::rename(&q.cluster, &q.made)?;
                }
                if undone >= 2 {
                    std::fs::rename(q.aside.join(CURRENT), &q.backup)?;
                }
                if undone >= 3 {
                    std::fs::rename(&q.aside, &q.cluster)?;
                }
                assert_eq!(back(&q.cluster, &swap)?, Outcome::Done, "back after {undone}");
                assert_eq!(what(&q.cluster)?, "old", "the old store is in its place");
                assert_eq!(std::fs::read_to_string(&q.backup)?, "the old one's");
                assert!(!q.aside.exists() && !q.made.exists(), "the new store, the record's own, is gone");
                assert!(!q.cluster.join(CURRENT).exists());
            }
        }
        Ok(())
    }

    /// Folders that aren't the record's (a copy of them, a stale new store from before) are
    /// never moved or removed on its word.
    #[test]
    fn folders_that_arent_the_records_are_left_as_they_are() -> io::Result<()> {
        let p = place()?;
        folder(&p.cluster, "a copy of the old")?;
        folder(&p.made, "a copy of the new")?;
        let swap = Swap { step: Step::Swapping, n: 1, old: u64::MAX, new: Some(u64::MAX - 1) };
        assert_eq!(on(&p.cluster, &swap)?, Outcome::NotOurs);
        assert_eq!(back(&p.cluster, &Swap { step: Step::PuttingBack, ..swap })?, Outcome::Done, "nothing to put back");
        assert_eq!(what(&p.cluster)?, "a copy of the old");
        assert_eq!(what(&p.made)?, "a copy of the new", "kept: not the record's own");
        assert!(!p.aside.exists());
        assert_eq!(leave(&p.cluster, &swap)?, None, "none set aside");
        Ok(())
    }

    /// The folder set aside under a swap's number that isn't the record's (a copy) is owed, and
    /// takes the backup beside an empty place with it; nothing else moves.
    #[test]
    fn the_copy_of_a_folder_set_aside_is_owed() -> io::Result<()> {
        let p = place()?;
        let copy = folder(&p.aside, "a copy of the old")?;
        folder(&p.made, "a copy of the new")?;
        std::fs::write(&p.backup, "the old one's")?;
        let swap = Swap { step: Step::Swapping, n: 1, old: u64::MAX, new: Some(u64::MAX - 1) };
        assert_eq!(on(&p.cluster, &swap)?, Outcome::NotOurs);
        assert_eq!(leave(&p.cluster, &swap)?, Some(copy));
        assert_eq!(std::fs::read_to_string(p.aside.join(CURRENT))?, "the old one's");
        assert!(!p.cluster.exists() && !p.backup.exists());
        assert_eq!(what(&p.made)?, "a copy of the new", "not moved");

        // A store in its place keeps its backup beside it.
        let q = place()?;
        folder(&q.aside, "a copy of the old")?;
        folder(&q.cluster, "a copy of the new")?;
        std::fs::write(&q.backup, "beside")?;
        assert!(leave(&q.cluster, &swap)?.is_some());
        assert_eq!(std::fs::read_to_string(&q.backup)?, "beside");
        Ok(())
    }
}
