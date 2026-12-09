//! A copied data folder carries on through the store's backup (issue 128): refused on another kind
//! of processor or PostgreSQL version, copied while the store was being written, or without its
//! database folder at all. A damaged store with no backup starts afresh, the old folder kept
//! (fork issue 79). Synthetic data only.
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[path = "carry_on/afresh.rs"]
mod afresh;

use mailcraft_agent_store::backup::current::{self, Keeper, Opened};
use mailcraft_agent_store::{Refusal, external, mailbox, open, refusal};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// When a backup was made, as it says (Unix seconds): long before any test runs.
const MADE: i64 = 1_700_000_000;
/// Two computers' ids.
const HERE: &str = "0123456789abcdef0123456789abcdef";
const ELSEWHERE: &str = "fedcba9876543210fedcba9876543210";

fn exe() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

/// What a store holds after a while of agents' work: two sessions with their credentials, a
/// memory and a conversation with one message.
struct Work {
    first: (i64, String),
    second: (i64, String),
    conversation: i64,
}

async fn work(db: &pglite::PGlite) -> Result<Work> {
    let first = external::create_named(db, "planner", "monday").await?;
    let second = external::create_named(db, "writer", "monday").await?;
    external::remember(db, first.0, &first.1, "model", "the invoice is due on Friday", &[1., 0.]).await?;
    let conversation = mailbox::create(db, first.0, &first.1, &[second.0]).await?;
    mailbox::send(db, first.0, &first.1, conversation, "r1", "draft the reply, please", None).await?;
    Ok(Work { first, second, conversation })
}

/// The sessions, the memory and the conversation are there, and the agents' credentials still
/// open their sessions: they travel with the store, as only their digests are kept in it.
async fn still_there(db: &pglite::PGlite, w: &Work) -> Result {
    assert!(external::resume(db, w.first.0, &w.first.1).await?.is_some(), "the first agent's credential");
    assert!(external::resume(db, w.second.0, &w.second.1).await?.is_some(), "the second agent's credential");
    let memories = external::nearest(db, w.first.0, &w.first.1, "model", &[1., 0.], 1).await?;
    assert_eq!(memories.first().map(|m| m.1.as_str()), Some("the invoice is due on Friday"));
    let conversations = mailbox::list(db, w.second.0, &w.second.1, None, 10).await?;
    assert_eq!(conversations.first().map(|c| c.0), Some(w.conversation));
    let messages = mailbox::read(db, w.second.0, &w.second.1, w.conversation, None, 8).await?;
    assert_eq!(messages.first().map(|m| m.body.as_str()), Some("draft the reply, please"));
    Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if kind.is_file() {
            // A file the server removes while it's copied is left out, as a copy would.
            match std::fs::copy(entry.path(), &target) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}

#[test]
fn a_store_from_another_kind_of_processor_carries_on_from_its_backup() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let db = open(&cluster).await?;
        let w = work(&db).await?;
        let keeper = Keeper::new(&cluster);
        assert!(keeper.keep(&db).await?, "the first backup is written");
        assert!(!keeper.keep(&db).await?, "nothing changed: not written again");
        // The backup says when it was made, which a copy of its file keeps (its modified time
        // may not): as if made a while ago.
        let backup = data.path().join(current::CURRENT);
        let mut said: serde_json::Value = serde_json::from_slice(&std::fs::read(&backup)?)?;
        assert!(said["made"].is_i64(), "the backup says when it was made");
        said["made"] = MADE.into();
        std::fs::write(&backup, serde_json::to_vec(&said)?)?;
        assert_eq!(current::made(&cluster), Some(MADE));
        // As a folder written on another computer records it.
        db.exec("UPDATE agent_store_version SET architecture='fixture-other-cpu'").await?;
        db.close().await?;

        let error = current::open(&cluster, &exe()?).await.err().ok_or("another processor's store opened")?;
        assert_eq!(refusal(&error), Some(Refusal::OtherMachine), "refused, and nothing moved");
        assert!(cluster.join("PG_VERSION").is_file());

        // The person chose to carry on from the backup.
        let (db, opened) = current::carry_on(&cluster, &exe()?).await?;
        let Opened::FromBackup { aside: Some(aside), made } = opened else { return Err("the refused folder wasn't kept".into()) };
        assert_eq!(made, Some(MADE), "when the backup it carried on from was made");
        assert_eq!(aside, data.path().join("agent-store-set-aside-1"));
        assert!(aside.join("PG_VERSION").is_file(), "the refused folder is kept whole");
        still_there(&db, &w).await?;
        let rows = db.query("SELECT architecture FROM agent_store_version", &[]).await?;
        assert_eq!(rows.first().map(|r| r.get::<String>(0)).transpose()?.as_deref(), Some(std::env::consts::ARCH));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn another_postgresql_version_is_refused_by_name_and_carries_on() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let db = open(&cluster).await?;
        let w = work(&db).await?;
        Keeper::new(&cluster).keep(&db).await?;
        db.close().await?;
        // A data folder another PostgreSQL major version wrote.
        std::fs::write(cluster.join("PG_VERSION"), "16\n")?;
        let error = open(&cluster).await.err().ok_or("another version's store opened")?;
        assert_eq!(refusal(&error), Some(Refusal::OtherVersion));
        let (db, opened) = current::carry_on(&cluster, &exe()?).await?;
        let Opened::FromBackup { aside, .. } = opened else { return Err("not carried on".into()) };
        assert!(aside.is_some_and(|a| std::fs::read_to_string(a.join("PG_VERSION")).is_ok_and(|v| v == "16\n")));
        still_there(&db, &w).await?;
        db.close().await?;
        Ok(())
    })
}

