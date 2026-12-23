//! Where the desktop store's PostgreSQL runtime is kept: in the user's cache folder, not the
//! temporary one (fork issue 237). pglite unpacks it into the temporary folder and from then on
//! trusts the marker it left there; the system clears that folder of files not read for a few
//! days (macOS, nightly: most of them the first night, their times being the archive's), so
//! nearly every start found the runtime in part, failed once, and refilled it from a second
//! unpacking, minutes of work on a busy computer, which the window took for a store that can't
//! open. Kept where nothing clears it, it is unpacked once a build.
//!
//! One folder a build, named after the executable (pglite takes any folder with its marker for
//! its own runtime, so another build's must never be found under this one's name). The helper
//! holds a lock beside its folder while it runs; a folder no running helper holds is another
//! build's, left behind by an update, and is removed at the next start.
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Command;

/// pglite's variable naming the folder its runtime is unpacked into, in place of one in the
/// temporary folder.
pub(crate) const VARIABLE: &str = "PGLITE_RUNTIME_DIR";
/// In the user's cache folder, beside this computer's id: the runtimes kept.
const ROOT: [&str; 2] = ["MailCraft", "agent-store-runtime"];
/// What the lock beside a kept folder is called after it.
const LOCK: &str = ".lock";
/// How many times a lock removed while it was waited for is taken again.
const LOCK_TRIES: usize = 8;

/// The folder MailCraft keeps runtimes in, made if it isn't there. None when the user has no
/// cache folder, or it isn't this user's alone to write: the temporary folder is used then, as
/// before.
fn root() -> Option<PathBuf> {
    let root = ROOT.iter().fold(dirs::cache_dir()?, |path, part| path.join(part));
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&root).ok()?;
    super::directory(&root, rustix::process::getuid().as_raw()).ok()?;
    Some(root)
}

/// What the build at `executable` calls its folder: MailCraft's version, and the executable's
/// size and time, which a new build changes.
fn key(executable: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let meta = fs::metadata(executable).ok()?;
    let mut said = Vec::with_capacity(24);
    said.extend_from_slice(&meta.len().to_le_bytes());
    said.extend_from_slice(&meta.mtime().to_le_bytes());
    said.extend_from_slice(&meta.mtime_nsec().to_le_bytes());
    let hash = Sha256::digest(&said).iter().take(8).map(|byte| format!("{byte:02x}")).collect::<String>();
    Some(format!("{}-{hash}", env!("CARGO_PKG_VERSION")))
}

/// Have the helper `command` starts, the build at `executable`, keep its runtime in the cache
/// folder. A folder the caller already chose (the gate's, a test's) stays theirs.
pub fn keep(command: &mut Command, executable: &Path) {
    if std::env::var_os(VARIABLE).is_some() {
        return;
    }
    if let Some(folder) = root().zip(key(executable)).map(|(root, key)| root.join(key)) {
        command.env(VARIABLE, folder);
    }
}

/// The folder this process was given for its runtime, when it is one MailCraft keeps: only
/// those are refilled and cleared by MailCraft. Any other is its caller's.
pub(crate) fn in_use() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os(VARIABLE)?);
    let kept = ROOT.iter().fold(dirs::cache_dir()?, |path, part| path.join(part));
    (folder.parent() == Some(kept.as_path()) && folder.file_name().is_some()).then_some(folder)
}

/// A kept runtime folder in use: while this lives, no other MailCraft removes it.
pub struct Held {
    _lock: File,
}

/// Say this process uses the runtime folder it was given, until what's returned is dropped, and
/// remove the folders no process uses. None when the folder isn't one MailCraft keeps, or can't
/// be locked (a home folder on a network): then nothing is removed either.
pub fn hold() -> Option<Held> {
    hold_in(&in_use()?)
}

fn hold_in(folder: &Path) -> Option<Held> {
    let root = folder.parent()?;
    let key = folder.file_name()?.to_str()?;
    let held = lock_shared(&root.join(format!("{key}{LOCK}"))).ok()?;
    forget_unused(root, key);
    Some(Held { _lock: held })
}

