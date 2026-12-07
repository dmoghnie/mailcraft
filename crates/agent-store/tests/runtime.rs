//! Launch independent processes so every pglite runtime and database used here is private to this test.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::{external, mailbox, open, open_desktop, runtime};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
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
