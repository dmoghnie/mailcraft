//! Private versioned plugin files. The manifest is published after all files of its revision.
#[cfg(not(target_arch = "wasm32"))]
mod exchange;
mod resources;
pub use resources::Resources;

use super::{Result, Store, StoreError, io_err, lock};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

const MAX_FILES: usize = 128;
const MAX_FILE: usize = 512 * 1024;
const MAX_TOTAL: usize = 2 * 1024 * 1024;

fn invalid(reason: &str) -> StoreError {
    StoreError::Damaged { path: "plugin library".into(), what: reason.into() }
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

fn resource_name(name: &str) -> bool {
    let name = match name.split_once('/') {
        Some((prefix, file)) if Resources::ALL.iter().any(|k| k.directory() == prefix) => file,
        Some(_) => return false,
        None => name,
    };
    !matches!(name, "manifest.json" | "observations.json")
        && name.split_once('.').is_some_and(|(stem, ext)| identifier(stem) && matches!(ext, "rhai" | "md" | "json"))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub id: String,
    pub kind: Resources,
    pub name: String,
    pub about: String,
    pub author: String,
    pub version: String,
    pub permissions: Permissions,
    pub files: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    /// Legacy resources operate within the existing account, model and network settings.
    pub session_permissions: bool,
    pub accounts: Vec<String>,
    pub propose_changes: bool,
    pub https_hosts: Vec<String>,
    pub browser_hosts: Vec<String>,
}

impl Permissions {
    pub fn covered_by(&self, granted: &Self) -> bool {
        if granted.session_permissions {
            return true;
        }
        !self.session_permissions
            && (!self.propose_changes || granted.propose_changes)
            && self.accounts.iter().all(|a| granted.accounts.contains(a))
            && self.https_hosts.iter().all(|a| granted.https_hosts.contains(a))
            && self.browser_hosts.iter().all(|a| granted.browser_hosts.contains(a))
    }
}
impl Bundle {
    pub fn kinds(&self) -> Vec<Resources> {
        Resources::ALL.into_iter().filter(|k| *k == self.kind || self.files.contains_key(&format!("{}/resources.json", k.directory()))).collect()
    }

    pub fn component(&self, kind: Resources) -> Option<Self> {
        let prefix = format!("{}/", kind.directory());
        let mut part = self.clone();
        part.kind = kind;
        part.files = if self.kind == kind {
            self.files.iter().filter(|(n, _)| !n.contains('/')).map(|(n, c)| (n.clone(), c.clone())).collect()
        } else {
            self.files.iter().filter_map(|(n, c)| n.strip_prefix(&prefix).map(|name| (name.to_owned(), c.clone()))).collect()
        };
        (!part.files.is_empty()).then_some(part)
    }

    pub fn set_component(&mut self, kind: Resources, files: BTreeMap<String, String>) {
        if kind == self.kind {
            self.files.retain(|n, _| n.contains('/'));
            self.files.extend(files);
        } else {
            let prefix = format!("{}/", kind.directory());
            self.files.retain(|n, _| !n.starts_with(&prefix));
            self.files.extend(files.into_iter().map(|(n, c)| (format!("{prefix}{n}"), c)));
        }
    }

    pub fn validate(&self) -> Result<()> {
        if !identifier(&self.id)
            || self.name.trim().is_empty()
            || self.name.len() > 128
            || self.about.len() > 2048
            || self.author.trim().is_empty()
            || self.author.len() > 256
            || self.version.trim().is_empty()
            || self.version.len() > 80
        {
            return Err(invalid("invalid plugin metadata"));
        }
        if self.files.len() > MAX_FILES
            || self.files.iter().any(|(k, v)| !resource_name(k) || v.len() > MAX_FILE)
            || self.files.values().map(String::len).try_fold(0usize, usize::checked_add).is_none_or(|n| n > MAX_TOTAL)
        {
            return Err(invalid("invalid resource name or size"));
        }
        for name in self.files.keys() {
            if let Some((prefix, _)) = name.split_once('/')
                && (prefix == self.kind.directory() || !self.files.contains_key(&format!("{prefix}/resources.json")))
            {
                return Err(invalid("invalid component directory"));
            }
        }
        let p = &self.permissions;
        if p.accounts.len() > 128 || p.accounts.iter().any(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control)) {
            return Err(invalid("invalid account permissions"));
        }
        for hosts in [&p.https_hosts, &p.browser_hosts] {
            if hosts.len() > 128
                || hosts.iter().any(|h| {
                    h.len() > 253
                        || h.split('.').any(|label| {
                            label.is_empty()
                                || label.len() > 63
                                || label.starts_with('-')
                                || label.ends_with('-')
                                || !label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                        })
                })
            {
                return Err(invalid("invalid host permissions"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub revision: u64,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    bundle: Bundle,
    filenames: Vec<String>,
}

impl Store {
    fn plugin_folder(&self, id: &str) -> Result<PathBuf> {
        if !identifier(id) {
            return Err(invalid("invalid plugin identifier"));
        }
        Ok(self.root.join("plugins").join(id))
    }

    /// Packed mail routes subfolders to account databases. Plugin files always live alongside
    /// those databases; memory and fault-injection stores still use their normal backend.
    fn plugins_on_disk(&self) -> bool {
        match &self.files.main {
            super::Files::Disk => true,
            #[cfg(not(target_arch = "wasm32"))]
            super::Files::Packed(_) => true,
            _ => false,
        }
    }

    fn check_plugin_path(&self, path: &Path) -> Result<()> {
        if !self.plugins_on_disk() {
            return Ok(());
        }
        let relative = path.strip_prefix(&self.root).map_err(|_| invalid("invalid plugin path"))?;
        let mut part = self.root.clone();
        for component in relative.components() {
            part.push(component);
            match std::fs::symlink_metadata(&part) {
                Ok(m) if m.is_symlink() || (part != path && !m.is_dir()) => return Err(invalid("invalid plugin path")),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                Err(e) => return Err(io_err(&part)(e)),
            }
        }
        Ok(())
    }

    fn plugin_write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.check_plugin_path(path)?;
        if self.plugins_on_disk() { super::write_atomic(path, bytes) } else { self.files.main.write(path, bytes) }
    }

    fn plugin_json<T: Serialize>(&self, path: &Path, value: &T) -> Result<()> {
        self.plugin_write(path, &super::to_json(path, value)?)
    }

    fn plugin_read(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        self.check_plugin_path(path)?;
        let bytes = if self.plugins_on_disk() {
            std::fs::File::open(path).and_then(|file| {
                if !file.metadata()?.is_file() {
                    return Err(std::io::Error::from(ErrorKind::InvalidData));
                }
                let mut result = Vec::new();
                file.take(MAX_FILE as u64 + 1).read_to_end(&mut result)?;
                Ok(result)
            })
        } else {
            self.files.main.read(path)
        };
        match bytes {
            Ok(v) if v.len() <= MAX_FILE => Ok(Some(v)),
            Ok(_) => Err(invalid("file exceeds the plugin size limit")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(path)(e)),
        }
    }

    pub fn plugin_ids(&self) -> Result<Vec<String>> {
        let root = self.root.join("plugins");
        self.check_plugin_path(&root)?;
        let mut ids = std::collections::BTreeSet::new();
        if self.plugins_on_disk() {
            let entries = match std::fs::read_dir(&root) {
                Ok(e) => e,
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(io_err(&root)(e)),
            };
            for entry in entries {
                let entry = entry.map_err(io_err(&root))?;
                if entry.file_type().map_err(io_err(&root))?.is_dir()
                    && let Some(id) = entry.file_name().to_str().filter(|n| identifier(n))
                    && self.plugin_state(id)?.is_some()
                {
                    ids.insert(id.to_owned());
                }
                if ids.len() > 128 {
                    return Err(invalid("too many plugins"));
                }
            }
        } else {
            for file in self.files.main.walk(&root) {
                if file.file_name().and_then(|x| x.to_str()) != Some("manifest.json") {
                    continue;
                }
                if let Some(id) =
                    file.parent().filter(|p| p.parent() == Some(&root)).and_then(Path::file_name).and_then(|x| x.to_str()).filter(|id| identifier(id))
                {
                    ids.insert(id.to_owned());
                }
                if ids.len() > 128 {
                    return Err(invalid("too many plugins"));
                }
            }
        }
        Ok(ids.into_iter().collect())
    }

    pub fn plugin_generation(&self) -> u64 {
        self.plugin_generation.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn plugin_state(&self, id: &str) -> Result<Option<State>> {
        let p = self.plugin_folder(id)?.join("manifest.json");
        self.plugin_read(&p)?.map(|v| serde_json::from_slice(&v).map_err(|_| invalid("invalid active manifest"))).transpose()
    }

    pub fn plugin_revision(&self, id: &str, revision: u64) -> Result<Bundle> {
        let state = self.plugin_state(id)?.ok_or_else(|| invalid("unknown plugin"))?;
        if revision == 0 || revision > state.revision {
            return Err(invalid("unknown revision"));
        }
        let folder = self.plugin_folder(id)?.join(revision.to_string());
        let manifest = self.plugin_read(&folder.join("manifest.json"))?.ok_or_else(|| invalid("missing revision"))?;
        let Revision { mut bundle, filenames } = serde_json::from_slice(&manifest).map_err(|_| invalid("invalid revision manifest"))?;
        if bundle.id != id || !bundle.files.is_empty() || filenames.len() > MAX_FILES {
            return Err(invalid("invalid revision metadata"));
        }
        let mut size = 0usize;
        for f in filenames {
            if !resource_name(&f) || bundle.files.contains_key(&f) {
                return Err(invalid("invalid revision filename"));
            }
            let bytes = self.plugin_read(&folder.join(&f))?.ok_or_else(|| invalid("missing resource"))?;
            size = size.saturating_add(bytes.len());
            if size > MAX_TOTAL {
                return Err(invalid("plugin exceeds the size limit"));
            }
            bundle.files.insert(f, String::from_utf8(bytes).map_err(|_| invalid("invalid resource encoding"))?);
        }
        // Usage observations change on each run; keep them separate from edit history.
        if let Some(raw) = self.plugin_read(&folder.join("observations.json"))? {
            let observations = String::from_utf8(raw).map_err(|_| invalid("invalid observations"))?;
            if bundle.files.contains_key("resources.json") {
                bundle.files.insert("resources.json".into(), observations);
            }
        }
        bundle.validate()?;
        Ok(bundle)
    }

    /// A first import and each permission change require explicit approval before use.
    /// The expected revision prevents stale edits from replacing newer ones.
    pub fn plugin_put(&self, bundle: &Bundle, expected: Option<u64>) -> Result<State> {
        self.put_plugin(bundle, expected, false)
    }

    fn put_plugin(&self, bundle: &Bundle, expected: Option<u64>, already_approved: bool) -> Result<State> {
        let guard = lock(&self.plugin_writes);
        self.put_plugin_locked(bundle, expected, already_approved, &guard)
    }

    fn put_plugin_locked(
        &self,
        bundle: &Bundle,
        expected: Option<u64>,
        already_approved: bool,
        _guard: &std::sync::MutexGuard<'_, ()>,
    ) -> Result<State> {
        bundle.validate()?;
        let state = self.plugin_state(&bundle.id)?;
        if expected != state.as_ref().map(|s| s.revision) {
            return Err(invalid("the plugin changed"));
        }
        if state.is_none() && self.plugin_ids()?.len() >= 128 {
            return Err(invalid("at most 128 plugins are kept"));
        }
        let mut enabled = already_approved;
        if let Some(state) = state {
            let previous = self.plugin_revision(&bundle.id, state.revision)?;
            if &previous == bundle {
                return Ok(state);
            }
            enabled = state.enabled && bundle.permissions.covered_by(&previous.permissions);
        }
        let revision = expected.unwrap_or(0).checked_add(1).ok_or_else(|| invalid("revision limit"))?;
        let root = self.plugin_folder(&bundle.id)?;
        let folder = root.join(revision.to_string());
        let mut header = bundle.clone();
        let files = std::mem::take(&mut header.files);
        for (name, data) in &files {
            self.plugin_write(&folder.join(name), data.as_bytes())?;
        }
        let manifest = Revision { bundle: header, filenames: files.into_keys().collect() };
        self.plugin_json(&folder.join("manifest.json"), &manifest)?;
        let state = State { revision, enabled };
        self.plugin_json(&root.join("manifest.json"), &state)?;
        self.plugin_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(state)
    }

    /// Every revision kept of every plugin, each source file ending in `.ext` rewritten by
    /// `rewrite` where it gives new text: what a key moved out of a script's code leaves behind
    /// (issue #225), so no earlier version still holds it. The revision numbers and approvals
    /// stay as they are. How many files were rewritten.
    pub fn plugin_rewrite_sources(&self, ext: &str, rewrite: impl Fn(&str) -> Option<String>) -> Result<usize> {
        let _guard = lock(&self.plugin_writes);
        let mut changed = 0;
        for id in self.plugin_ids()? {
            let Some(state) = self.plugin_state(&id)? else { continue };
            for revision in 1..=state.revision {
                let folder = self.plugin_folder(&id)?.join(revision.to_string());
                let Some(manifest) = self.plugin_read(&folder.join("manifest.json"))? else { continue };
                let Ok(Revision { filenames, .. }) = serde_json::from_slice::<Revision>(&manifest) else { continue };
                for name in filenames.iter().filter(|f| resource_name(f) && f.ends_with(&format!(".{ext}"))) {
                    let path = folder.join(name);
                    let Some(bytes) = self.plugin_read(&path)? else { continue };
                    let Ok(text) = String::from_utf8(bytes) else { continue };
                    if let Some(next) = rewrite(&text).filter(|n| *n != text) {
                        self.plugin_write(&path, next.as_bytes())?;
                        changed += 1;
                    }
                }
            }
        }
        if changed > 0 {
            self.plugin_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(changed)
    }

    /// Approval applies only to the exact revision shown.
    pub fn plugin_enable(&self, id: &str, revision: u64, enabled: bool) -> Result<State> {
        let _guard = lock(&self.plugin_writes);
        let mut state = self.plugin_state(id)?.ok_or_else(|| invalid("unknown plugin"))?;
        if state.revision != revision {
            return Err(invalid("the plugin changed"));
        }
        if enabled {
            self.plugin_revision(id, revision)?;
        }
        state.enabled = enabled;
        self.plugin_json(&self.plugin_folder(id)?.join("manifest.json"), &state)?;
        self.plugin_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Bundle {
        Bundle {
            id: "research".into(),
            kind: Resources::Scripts,
            name: "Research".into(),
            about: "".into(),
            author: "person".into(),
            version: "1".into(),
            permissions: Permissions::default(),
            files: BTreeMap::from([("answer.rhai".into(), "21*2".into())]),
        }
    }

    #[test]
    fn revisions_round_trip_and_approval_belongs_to_the_reviewed_permissions() {
        let store = Store::memory();
        let a = example();
        let first = store.plugin_put(&a, None).unwrap();
        assert!(!first.enabled);
        assert!(store.plugin_enable(&a.id, first.revision, true).unwrap().enabled);
        let mut b = a.clone();
        b.permissions.https_hosts.push("example.com".into());
        let next = store.plugin_put(&b, Some(first.revision)).unwrap();
        assert!(!next.enabled);
        assert!(store.plugin_enable(&a.id, first.revision, true).is_err());
        assert!(store.plugin_put(&a, Some(first.revision)).is_err());
        let restored = Store::memory_from(store.snapshot(|_| true));
        let exported = restored.plugin_revision(&a.id, first.revision).unwrap();
        assert_eq!(exported, a);
        let other = Store::memory();
        let copy = other.plugin_put(&exported, None).unwrap();
        assert_eq!(other.plugin_revision(&a.id, copy.revision).unwrap(), a);
        assert!(!copy.enabled);
    }

    /// A key moved out of a script leaves no earlier revision holding it; the revisions and
    /// their approval stay.
    #[test]
    fn sources_are_rewritten_in_every_revision() {
        let store = Store::memory();
        let a = example();
        let mut b = a.clone();
        b.files.insert("answer.rhai".into(), "let k = \"sk-key-1234\"; 21*2".into());
        let first = store.plugin_put(&b, None).unwrap();
        store.plugin_enable(&b.id, first.revision, true).unwrap();
        let mut c = b.clone();
        c.files.insert("answer.rhai".into(), "let k = \"sk-key-1234\"; 6*7".into());
        let second = store.plugin_put(&c, Some(first.revision)).unwrap();
        let n = store.plugin_rewrite_sources("rhai", |t| t.contains("sk-key-1234").then(|| t.replace("\"sk-key-1234\"", "secret(\"k\")"))).unwrap();
        assert_eq!(n, 2);
        for r in [first.revision, second.revision] {
            let code = &store.plugin_revision(&a.id, r).unwrap().files["answer.rhai"];
            assert!(!code.contains("sk-key-1234") && code.contains("secret(\"k\")"), "{code}");
        }
        assert_eq!(store.plugin_state(&a.id).unwrap(), Some(second));
    }

    #[test]
    fn narrowing_preserves_approval_and_restoring_a_wider_revision_requests_it_again() {
        let store = Store::memory();
        let mut wide = example();
        wide.permissions.accounts = vec!["a".into(), "b".into()];
        wide.permissions.https_hosts = vec!["lookup.example".into()];
        wide.permissions.propose_changes = true;
        store.plugin_put(&wide, None).unwrap();
        store.plugin_enable(&wide.id, 1, true).unwrap();
        let mut narrow = wide.clone();
        narrow.permissions.accounts.pop();
        narrow.permissions.https_hosts.clear();
        narrow.permissions.propose_changes = false;
        assert!(store.plugin_put(&narrow, Some(1)).unwrap().enabled);
        assert!(!store.plugin_put(&store.plugin_revision(&wide.id, 1).unwrap(), Some(2)).unwrap().enabled);
    }

    #[test]
    fn broken_writes_leave_the_previous_revision_and_path_names_are_checked() {
        let store = Store::failing();
        let mut bundle = example();
        store.plugin_put(&bundle, None).unwrap();
        bundle.files.insert("new.rhai".into(), "41+1".into());
        store.fail(None, Some("new.rhai"));
        assert!(store.plugin_put(&bundle, Some(1)).is_err());
        assert_eq!(store.plugin_revision("research", 1).unwrap(), example());
        for name in ["../answer.rhai", "a/b.md", "manifest.json", "bad.exe"] {
            let mut malformed = example();
            malformed.files.insert(name.into(), "text".into());
            assert!(malformed.validate().is_err(), "{name}");
        }
    }
}
