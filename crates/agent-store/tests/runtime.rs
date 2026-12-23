//! Launch independent processes so every pglite runtime and database used here is private to this test.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::{backup, external, mailbox, open, open_desktop, runtime, unix_worker};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn runtime_worker() -> Result {
    let Some(action) = std::env::var_os("MAILCRAFT_TEST_RUNTIME_ACTION") else { return Ok(()) };
    pollster::block_on(async {
        if action == "extract" {
            return runtime::extract().await.map_err(Into::into);
        }
        let db_path = std::env::var_os("MAILCRAFT_TEST_RUNTIME_DB").ok_or("missing database")?;
        let extractor = std::env::var_os("MAILCRAFT_TEST_RUNTIME_HELPER").ok_or("missing extractor")?;
        if action == "serve" {
            // The store's helper, as MailCraft is for its window. The harness must not write its
            // summary into stdout, the notification socket.
            let served = unix_worker::serve(Path::new(&db_path), Path::new(&extractor));
            std::process::exit(i32::from(served.is_err()));
        }
        if action == "window" {
            // The window's side: the helper started as MailCraft starts it, and asked to open.
            let server = std::env::var_os("MAILCRAFT_TEST_RUNTIME_SERVER").ok_or("missing server")?;
            let mut client = unix_worker::Client::open(Path::new(&server), Path::new(&db_path), None)?;
            // Waited for however long it takes: a first start makes the store's database.
            let ready = client.start("local.ready", std::time::Duration::from_secs(60), || true)?;
            assert_eq!(ready["value"]["fromBackup"], false, "{ready}");
            return Ok(());
        }
        if action == "afresh" {
            // The store's control file is damaged, and it has no backup: it starts afresh.
            let opened = backup::current::open(Path::new(&db_path), Path::new(&extractor)).await;
            return match opened {
                Ok((db, backup::current::Opened::Afresh { .. })) => Ok(db.close().await?),
                other => Err(format!("not started afresh: {:?}", other.map(|(_, opened)| opened)).into()),
            };
        }
        if action == "unrepaired" {
            assert!(open(Path::new(&db_path)).await.is_err(), "unrepaired extraction unexpectedly booted");
            return Ok(());
        }
        let db = if action == "seed" { open(Path::new(&db_path)).await? } else { open_desktop(Path::new(&db_path), Path::new(&extractor)).await? };
        if action == "seed" {
            let (sender, key) = external::create(&db).await?;
            let (recipient, _) = external::create(&db).await?;
            let chat = mailbox::create(&db, sender, &key, &[recipient]).await?;
            mailbox::send(&db, sender, &key, chat, "first", "still here", None).await?;
            fs::write(std::env::temp_dir().join("fixture-session"), serde_json::to_vec(&(sender, key, chat))?)?;
        } else if action == "reopen" {
            let (sender, key, chat): (i64, String, i64) = serde_json::from_slice(&fs::read(std::env::temp_dir().join("fixture-session"))?)?;
            let rows = mailbox::read(&db, sender, &key, chat, None, 8).await?;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].body, "still here");
        }
        db.close().await?;
        Ok(())
    })
}

