//! Refill an incomplete pglite extraction from the same executable's bundled runtime, and keep
//! the desktop store's where the system doesn't clear it ([`kept`]).
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

mod kept;
pub use kept::{Held, hold, keep};

/// Refill the desktop runtime cache, also used to check the staged Linux package.
pub const EXTRACT_ARGUMENT: &str = "--extract-agent-store-runtime";

pub async fn extract() -> Result<(), pglite::Error> {
    let cluster = tempfile::tempdir()?;
    let db = pglite::PGlite::open_multi_process(cluster.path(), Default::default()).await?;
    // A vector module built for the packaging machine can load successfully and still crash
    // PostgreSQL on its first distance calculation on another CPU.
    #[cfg(target_os = "linux")]
    let verified = async {
        db.exec("CREATE EXTENSION vector").await?;
        db.query("SELECT '[1,0]'::vector <=> '[0,1]'::vector", &[]).await?;
        Ok(())
    }
    .await;
    let closed = db.close().await;
    #[cfg(target_os = "linux")]
    let closed = verified.and(closed);
    closed
}

fn invalid() -> io::Error {
    io::Error::other("invalid PostgreSQL runtime cache")
}

fn directory(path: &Path, owner: u32) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.uid() != owner || meta.permissions().mode() & 0o022 != 0 {
        return Err(invalid());
    }
    Ok(())
}

/// Publish each missing file in a single operation. Active helpers may still be using
/// the existing files, and simultaneous repairs may publish the same file first.
fn refill(source: &Path, target: &Path, owner: u32) -> io::Result<()> {
    directory(target, owner)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_name() == ".extracted" {
            continue;
        }
        let to = target.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            match fs::DirBuilder::new().mode(0o700).create(&to) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
            refill(&entry.path(), &to, owner)?;
        } else if kind.is_file() {
            match fs::hard_link(entry.path(), &to) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(&to)?.is_file() => {}
                Err(e) => return Err(e),
            }
        } else if kind.is_symlink() {
            // The bundled Linux libpq aliases point at a library in the same directory.
            let link = fs::read_link(entry.path())?;
            if link.file_name().is_none_or(|name| name != link.as_os_str()) {
                return Err(invalid());
            }
            match symlink(&link, &to) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fs::read_link(&to)? == link => {}
                Err(e) => return Err(e),
            }
        } else {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(crate) fn may_be_missing(error: &pglite::Error) -> bool {
    match error {
        pglite::Error::Io(e) => e.kind() == io::ErrorKind::NotFound,
        pglite::Error::Boot(message) => message.starts_with("initdb failed:") || message == "runtime extraction race lost and target invalid",
        pglite::Error::PostmasterStart(message) => {
            message.contains("No such file or directory") || message.starts_with("postmaster exited during startup")
        }
        pglite::Error::Database { sqlstate, .. } => matches!(sqlstate.as_str(), "58P01" | "0A000"),
        _ => false,
    }
}

/// Whether this process's runtime folder is MailCraft's to refill: the temporary folder's, or
/// the one it keeps. A folder the caller chose is theirs to manage, and may be anywhere.
pub(crate) fn repairable() -> bool {
    std::env::var_os(kept::VARIABLE).is_none() || kept::in_use().is_some()
}

pub(crate) fn repair(executable: &Path) -> io::Result<()> {
    let kept = kept::in_use();
    if kept.is_none() && std::env::var_os(kept::VARIABLE).is_some() {
        return Err(invalid());
    }
    // Unpacked beside the folder it refills, on its volume, where hard-link publication is atomic.
    let root = match &kept {
        Some(folder) => folder.parent().ok_or_else(invalid)?.to_path_buf(),
        None => std::env::temp_dir(),
    };
    // Beside a kept folder it is named after it, so it goes with it if it's ever left behind.
    let prefix = match kept.as_deref().and_then(Path::file_name) {
        Some(name) => format!("{}.repair-", name.to_string_lossy()),
        None => "mc-pg-".to_owned(),
    };
    let scratch = tempfile::Builder::new().prefix(&prefix).tempdir_in(&root)?;
    // PostgreSQL limits Unix socket paths to 96 bytes. The alias is private and short
    // even when the folder unpacked into is just below that limit.
    let short = tempfile::Builder::new().prefix("mcpg").tempdir_in("/tmp")?;
    let alias = short.path().join("r");
    symlink(scratch.path().canonicalize()?, &alias)?;
    let status = Command::new(executable)
        .arg(EXTRACT_ARGUMENT)
        .env("TMPDIR", alias)
        // Unpacked whole into the scratch folder, under the name pglite gives it there.
        .env_remove(kept::VARIABLE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(invalid());
    }
    // pglite names the extraction after its embedded archive's fingerprint. The child
    // computes that name, so a different build's files can never fill this extraction.
    let mut entries = fs::read_dir(scratch.path())?.collect::<Result<Vec<_>, _>>()?;
    entries.retain(|entry| entry.file_name().to_string_lossy().starts_with("pglite-rs-runtime-"));
    let [entry] = entries.as_slice() else { return Err(invalid()) };
    if !entry.path().join(".extracted").is_file() {
        return Err(invalid());
    }
    // A kept folder is this build's alone, by its name: the same executable unpacked both.
    let target = kept.unwrap_or_else(|| root.join(entry.file_name()));
    let owner = scratch.path().metadata()?.uid();
    refill(&entry.path(), &target, owner)?;
    // A crashed publication without its completion marker must become reusable too.
    match fs::hard_link(entry.path().join(".extracted"), target.join(".extracted")) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(target.join(".extracted"))?.is_file() => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_aliases_are_published_without_following_links_outside_the_cache() -> io::Result<()> {
        let source = tempfile::tempdir()?;
        let target = tempfile::tempdir()?;
        let owner = target.path().metadata()?.uid();
        fs::write(source.path().join("libpq.so.5.17"), b"fixture")?;
        symlink("libpq.so.5.17", source.path().join("libpq.so"))?;
        refill(source.path(), target.path(), owner)?;
        refill(source.path(), target.path(), owner)?;
        assert_eq!(fs::read(target.path().join("libpq.so"))?, b"fixture");
        let outside = tempfile::tempdir()?;
        fs::create_dir(source.path().join("sub"))?;
        fs::write(source.path().join("sub/resource"), b"private")?;
        symlink(outside.path(), target.path().join("sub"))?;
        assert!(refill(source.path(), target.path(), owner).is_err());
        assert!(!outside.path().join("resource").exists());
        Ok(())
    }
}