/// Copied while an agent writes, to another computer where the data folder has the same path (the
/// same user name), or back where it was taken from: the copy opens from its backup.
#[test]
fn a_folder_copied_while_the_store_is_written_opens_from_its_backup() -> Result {
    pollster::block_on(async {
        let top = tempfile::tempdir()?;
        let data = top.path().join("data");
        let cluster = data.join("agent-store");
        let (db, opened) = current::open_on(&cluster, &exe()?, Some(HERE)).await?;
        assert_eq!(opened, Opened::AsItWas);
        current::mark_open_on(&cluster, Some(HERE))?;
        let w = work(&db).await?;
        Keeper::new(&cluster).keep(&db).await?;

        // An agent keeps writing while the folder is copied.
        let stop = Arc::new(AtomicBool::new(false));
        let written = Arc::new(AtomicUsize::new(0));
        let writer = {
            let (db, stop, written, (session, token)) = (db.clone(), stop.clone(), written.clone(), w.first.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    let n = written.load(Ordering::Acquire);
                    let body = format!("note {n} {}", "x".repeat(2000));
                    if pollster::block_on(external::remember(&db, session, &token, "model", &body, &[0., 1.])).is_err() {
                        break;
                    }
                    written.fetch_add(1, Ordering::AcqRel);
                }
            })
        };
        while written.load(Ordering::Acquire) < 5 {
            std::thread::yield_now();
        }
        let copy = top.path().join("copy");
        let before = written.load(Ordering::Acquire);
        copy_folder(&data, &copy)?;
        let during = written.load(Ordering::Acquire) - before;
        stop.store(true, Ordering::Release);
        writer.join().map_err(|_| "the writer stopped")?;
        db.close().await?;
        assert!(during > 0, "nothing was written while the folder was copied");

        // The copy at the same path, on the other computer.
        std::fs::rename(&data, top.path().join("original"))?;
        std::fs::rename(&copy, &data)?;
        let (db, opened) = current::open_on(&cluster, &exe()?, Some(ELSEWHERE)).await?;
        let aside = data.join("agent-store-set-aside-1");
        assert!(matches!(&opened, Opened::FromBackup { aside: Some(a), .. } if *a == aside), "the copy carried on from the backup: {opened:?}");
        assert!(aside.join("PG_VERSION").is_file(), "the half-written copy is kept");
        still_there(&db, &w).await?;
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_data_folder_without_its_store_is_made_from_the_backup() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let db = open(&cluster).await?;
        let w = work(&db).await?;
        Keeper::new(&cluster).keep(&db).await?;
        db.close().await?;
        // A whole-app restore brings the backup, never the database's own files.
        let elsewhere = tempfile::tempdir()?;
        std::fs::rename(&cluster, elsewhere.path().join("agent-store"))?;
        let (db, opened) = current::open(&cluster, &exe()?).await?;
        assert!(matches!(opened, Opened::FromBackup { aside: None, .. }), "{opened:?}");
        still_there(&db, &w).await?;
        db.close().await?;
        // A damaged backup is never carried on from: nothing is set aside for it.
        std::fs::write(data.path().join(current::CURRENT), b"{\"format\":\"mailcraft-agent-store-v2\"}")?;
        assert!(current::carry_on(&cluster, &exe()?).await.is_err());
        assert!(cluster.join("PG_VERSION").is_file());
        assert!(!data.path().join("agent-store-set-aside-1").exists());
        // Copied while open, with a backup that doesn't restore: its own files are opened.
        std::fs::write(data.path().join("agent-store-open"), b"/elsewhere/agent-store")?;
        let (db, opened) = current::open(&cluster, &exe()?).await?;
        assert_eq!(opened, Opened::AsItWas);
        still_there(&db, &w).await?;
        db.close().await?;
        assert!(!data.path().join("agent-store-set-aside-1").exists());
        Ok(())
    })
}