#[test]
fn missing_cache_files_are_restored_for_concurrent_starts_and_existing_data_survives() -> Result {
    let scratch = tempfile::Builder::new().prefix("mc101-").tempdir_in("/tmp")?;
    // A normal PostgreSQL socket fits here; nesting an extractor under this same path does not.
    let root = scratch.path().join("d".repeat(66usize.saturating_sub(scratch.path().as_os_str().len() + 1)));
    fs::create_dir(&root)?;
    let root = root.as_path();
    let worker = std::env::current_exe()?;
    let helper = root.join("extract");
    fs::write(&helper, "#!/bin/sh\nexport MAILCRAFT_TEST_RUNTIME_ACTION=extract\nexec \"$MAILCRAFT_TEST_RUNTIME_TEST\" --exact runtime_worker\n")?;
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700))?;
    let spawn = |action: &str, database: &str| {
        Command::new(&worker)
            .args(["--exact", "runtime_worker"])
            .env_remove("PGLITE_RUNTIME_DIR")
            .env("TMPDIR", root)
            .env("MAILCRAFT_TEST_RUNTIME_ACTION", action)
            .env("MAILCRAFT_TEST_RUNTIME_TEST", &worker)
            .env("MAILCRAFT_TEST_RUNTIME_HELPER", &helper)
            .env("MAILCRAFT_TEST_RUNTIME_DB", root.join(database))
            .spawn()
    };
    assert!(spawn("seed", "existing")?.wait()?.success());
    let cache = fs::read_dir(root)?
        .filter_map(|r| r.ok())
        .find(|r| r.file_name().to_string_lossy().starts_with("pglite-rs-runtime-"))
        .ok_or("no cache")?
        .path();
    let bootstrap = cache.join("share/postgresql/postgres.bki");
    let ext = cache.join("share/postgresql/extension/vector.control");
    fs::remove_file(&bootstrap)?;
    fs::remove_dir_all(ext.parent().ok_or("extension directory missing")?)?;
    assert!(spawn("unrepaired", "before")?.wait()?.success());
    let mut first = spawn("fresh", "fresh-one")?;
    let mut second = spawn("fresh", "fresh-two")?;
    let first = first.wait()?;
    let second = second.wait()?;
    assert!(first.success() && second.success());
    assert!(bootstrap.is_file() && ext.is_file());
    // Simulate interruption after part of the runtime was restored but before publication.
    fs::remove_file(cache.join(".extracted"))?;
    fs::remove_file(&ext)?;
    assert!(spawn("reopen", "existing")?.wait()?.success());
    assert!(ext.is_file() && cache.join(".extracted").is_file());
    Ok(())
}

/// Every file under `folder`, its folders left as they are.
fn files(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            found.extend(files(&entry.path())?);
        } else {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// Fork issue 237: the store's helper, started as MailCraft starts it, keeps its PostgreSQL
/// runtime in the cache folder, where the system doesn't clear it, and nothing of it in the
/// temporary folder. Files gone from it all the same (as the system's cleaner took them from the
/// temporary folder: all but the few read lately, then every one, the folders left) are back
/// before the store answers, and it opens.
#[test]
fn the_runtime_is_kept_in_the_cache_folder_and_refilled_when_files_go() -> Result {
    let scratch = tempfile::Builder::new().prefix("mc237-").tempdir_in("/tmp")?;
    let root = scratch.path().join("d".repeat(66usize.saturating_sub(scratch.path().as_os_str().len() + 1)));
    fs::create_dir(&root)?;
    let worker = std::env::current_exe()?;
    let script = |name: &str, action: &str, database: &str| -> std::io::Result<PathBuf> {
        let path = root.join(name);
        let said = format!(
            "#!/bin/sh\nexport MAILCRAFT_TEST_RUNTIME_ACTION={action}\n{database}exec \"$MAILCRAFT_TEST_RUNTIME_TEST\" --exact runtime_worker\n"
        );
        fs::write(&path, said)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        Ok(path)
    };
    let extractor = script("extract", "extract", "")?;
    // Started as `mailcraft --serve-agent-store <folder>`.
    let server = script("serve", "serve", "export MAILCRAFT_TEST_RUNTIME_DB=\"$2\"\n")?;
    let (home, cache) = (root.join("h"), root.join("c"));
    let start = || {
        Command::new(&worker)
            .args(["--exact", "runtime_worker"])
            .env_remove("PGLITE_RUNTIME_DIR")
            .env("TMPDIR", &root)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &cache)
            .env("MAILCRAFT_TEST_RUNTIME_ACTION", "window")
            .env("MAILCRAFT_TEST_RUNTIME_TEST", &worker)
            .env("MAILCRAFT_TEST_RUNTIME_HELPER", &extractor)
            .env("MAILCRAFT_TEST_RUNTIME_SERVER", &server)
            .env("MAILCRAFT_TEST_RUNTIME_DB", root.join("store"))
            .status()
    };
    assert!(start()?.success(), "the store's first start");
    let unpacked_in = |folder: &Path| -> std::io::Result<Vec<PathBuf>> {
        let entries = fs::read_dir(folder)?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(entries.iter().map(fs::DirEntry::path).filter(|path| path.join(".extracted").is_file()).collect())
    };
    assert_eq!(unpacked_in(&root)?, Vec::<PathBuf>::new(), "nothing of the runtime in the temporary folder");
    // The user's cache folder: under the home folder on macOS, its own on Linux.
    let kept = [home.join("Library/Caches"), cache.clone()].map(|caches| caches.join("MailCraft/agent-store-runtime"));
    let kept = kept.iter().find(|folder| folder.is_dir()).ok_or("no runtime kept in the cache folder")?;
    let [runtime] = unpacked_in(kept)?.try_into().map_err(|_| "one runtime folder, this build's")?;
    let whole = files(&runtime)?.len();
    assert!(runtime.join("bin/postgres").is_file() && whole > 100, "{whole} files");

    // All but the marker and what a running server had read.
    let read_lately = [".extracted", "bin/postgres", "bin/initdb", "lib/postgresql/plpgsql.dylib", "lib/postgresql/plpgsql.so"];
    for file in files(&runtime)? {
        if !read_lately.iter().any(|kept| file == runtime.join(kept)) {
            fs::remove_file(file)?;
        }
    }
    assert!(start()?.success(), "a start with most of the runtime's files gone");
    assert_eq!(files(&runtime)?.len(), whole, "refilled");
    // Every file, the marker too: only the folders are left.
    for file in files(&runtime)? {
        fs::remove_file(file)?;
    }
    assert!(start()?.success(), "a start with every file of the runtime gone");
    assert_eq!(files(&runtime)?.len(), whole, "refilled");
    assert_eq!(unpacked_in(&root)?, Vec::<PathBuf>::new(), "still nothing of it in the temporary folder");
    Ok(())
}

