//! Which computer a data folder is on (issue 128).
//!
//! Which computer a folder last started on is an id kept in the folder (`computer.json`); this
//! computer's own id is kept outside every data folder, so a copied folder (a portable one on a
//! USB stick too) names another computer's. It's kept with the user's preferences, which a
//! cleaner or a reboot leaves alone, and copied into the user's cache folder, where the agents'
//! store reads it: a cache cleared here gets the same id back, so a folder that never moved isn't
//! taken for one that came here. Only when both are lost is a new id made.

use std::io::Read;
use std::path::{Path, PathBuf};

/// In the data folder: the computer it last started on.
pub(crate) const LAST_COMPUTER: &str = "computer.json";
/// In the user's preferences folder and in the cache folder, outside every data folder: this
/// computer's id.
pub const THIS_COMPUTER: [&str; 2] = ["MailCraft", "computer-id"];
/// The most of either file read.
const ID_MAX: u64 = 1024;

/// This computer's id, kept where it's kept for good and copied to the cache folder
/// ([`this_computer`]). None when it can be kept in neither.
pub fn this_computers_id() -> Option<String> {
    let at = |dir: Option<PathBuf>| dir.map(|dir| THIS_COMPUTER.iter().fold(dir, |path, part| path.join(part)));
    at(dirs::cache_dir()).and_then(|cache| this_computer(&at(kept_dir()).unwrap_or_else(|| cache.clone()), &cache))
}

fn read_small(path: &Path) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(ID_MAX).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Whether `id` is one [`this_computer`] makes.
pub(crate) fn usable(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where this computer's id is kept for good: the preferences folder (`~/Library/Preferences`
/// on a Mac, `~/.config` on Linux), which a cleaner or a reboot leaves alone; on Windows the
/// local app data folder, which is already the cache's, and never the roaming one, which other
/// computers share. Never the folder the data folder is in by default (`location::base_root`).
fn kept_dir() -> Option<PathBuf> {
    if cfg!(windows) { dirs::config_local_dir() } else { dirs::preference_dir() }
}

/// This computer's id, kept at `kept` and copied to `cache` (one the cache alone has, from
/// before it was kept, is kept from now on); made the first time. None when it can be kept in
/// neither: a new one each start would take every data folder for one that came here.
pub fn this_computer(kept: &Path, cache: &Path) -> Option<String> {
    let read = |path: &Path| read_small(path).map(|text| text.trim().to_string()).filter(|id| usable(id));
    let (in_kept, in_cache) = (read(kept), read(cache));
    let id = in_kept.clone().or_else(|| in_cache.clone()).unwrap_or_else(|| new_id(kept));
    let save = |path: &Path, was: Option<String>| was.as_deref() == Some(id.as_str()) || save_id(path, &id);
    let kept_ok = save(kept, in_kept);
    let cache_ok = save(cache, in_cache);
    (kept_ok || cache_ok).then_some(id)
}

fn save_id(path: &Path, id: &str) -> bool {
    path.parent().is_some_and(|parent| std::fs::create_dir_all(parent).is_ok()) && write(path, id.as_bytes())
}

/// 128 bits from the system's random keys (`RandomState`), the time and the place.
fn new_id(path: &Path) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let seed = (nanos, std::process::id(), path.to_string_lossy().into_owned());
    let a = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), &seed);
    let b = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), (&seed, a));
    format!("{a:016x}{b:016x}")
}

fn write(path: &Path, bytes: &[u8]) -> bool {
    let written = craft_atomic::WriteOptions::default().with_new_file_permissions(craft_atomic::NewFilePermissions::Private).atomic_write_custom(
        &craft_atomic::RealFs,
        craft_atomic::RenameRetry::platform(),
        path,
        bytes,
    );
    if let Err(e) = &written {
        log::warn!("which computer the data folder is on couldn't be noted ({e})");
    }
    written.is_ok()
}

/// Whether the data folder in `root` came to this computer (`here`) since it last started: it
/// names another computer, or none. It names this one from now on.
pub fn arrived(root: &Path, here: &str) -> bool {
    if last_computer(root).as_deref() == Some(here) {
        return false;
    }
    write(&root.join(LAST_COMPUTER), serde_json::json!({ "computer": here }).to_string().as_bytes());
    true
}

/// The computer the data folder in `root` last started on, when it names one.
pub fn last_computer(root: &Path) -> Option<String> {
    let last = read_small(&root.join(LAST_COMPUTER)).and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())?;
    last["computer"].as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mailcraft-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_arrives_once_on_each_computer() {
        let root = folder("arrives");
        let here = "0123456789abcdef0123456789abcdef";
        assert!(arrived(&root, here), "a folder that names no computer has just come");
        assert!(!arrived(&root, here), "the next start is on the same computer");
        assert!(arrived(&root, "fedcba9876543210fedcba9876543210"), "copied to another");
        assert!(arrived(&root, here), "and back");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn this_computer_keeps_its_id() {
        let top = folder("computer-id");
        let (kept, cache) = (top.join("prefs").join("computer-id"), top.join("cache").join("computer-id"));
        let id = this_computer(&kept, &cache).unwrap();
        assert!(usable(&id));
        assert_eq!(this_computer(&kept, &cache).as_deref(), Some(id.as_str()));
        std::fs::write(&kept, "garbage").unwrap();
        std::fs::write(&cache, "garbage").unwrap();
        assert_ne!(this_computer(&kept, &cache).as_deref(), Some(id.as_str()), "a damaged id is made again");
        std::fs::remove_dir_all(top).unwrap();
    }

    /// This computer's id is kept where no data folder is: never in the folder the data folder is
    /// in by default, or it would go wherever that folder is copied.
    #[test]
    fn this_computers_id_is_kept_outside_the_data_folder() {
        let kept = THIS_COMPUTER.iter().fold(kept_dir().unwrap(), |path, part| path.join(part));
        let root = super::super::base_root().unwrap();
        assert!(!kept.starts_with(&root), "{} is in {}", kept.display(), root.display());
    }
}
