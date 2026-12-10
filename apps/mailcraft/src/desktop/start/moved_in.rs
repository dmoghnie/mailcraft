//! A data folder that came from another computer (issue 128): passwords and model keys stay in
//! the system keychain, which doesn't travel with the folder. On the first start of a data folder
//! on this computer, the accounts and the models and MCP servers whose password or key the
//! keychain here doesn't have are listed for the window to say, once.
//!
//! Which computer a folder last started on is an id kept in the folder (`computer.json`); this
//! computer's own id is kept outside every data folder, so a copied folder (a portable one on a
//! USB stick too) names another computer's. It's kept with the user's preferences, which a
//! cleaner or a reboot leaves alone, and copied into the user's cache folder, where the agents'
//! store reads it: a cache cleared here gets the same id back, so a folder that never moved isn't
//! taken for one that came here. Only when both are lost is a new id made.
//!
//! A backup schedule the folder brings (`backups.json`) names the other computer's folder and set
//! of backups: it's turned off on arrival, so nothing here backs up into a folder that may not be
//! there, or prunes that computer's backups as this one's.

use std::io::Read;
use std::path::{Path, PathBuf};

use mailcraft_engine::Session;
use mailcraft_engine::store::location::backups;
use mailcraft_net::worker::Credentials;

/// In the data folder: the computer it last started on.
const LAST_COMPUTER: &str = "computer.json";
/// In the user's preferences folder and in the cache folder, outside every data folder: this
/// computer's id.
const THIS_COMPUTER: [&str; 2] = ["MailCraft", "computer-id"];
/// The most of either file read.
const ID_MAX: u64 = 1024;

/// What the keychain here lacks when the data folder in `root` last started on another computer
/// (or never said which): the accounts' addresses, then the models' and MCP servers' names.
/// Nothing on a start on the same computer, and the keychain isn't looked at then.
pub(crate) fn kept_elsewhere(session: &Session, creds: &dyn Credentials, root: Option<&Path>) -> (Vec<String>, Vec<String>) {
    let at = |dir: Option<PathBuf>| dir.map(|dir| THIS_COMPUTER.iter().fold(dir, |path, part| path.join(part)));
    let here = at(dirs::cache_dir()).and_then(|cache| this_computer(&at(kept_dir()).unwrap_or_else(|| cache.clone()), &cache));
    match (root, here) {
        (Some(root), Some(here)) if came_here(root, &here) => missing(session, creds),
        _ => (Vec::new(), Vec::new()),
    }
}

fn read_small(path: &Path) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(ID_MAX).read_to_string(&mut text).ok()?;
    Some(text)
}