/// A store PostgreSQL calls damaged stops its server as it starts, as a runtime missing files
/// does, so the runtime is refilled before that's believed. When the refill can't be made (here
/// there's no program to unpack it from), PostgreSQL's word on the store's files still stands:
/// with no backup beside it, it starts afresh. The refill's own failure, taken for the answer,
/// said nothing of the files, and the store stayed off ("Agent storage could not open").
#[test]
fn a_damaged_store_is_still_called_damaged_when_the_runtime_cant_be_refilled() -> Result {
    let scratch = tempfile::Builder::new().prefix("mc237-").tempdir_in("/tmp")?;
    let root = scratch.path().join("d".repeat(66usize.saturating_sub(scratch.path().as_os_str().len() + 1)));
    fs::create_dir(&root)?;
    let worker = std::env::current_exe()?;
    let run = |action: &str| {
        Command::new(&worker)
            .args(["--exact", "runtime_worker"])
            .env_remove("PGLITE_RUNTIME_DIR")
            .env("TMPDIR", &root)
            .env("MAILCRAFT_TEST_RUNTIME_ACTION", action)
            .env("MAILCRAFT_TEST_RUNTIME_HELPER", root.join("no-such-program"))
            .env("MAILCRAFT_TEST_RUNTIME_DB", root.join("store"))
            .status()
    };
    assert!(run("seed")?.success());
    // Its control file damaged, as a torn write would (past the bytes saying which build wrote it).
    let control = root.join("store/global/pg_control");
    let mut bytes = fs::read(&control)?;
    bytes.iter_mut().skip(16).take(64).for_each(|byte| *byte ^= 0x5a);
    fs::write(&control, bytes)?;
    assert!(run("afresh")?.success(), "the damaged store didn't start afresh");
    assert!(root.join("store-set-aside-1/PG_VERSION").is_file(), "the damaged folder is kept beside the new store");
    Ok(())
}
