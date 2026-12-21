//! The data folder the CLI is given (`--data`, `MAILCRAFT_DATA`) or finds: a backup restored into
//! a new one (issue #222). Every run has a home of the test's own, so nothing here can reach the
//! person's own app folder or Documents.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use mailcraft_engine::store::location::FILES_FOLDER;

/// The sample's data file, in a data files' folder.
const SAMPLE_FILE: &str = "sample.mailcraft";

/// A folder of the test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-cli-data-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The CLI run with `args`, its home, per-user folders and Documents inside `home` (on Linux,
/// Documents named in the user dirs file there), and no `MAILCRAFT_DATA` unless `env_data`.
fn cli_with(home: &Path, env_data: Option<&Path>, args: &[&OsStr]) -> Output {
    let config = home.join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("user-dirs.dirs"), "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mailcraft-cli"));
    command
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("share"))
        .env("XDG_CONFIG_HOME", &config)
        .env("APPDATA", home.join("AppData"))
        .env_remove("MAILCRAFT_DATA");
    if let Some(data) = env_data {
        command.env("MAILCRAFT_DATA", data);
    }
    command.output().unwrap()
}

fn cli(home: &Path, args: &[&OsStr]) -> Output {
    cli_with(home, None, args)
}

/// `out`, which succeeded: what it printed.
fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `out`, which failed: what it said.
fn refused(out: Output) -> String {
    assert!(!out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn os(path: &Path) -> &OsStr {
    path.as_os_str()
}

/// The names in `dir` (none when it isn't there), sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

/// Issue #222: `restore` into a data folder that isn't there yet, or is empty, brings the backup
/// back: the CLI's own lock on the folder, taken as the restore begins, isn't counted as files in
/// it. A folder with anything in it, the one just restored into too, is still refused.
#[test]
fn a_backup_restores_into_a_new_data_folder() {
    let top = scratch("restore");
    let home = top.join("home");
    let (data, backup) = (top.join("data"), top.join("backup"));
    ok(cli(&home, &[OsStr::new("--data"), os(&data), OsStr::new("sample")]));
    ok(cli(&home, &[OsStr::new("--data"), os(&data), OsStr::new("backup"), os(&backup)]));

    let empty = top.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    for new in [top.join("new"), empty] {
        let said = ok(cli(&home, &[OsStr::new("--data"), os(&new), OsStr::new("restore"), os(&backup)]));
        assert!(said.contains("restored"), "{said}");
        assert!(new.join(FILES_FOLDER).join(SAMPLE_FILE).is_file(), "{:?}", names(&new.join(FILES_FOLDER)));
        assert!(ok(cli(&home, &[OsStr::new("--data"), os(&new), OsStr::new("accounts")])).contains("\"sample\""));
        // Restored into, it has files in it now.
        let said = refused(cli(&home, &[OsStr::new("--data"), os(&new), OsStr::new("restore"), os(&backup)]));
        assert!(said.contains("already has files in it"), "{said}");
    }

    let other = top.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("notes.txt"), b"mine").unwrap();
    let said = refused(cli(&home, &[OsStr::new("--data"), os(&other), OsStr::new("restore"), os(&backup)]));
    assert!(said.contains("already has files in it"), "{said}");
    assert!(!other.join("accounts.json").exists() && !other.join(FILES_FOLDER).exists(), "nothing written: {:?}", names(&other));
    let _ = std::fs::remove_dir_all(&top);
}
