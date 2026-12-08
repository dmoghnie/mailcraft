//! A PostgreSQL runtime folder of the gate's own, for the tests that open an agents' store.
//!
//! pglite-rs unpacks PostgreSQL into the temporary folder once and, from then on, trusts the
//! marker it left there. macOS removes files from the temporary folder that haven't been used for
//! three days, which leaves the marker and not the files, and every later test that opens a store
//! fails in `initdb`. The desktop app refills the folder from its own bundle; tests can't, so the
//! gate gives each run a fresh folder beside its build and removes it afterwards.
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

const VARIABLE: &str = "PGLITE_RUNTIME_DIR";

pub(crate) struct Runtime(Option<PathBuf>);

impl Runtime {
    /// A folder for this run under `target`, unless the caller already chose one in `chosen`.
    pub(crate) fn fresh(target: &Path, chosen: Option<OsString>) -> Result<Self, String> {
        if chosen.is_some() {
            return Ok(Self(None));
        }
        let folder = target.join(format!("pglite-runtime-{}", std::process::id()));
        remove(&folder)?;
        std::fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
        // pglite-rs moves its unpacked runtime into place, so the folder itself must not exist yet.
        Ok(Self(Some(folder)))
    }

    pub(crate) fn apply(&self, command: &mut Command) {
        if let Some(folder) = &self.0 {
            command.env(VARIABLE, folder);
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(folder) = &self.0 {
            let _ = remove(folder);
        }
    }
}

fn remove(folder: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", folder.display())),
    }
}

/// Where cargo builds: `CARGO_TARGET_DIR`, or `target` in the workspace.
pub(crate) fn target_dir(root: &Path, chosen: Option<OsString>) -> PathBuf {
    chosen.map_or_else(|| root.join("target"), PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(command: &Command) -> Option<PathBuf> {
        command.get_envs().find(|(key, _)| *key == VARIABLE).and_then(|(_, value)| value.map(PathBuf::from))
    }

    #[test]
    fn the_tests_get_a_runtime_folder_of_their_own_removed_afterwards() -> Result<(), String> {
        let target = std::env::temp_dir().join(format!("mailcraft-xtask-runtime-{}", std::process::id()));
        let runtime = Runtime::fresh(&target, None)?;
        let mut command = Command::new("cargo");
        runtime.apply(&mut command);
        let folder = variable(&command).ok_or("the tests were given no runtime folder")?;
        assert!(folder.starts_with(&target), "the folder is beside the build, not in the temporary folder");
        assert!(!folder.exists(), "pglite-rs needs to create the folder itself");
        std::fs::create_dir_all(folder.join("share")).map_err(|e| e.to_string())?;
        drop(runtime);
        assert!(!folder.exists(), "the folder is removed after the run");
        remove(&target)
    }

    #[test]
    fn a_folder_the_caller_chose_is_left_alone() -> Result<(), String> {
        let runtime = Runtime::fresh(Path::new("/nonexistent"), Some("/chosen".into()))?;
        let mut command = Command::new("cargo");
        runtime.apply(&mut command);
        assert_eq!(variable(&command), None, "the caller's own setting is inherited as it is");
        Ok(())
    }
}