/// Damage the file at `path` as a torn write would: past its first 16 bytes (which say which
/// build wrote a control file), bytes that aren't what PostgreSQL wrote.
fn damage(path: &Path) -> std::io::Result<()> {
    let mut bytes = std::fs::read(path)?;
    bytes.resize(bytes.len().max(8192), 0);
    for byte in bytes.iter_mut().skip(16).take(4096) {
        *byte ^= 0x5a;
    }
    std::fs::write(path, bytes)
}

/// A store with an agent's session in it, closed; where its `agent_store_version` table's file
/// is, under `base/`.
async fn a_store_with_work(cluster: &Path) -> Result<PathBuf> {
    let db = open(cluster).await?;
    external::create_named(&db, "planner", "monday").await?;
    let rows = db.query("SELECT pg_relation_filepath('agent_store_version')", &[]).await?;
    let table = rows.first().ok_or("no table")?.get::<String>(0)?;
    db.close().await?;
    Ok(cluster.join(table))
}

/// Fork issue 79: a store whose own files are damaged (its control file under `global/`, or a
/// table's under `base/`), with no backup to carry on from, is set aside and a new, empty one
/// opens and serves in its place; a backup that doesn't restore goes aside with it.
#[test]
fn a_damaged_store_without_a_backup_is_set_aside_and_a_new_one_opens() -> Result {
    pollster::block_on(async {
        for damaged in ["global/pg_control", "base"] {
            let data = tempfile::tempdir()?;
            let cluster = data.path().join("agent-store");
            let table = a_store_with_work(&cluster).await?;
            damage(&if damaged == "base" { table } else { cluster.join(damaged) })?;
            std::fs::write(data.path().join(current::CURRENT), b"{\"format\":\"damaged\"}")?;
            assert!(open(&cluster).await.is_err(), "{damaged}: the damaged store still opened");

            let (db, opened) = current::open(&cluster, &exe()?).await?;
            let aside = data.path().join("agent-store-set-aside-1");
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "{damaged}");
            assert!(aside.join("PG_VERSION").is_file(), "{damaged}: the damaged folder is kept");
            assert_eq!(std::fs::read(aside.join(current::CURRENT))?, b"{\"format\":\"damaged\"}", "its backup with it");
            assert!(!data.path().join(current::CURRENT).exists(), "{damaged}: no backup beside the new store yet");
            // The new store is empty, and serves.
            let sessions = db.query("SELECT count(*) FROM agent_sessions", &[]).await?;
            assert_eq!(sessions.first().ok_or("no count")?.get::<i64>(0)?, 0);
            let (session, credential) = external::create_named(&db, "writer", "tuesday").await?;
            assert!(external::resume(&db, session, &credential).await?.is_some());
            db.close().await?;
            let (db, opened) = current::open(&cluster, &exe()?).await?;
            // As it is, and said again: the window hasn't said it showed where the old one is.
            assert_eq!(opened, Opened::Afresh { aside }, "{damaged}: the new store opens as it is next time");
            db.close().await?;
        }
        Ok(())
    })
}