/// The lock at `path`, shared. Another process clearing unused folders may have held and
/// removed that very file meanwhile: the lock is then on nothing, and is taken again on the
/// file there now.
fn lock_shared(path: &Path) -> io::Result<File> {
    for _ in 0..LOCK_TRIES {
        let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
        file.lock_shared()?;
        let (held, there) = (file.metadata()?, fs::metadata(path));
        if there.is_ok_and(|there| there.ino() == held.ino() && there.dev() == held.dev()) {
            return Ok(file);
        }
    }
    Err(io::ErrorKind::ResourceBusy.into())
}

/// Remove, from `root`, every kept folder but `ours` that no process holds, with what was left
/// beside it (a folder half unpacked, a refill cut short): another build's, from before an
/// update. Held, exclusively, while it's removed, so a helper starting on it waits and then
/// unpacks it anew.
fn forget_unused(root: &Path, ours: &str) {
    let Ok(entries) = fs::read_dir(root) else { return };
    let names = entries.filter_map(Result::ok).filter_map(|entry| entry.file_name().into_string().ok()).collect::<Vec<_>>();
    for key in names.iter().filter_map(|name| name.strip_suffix(LOCK)).filter(|key| *key != ours) {
        let lock = root.join(format!("{key}{LOCK}"));
        let Ok(file) = File::open(&lock) else { continue };
        if file.try_lock().is_err() {
            continue;
        }
        let (beside, its_lock) = (format!("{key}."), format!("{key}{LOCK}"));
        let its = |name: &&String| *name == key || (name.starts_with(&beside) && **name != its_lock);
        // Every one is tried, whichever fails.
        let mut gone = true;
        for name in names.iter().filter(its) {
            gone &= remove(&root.join(name)).is_ok();
        }
        // Its lock last, and only once the rest is gone: until then it is found again.
        if gone {
            let _ = fs::remove_file(&lock);
        }
    }
}

/// Remove what's at `path`, whatever it is, without following a link.
fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_names_its_own_folder() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let (one, other) = (folder.path().join("one"), folder.path().join("other"));
        fs::write(&one, b"a build")?;
        fs::write(&other, b"another build")?;
        let first = key(&one).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(key(&one), Some(first.clone()), "the same build, the same folder");
        assert_ne!(key(&other), Some(first.clone()), "another build never finds this one's runtime");
        assert!(first.starts_with(concat!(env!("CARGO_PKG_VERSION"), "-")), "{first}");
        assert_eq!(key(&folder.path().join("none")), None);
        Ok(())
    }

    /// A folder left by another build goes at the next start, with what was left beside it;
    /// one a running helper holds stays, as does what isn't a kept folder's.
    #[test]
    fn only_folders_no_helper_holds_are_removed() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let at = |name: &str| root.path().join(name);
        for key in ["0.1.0-old", "0.2.0-running", "0.3.0-ours"] {
            fs::create_dir_all(at(key).join("bin"))?;
            fs::write(at(key).join("bin/postgres"), b"fixture")?;
        }
        fs::create_dir(at("0.1.0-old.staging-7"))?;
        fs::write(at("0.1.0-old.lock"), b"")?;
        fs::write(at("unrelated"), b"kept")?;
        let running = hold_in(&at("0.2.0-running")).ok_or(io::ErrorKind::ResourceBusy)?;
        let ours = hold_in(&at("0.3.0-ours")).ok_or(io::ErrorKind::ResourceBusy)?;
        assert!(!at("0.1.0-old").exists() && !at("0.1.0-old.staging-7").exists() && !at("0.1.0-old.lock").exists());
        assert!(at("0.2.0-running/bin/postgres").is_file(), "held by a running helper");
        assert!(at("0.3.0-ours/bin/postgres").is_file() && at("unrelated").is_file());
        // That helper ended: its folder goes at the next start of another build.
        drop(running);
        forget_unused(root.path(), "0.3.0-ours");
        assert!(!at("0.2.0-running").exists() && !at("0.2.0-running.lock").exists());
        assert!(at("0.3.0-ours/bin/postgres").is_file());
        drop(ours);
        Ok(())
    }

    /// The lock file removed while it was waited for (its folder was being cleared) isn't the
    /// one held: the one there now is.
    #[test]
    fn a_lock_is_held_on_the_file_there_now() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("0.1.0-key.lock");
        let first = lock_shared(&path)?;
        fs::remove_file(&path)?;
        let second = lock_shared(&path)?;
        assert_eq!(second.metadata()?.ino(), fs::metadata(&path)?.ino());
        assert_ne!(first.metadata()?.ino(), second.metadata()?.ino());
        Ok(())
    }
}
