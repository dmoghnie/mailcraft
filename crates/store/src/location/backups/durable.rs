//! A backup made to last before an older one is removed for it: each file it copies, and its
//! `backup.json`, flushed to the disk as it's written (fully on a Mac, plainly where a drive
//! can't), and a dated backup's folders flushed too, so their names last, the new one's before
//! it's renamed and the folder it's in after. Otherwise a power cut, or a drive pulled out
//! without ejecting it, soon after a backup could leave its files empty once the older ones are
//! gone. The data files the store copies are flushed by the store as it seals each copy.

use std::fs::File;
use std::path::Path;

#[cfg(test)]
thread_local! {
    /// Tests: every file and folder flushed on this thread, in order.
    pub(super) static FLUSHED: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `file`, written at `path`, flushed to the disk.
pub(super) fn flush_file(file: &File, path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    FLUSHED.with_borrow_mut(|flushed| flushed.push(path.to_path_buf()));
    let _ = path;
    craft_atomic::sync_file(file)
}

/// The folders in `dir`, deepest first, and `dir` itself flushed, never through a link. Best
/// effort: a drive that can't flush a folder still has the files flushed, and is logged.
pub(super) fn flush_folders(dir: &Path) {
    if let Ok(read) = std::fs::read_dir(dir) {
        for entry in read.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                flush_folders(&entry.path());
            }
        }
    }
    flush_folder(dir);
}

/// The folder `dir` flushed, so the names in it last. Unix only (Windows can't open a folder to
/// flush it); best effort, logged.
pub(super) fn flush_folder(dir: &Path) {
    #[cfg(test)]
    FLUSHED.with_borrow_mut(|flushed| flushed.push(dir.to_path_buf()));
    #[cfg(unix)]
    if let Err(e) = File::open(dir).and_then(|folder| craft_atomic::sync_file(&folder)) {
        log::info!("{}: not flushed: {e}", dir.display());
    }
}