/// A damaged store with a backup that restores is left as it is: the window offers the backup.
/// A store refused for a reason MailCraft names is never set aside, backup or none.
#[test]
fn only_a_damaged_store_without_a_backup_is_set_aside() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        a_store_with_work(&cluster).await?;
        let db = open(&cluster).await?;
        Keeper::new(&cluster).keep(&db).await?;
        db.close().await?;
        damage(&cluster.join("global/pg_control"))?;
        let error = current::open(&cluster, &exe()?).await.err().ok_or("a damaged store opened")?;
        assert_eq!(refusal(&error), None);
        assert!(cluster.join("PG_VERSION").is_file());
        assert!(!data.path().join("agent-store-set-aside-1").exists());

        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        a_store_with_work(&cluster).await?;
        let db = open(&cluster).await?;
        db.exec("UPDATE agent_store_version SET version=99").await?;
        db.close().await?;
        let error = current::open(&cluster, &exe()?).await.err().ok_or("a newer store opened")?;
        assert_eq!(refusal(&error), Some(Refusal::Newer));
        assert!(cluster.join("PG_VERSION").is_file());
        assert!(!data.path().join("agent-store-set-aside-1").exists());
        Ok(())
    })
}

/// Fork issue 79: a store is set aside only on PostgreSQL's word that its files are damaged.
/// One it can't read for its permissions, or one MailCraft's own schema doesn't fit, is left as
/// it is, with no backup or with one; so is one whose control file another build wrote.
#[test]
fn a_store_that_fails_for_another_reason_than_damage_is_never_set_aside() -> Result {
    use std::os::unix::fs::PermissionsExt;
    pollster::block_on(async {
        for failing in ["control file unreadable", "table unreadable", "schema", "another build"] {
            let data = tempfile::tempdir()?;
            let cluster = data.path().join("agent-store");
            let table = a_store_with_work(&cluster).await?;
            match failing {
                "control file unreadable" => std::fs::set_permissions(cluster.join("global/pg_control"), std::fs::Permissions::from_mode(0o000))?,
                "table unreadable" => std::fs::set_permissions(&table, std::fs::Permissions::from_mode(0o000))?,
                "schema" => {
                    // A column MailCraft's schema indexes, gone: its own index then fails.
                    let db = open(&cluster).await?;
                    db.exec("DROP INDEX agent_conversations_by_member; ALTER TABLE agent_conversation_members DROP COLUMN conversation CASCADE")
                        .await?;
                    db.close().await?;
                }
                _ => std::fs::write(cluster.join("global/pg_control"), vec![0x5a; 8192])?,
            }
            let error = current::open(&cluster, &exe()?).await.err().ok_or(format!("{failing}: it opened"))?;
            assert_eq!(refusal(&error), None, "{failing}");
            assert!(cluster.join("PG_VERSION").is_file(), "{failing}: the store is where it was");
            assert!(!data.path().join("agent-store-set-aside-1").exists(), "{failing}: {error}");
            let unfinished = std::fs::read_dir(data.path())?.filter_map(|entry| entry.ok()).filter(|entry| entry.file_name() != "agent-store");
            assert_eq!(unfinished.count(), 0, "{failing}: nothing else beside it");
        }
        Ok(())
    })
}
