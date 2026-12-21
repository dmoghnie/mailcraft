//! The data folder the CLI is given (`--data`, `MAILCRAFT_DATA`) or finds: where its data files
//! are (issue #223), a backup restored into a new one (issue #222), and a data file another
//! process has open. Every run has a home of the test's own, so nothing here can reach the
//! person's own app folder or Documents.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use mailcraft_engine::store::Store;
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

/// Issue #223: a data folder given with `--data` or `MAILCRAFT_DATA` keeps its data files inside
/// itself, never in Documents with the person's own MailCraft's, even with a `location.json` in
/// it (one copied from the person's app folder, pointing at their data files); started again it
/// uses the same files, and the pointer is left as it was.
#[test]
fn a_data_folder_given_keeps_its_data_files_inside_itself() {
    let top = scratch("inside");
    let home = top.join("home");
    let (theirs, documents) = (top.join("their files"), home.join("Documents").join(FILES_FOLDER));
    for dir in [&theirs, &documents] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for (n, data) in [top.join("given"), top.join("from the environment")].into_iter().enumerate() {
        std::fs::create_dir_all(&data).unwrap();
        let pointer = serde_json::json!({ "path": theirs }).to_string();
        std::fs::write(data.join("location.json"), &pointer).unwrap();
        let run = |command: &str| match n {
            0 => cli(&home, &[OsStr::new("--data"), os(&data), OsStr::new(command)]),
            _ => cli_with(&home, Some(&data), &[OsStr::new(command)]),
        };
        ok(run("sample"));
        assert_eq!(names(&data.join(FILES_FOLDER)), [SAMPLE_FILE], "{}", data.display());
        // Started again: the same data file, opened where it is.
        assert!(ok(run("accounts")).contains("\"sample\""));
        assert_eq!(names(&data.join(FILES_FOLDER)), [SAMPLE_FILE]);
        assert_eq!(std::fs::read_to_string(data.join("location.json")).unwrap(), pointer, "left as it was");
    }
    assert!(names(&theirs).is_empty() && names(&documents).is_empty(), "{:?} {:?}", names(&theirs), names(&documents));
    let _ = std::fs::remove_dir_all(&top);
}

/// Issue #223: with no data folder given, the CLI uses the person's own, the per-user app folder,
/// and its data files are in Documents, as the app keeps them. The home is the test's (Windows
/// finds Documents by asking the system, never by the home: not run there).
#[cfg(unix)]
#[test]
fn the_usual_data_folder_keeps_its_data_files_in_documents() {
    let top = scratch("usual");
    let home = top.join("home");
    let documents = home.join("Documents").join(FILES_FOLDER);
    std::fs::create_dir_all(home.join("Documents")).unwrap();
    ok(cli(&home, &[OsStr::new("sample")]));
    assert_eq!(names(&documents), [SAMPLE_FILE]);
    let app = if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support").join("MailCraft")
    } else {
        home.join("share").join("mailcraft")
    };
    assert!(app.join("accounts.json").is_file(), "{:?}", names(&app));
    assert!(!app.join(FILES_FOLDER).exists(), "not beside the settings");
    let _ = std::fs::remove_dir_all(&top);
}

/// Issue #223: two processes never hold one data file. While this one has the data folder's data
/// file open, the CLI on the same folder is refused it, saying to close MailCraft; once it's let
/// go, the CLI opens it.
#[test]
fn a_data_file_open_in_another_process_is_refused_with_a_clear_message() {
    let top = scratch("two");
    let home = top.join("home");
    let data = top.join("data");
    ok(cli(&home, &[OsStr::new("--data"), os(&data), OsStr::new("sample")]));
    let holder = Store::open_packed(&data, data.join(FILES_FOLDER)).unwrap();
    assert!(!holder.load_folders(mailcraft_engine::sample::SAMPLE_ACCOUNT).unwrap().is_empty(), "this process has it open");
    let said = refused(cli(&home, &[OsStr::new("--data"), os(&data), OsStr::new("list")]));
    assert!(said.contains("is open in another copy of MailCraft") && said.contains("close MailCraft first"), "{said}");
    drop(holder);
    ok(cli(&home, &[OsStr::new("--data"), os(&data), OsStr::new("list")]));
    let _ = std::fs::remove_dir_all(&top);
}