fn usable(id: &str) -> bool {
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
fn this_computer(kept: &Path, cache: &Path) -> Option<String> {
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
fn arrived(root: &Path, here: &str) -> bool {
    let file: PathBuf = root.join(LAST_COMPUTER);
    let last = read_small(&file).and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    if last.as_ref().and_then(|last| last["computer"].as_str()) == Some(here) {
        return false;
    }
    write(&file, serde_json::json!({ "computer": here }).to_string().as_bytes());
    true
}

/// [`arrived`], with the data folder's backup schedule turned off when it did.
fn came_here(root: &Path, here: &str) -> bool {
    if !arrived(root, here) {
        return false;
    }
    if backups::turn_off_moved_in(root) {
        log::info!("the data folder came from another computer: its backups on a schedule are turned off");
    }
    true
}

/// The accounts with a server whose password (or browser sign-in), or outgoing server's own
/// password, this keychain doesn't have, but for a portable copy's accounts that keep none on
/// purpose; then the models and MCP servers set up with a key it doesn't have.
pub(crate) fn missing(session: &Session, creds: &dyn Credentials) -> (Vec<String>, Vec<String>) {
    let accounts = session
        .accounts
        .iter()
        .map(|a| &a.config)
        .filter(|c| c.has_server() && creds.remembered(c) != Some(false))
        .filter(|c| creds.get(c).is_none() || (c.smtp_username.is_some() && creds.get_smtp(c).is_none()))
        .map(|c| c.email.clone())
        .collect();
    let ai = &session.prefs.ai;
    let models = ai.profiles.iter().filter(|p| p.has_key && creds.get_key(&p.id).is_none()).map(|p| p.name.clone());
    let servers = ai.mcp.iter().filter(|s| s.has_key && creds.get_key(&s.key_name()).is_none()).map(|s| s.name.clone());
    (accounts, models.chain(servers).collect())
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

    /// A folder's backup schedule names the computer it was set on's folder and set: off once
    /// the folder comes here, and left as it's set here on the next start.
    #[test]
    fn a_backup_schedule_is_turned_off_when_its_folder_comes_from_another_computer() {
        let root = folder("moved-schedule");
        let (here, there) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        assert!(came_here(&root, there));
        let schedule = backups::Schedule { every: backups::Every::Day, ..backups::read_schedule(&root).unwrap() };
        backups::write_schedule(&root, &schedule).unwrap();
        assert!(!came_here(&root, there), "the same computer");
        assert_eq!(backups::read_schedule(&root).unwrap(), schedule, "kept as it was");
        assert!(came_here(&root, here), "another computer");
        let now = backups::read_schedule(&root).unwrap();
        assert_eq!(now.every, backups::Every::Off);
        assert_ne!(now.set, schedule.set);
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
        let root = mailcraft_engine::store::location::base_root().unwrap();
        assert!(!kept.starts_with(&root), "{} is in {}", kept.display(), root.display());
    }

    /// A cache cleared here (by hand, by a cleaner, or on a reboot where it's in memory) leaves
    /// this computer the id it had: a data folder that never moved isn't taken for one that came
    /// from elsewhere, so its backup schedule stays on, with its folder and set. The cache gets
    /// the id back, where the agents' store reads it; one the cache alone had is kept too.
    #[test]
    fn a_cleared_cache_leaves_this_computer_its_id_and_the_schedule_on() {
        let top = folder("cache-cleared");
        let (root, kept, cache) = (top.join("data"), top.join("prefs").join("computer-id"), top.join("cache").join("computer-id"));
        std::fs::create_dir_all(&root).unwrap();
        let here = this_computer(&kept, &cache).unwrap();
        assert!(came_here(&root, &here), "the first start");
        let schedule = backups::Schedule { every: backups::Every::Day, ..backups::read_schedule(&root).unwrap() };
        backups::write_schedule(&root, &schedule).unwrap();

        std::fs::remove_dir_all(cache.parent().unwrap()).unwrap();
        let again = this_computer(&kept, &cache).unwrap();
        assert_eq!(again, here, "the same computer");
        assert_eq!(std::fs::read_to_string(&cache).unwrap(), here, "back where the agents' store reads it");
        assert!(!came_here(&root, &again));
        assert_eq!(backups::read_schedule(&root).unwrap(), schedule, "still on, in its folder and set");

        std::fs::remove_file(&kept).unwrap();
        assert_eq!(this_computer(&kept, &cache).as_deref(), Some(here.as_str()), "one only the cache had, from before");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), here, "and kept from now on");
        std::fs::remove_dir_all(top).unwrap();
    }

    /// The agents' store reads this computer's id where it's kept here, to tell a folder copied at
    /// the same path on another computer from one that stopped on this one.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn the_store_reads_this_computers_id_where_it_is_kept() {
        assert_eq!(THIS_COMPUTER, mailcraft_agent_store::backup::current::COMPUTER_ID);
    }

    /// This computer's keychain, where a portable copy keeps no sign-in for the account
    /// `forgotten`, on purpose.
    struct Portable {
        kept: mailcraft_net::worker::MemoryCredentials,
        forgotten: &'static str,
    }

    impl Credentials for Portable {
        fn get(&self, a: &mailcraft_engine::model::AccountConfig) -> Option<String> {
            self.kept.get(a)
        }
        fn set(&self, a: &mailcraft_engine::model::AccountConfig, password: &str) -> Result<(), String> {
            self.kept.set(a, password)
        }
        fn delete(&self, a: &mailcraft_engine::model::AccountConfig) {
            self.kept.delete(a);
        }
        fn get_smtp(&self, a: &mailcraft_engine::model::AccountConfig) -> Option<String> {
            self.kept.get_smtp(a)
        }
        fn set_smtp(&self, a: &mailcraft_engine::model::AccountConfig, password: &str) -> Result<(), String> {
            self.kept.set_smtp(a, password)
        }
        fn delete_smtp(&self, a: &mailcraft_engine::model::AccountConfig) {
            self.kept.delete_smtp(a);
        }
        fn get_key(&self, name: &str) -> Option<String> {
            self.kept.get_key(name)
        }
        fn remembered(&self, a: &mailcraft_engine::model::AccountConfig) -> Option<bool> {
            Some(a.email != self.forgotten)
        }
    }

    /// What needs signing in again is what this keychain lacks: an account's password, or its
    /// outgoing server's own; a model's or an MCP server's key. Not a portable copy's account that
    /// keeps none on purpose, an account with no server, nor what has no key.
    #[test]
    fn what_needs_signing_in_again_is_what_this_keychain_lacks() {
        use mailcraft_engine::model::{AccountConfig, ServerConfig};
        let mut session = Session::open(None, mailcraft_engine::model::dates::Clock::new(0, 0));
        let server = |email: &str, smtp_username: Option<&str>| AccountConfig {
            email: email.into(),
            imap: ServerConfig { host: "imap.example.org".into(), port: 993, ..Default::default() },
            smtp: ServerConfig { host: "smtp.example.org".into(), port: 465, ..Default::default() },
            smtp_username: smtp_username.map(Into::into),
            ..Default::default()
        };
        for config in [
            server("kept@example.org", None),
            server("lost@example.org", None),
            server("smtp-lost@example.org", Some("outgoing")),
            server("smtp-kept@example.org", Some("outgoing")),
            server("portable@example.org", None),
            AccountConfig { email: "here@example.org".into(), ..Default::default() },
        ] {
            session.add_account(config, None).unwrap();
        }
        let creds = Portable { kept: Default::default(), forgotten: "portable@example.org" };
        for account in &session.accounts {
            let c = &account.config;
            if ["kept@example.org", "smtp-lost@example.org", "smtp-kept@example.org"].contains(&c.email.as_str()) {
                creds.set(c, "pw").unwrap();
            }
            if c.email == "smtp-kept@example.org" {
                creds.set_smtp(c, "pw").unwrap();
            }
        }
        let profile = |id: &str, name: &str, has_key: bool| {
            let mut profile = mailcraft_engine::AiProfile::default();
            (profile.id, profile.name, profile.has_key) = (id.into(), name.into(), has_key);
            profile
        };
        session.prefs.ai.profiles = vec![profile("p1", "Kept model", true), profile("p2", "Lost model", true), profile("p3", "Keyless model", false)];
        let mcp =
            |id: &str, name: &str, has_key: bool| mailcraft_engine::McpServer { id: id.into(), name: name.into(), has_key, ..Default::default() };
        session.prefs.ai.mcp = vec![mcp("m1", "lost-tools", true), mcp("m2", "kept-tools", true), mcp("m3", "keyless-tools", false)];
        creds.kept.set_key("p1", "key").unwrap();
        creds.kept.set_key(&session.prefs.ai.mcp[1].key_name(), "key").unwrap();

        let (accounts, models) = missing(&session, &creds);
        assert_eq!(accounts, ["lost@example.org", "smtp-lost@example.org"]);
        assert_eq!(models, ["Lost model", "lost-tools"]);
    }
}
