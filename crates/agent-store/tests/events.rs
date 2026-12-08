//! Exercise the bundled child process, a real listener, and the database on disk.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::{error::Error, sync::mpsc, time::Duration};

#[test]
fn listener_receives_only_committed_rows_and_the_event_survives_reopening() -> Result<(), Box<dyn Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let (send, recv) = mpsc::channel();
        let token = mailcraft_agent_store::listen(&db, move |id| {
            let _ = send.send(id);
        })
        .await?;

        db.exec("INSERT INTO agent_sessions(owner) VALUES ('fixture')").await?;
        db.exec("NOTIFY mailcraft_agent_events, 'invalid'; NOTIFY mailcraft_agent_events, '-1'").await?;
        let aborted = db.transaction().await?;
        aborted.exec("INSERT INTO agent_events(session_id, kind) VALUES (1, 'discarded')").await?;
        aborted.rollback().await?;

        let tx = db.transaction().await?;
        let rows = tx.query("INSERT INTO agent_events(session_id, kind) VALUES (1, 'done') RETURNING id", &[]).await?;
        let id = rows.first().ok_or("missing inserted event")?.get::<i64>(0)?;
        assert!(recv.try_recv().is_err());
        tx.commit().await?;
        assert_eq!(recv.recv_timeout(Duration::from_secs(5))?, id);
        assert_eq!(mailcraft_agent_store::event_kind(&db, "fixture", 1, id).await?.as_deref(), Some("done"));
        assert_eq!(mailcraft_agent_store::event_kind(&db, "other", 1, id).await?, None);
        assert_eq!(mailcraft_agent_store::event_kind(&db, "fixture", 2, id).await?, None);
        mailcraft_agent_store::unlisten(&db, token).await?;
        db.close().await?;

        let db = mailcraft_agent_store::open(&dir).await?;
        let rows = db.query("SELECT id FROM agent_events", &[]).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get::<i64>(0)?, id);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_new_session_persists_its_owner_and_start_event_together() -> Result<(), Box<dyn Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = mailcraft_agent_store::open(&folder.path().join("agent-store")).await?;
        let owner = "fixture's agent";
        let id = mailcraft_agent_store::start_session(&db, owner).await?;
        assert!(mailcraft_agent_store::start_session(&db, "").await.is_err());
        let rows = db.query("SELECT s.id, s.owner, e.kind FROM agent_sessions s JOIN agent_events e ON e.session_id = s.id", &[]).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get::<i64>(0)?, id);
        assert_eq!(rows[0].get::<String>(1)?, owner);
        assert_eq!(rows[0].get::<String>(2)?, "session.started");
        db.close().await?;
        Ok(())
    })
}

#[test]
fn incompatible_database_is_left_in_place() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let marker = folder.path().join("PG_VERSION");
    std::fs::write(&marker, b"18\n")?;
    let error = pollster::block_on(mailcraft_agent_store::open(folder.path())).err().ok_or("database unexpectedly opened")?;
    assert!(error.to_string().contains("PostgreSQL 17"));
    assert_eq!(std::fs::read(marker)?, b"18\n");
    assert_eq!(std::fs::read_dir(folder.path())?.count(), 1);
    Ok(())
}

#[test]
fn nearest_memory_survives_restart_and_stays_with_its_session_and_model() -> Result<(), Box<dyn Error>> {
    use mailcraft_agent_store::memory::{nearest, remember};
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let s = mailcraft_agent_store::start_session(&db, "first").await?;
        let oversized = "é".repeat(32_769);
        assert!(remember(&db, "first", s, "m", &oversized, &[1., 0.]).await.is_err());
        assert!(remember(&db, "first", s, "m", "invalid vector", &[f32::NAN, 0.]).await.is_err());
        let id = remember(&db, "first", s, "m", "match", &[1., 0.]).await?;
        remember(&db, "first", s, "m", "far", &[0., 1.]).await?;
        remember(&db, "first", s, "m", "other dimensions", &[1., 0., 0.]).await?;
        remember(&db, "first", s, "other", "other model", &[1., 0.]).await?;
        assert!(remember(&db, "second", s, "m", "wrong owner", &[1., 0.]).await.is_err());
        db.close().await?;
        let db = mailcraft_agent_store::open(&dir).await?;
        assert_eq!(nearest(&db, "first", s, "m", &[1., 0.], 1).await?, [(id, "match".into())]);
        assert!(nearest(&db, "second", s, "m", &[1., 0.], 1).await?.is_empty());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn external_session_resumes_after_restart_only_with_its_credential() -> Result<(), Box<dyn Error>> {
    use mailcraft_agent_store::external::{create, nearest, remember, resume};
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let (session, token) = create(&db).await?;
        let (other, other_token) = create(&db).await?;
        let id = remember(&db, session, &token, "test", "fixture memory", &[1., 0.]).await?;
        assert!(remember(&db, session, &other_token, "test", "wrong session", &[1., 0.]).await.is_err());
        db.close().await?;
        let db = mailcraft_agent_store::open(&dir).await?;
        let owner = resume(&db, session, &token).await?.ok_or("missing session")?;
        assert_ne!(owner, token);
        assert_eq!(nearest(&db, session, &token, "test", &[1., 0.], 10).await?, [(id, "fixture memory".into())]);
        assert!(nearest(&db, session, &other_token, "test", &[1., 0.], 10).await.is_err());
        assert!(nearest(&db, other, &other_token, "test", &[1., 0.], 10).await?.is_empty());
        assert!(resume(&db, other, &token).await?.is_none());
        assert!(resume(&db, session, &other_token).await?.is_none());
        assert!(resume(&db, session, "").await?.is_none());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn opening_a_newer_schema_preserves_its_version_and_rows() -> Result<(), Box<dyn Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let session = mailcraft_agent_store::start_session(&db, "fixture").await?;
        // One past the newest version this build knows.
        let rows = db.query("UPDATE agent_store_version SET version=version+1 RETURNING version", &[]).await?;
        let newer = rows[0].get::<i32>(0)?;
        db.close().await?;
        let error = mailcraft_agent_store::open(&dir).await.err().ok_or("newer schema opened")?;
        assert!(error.to_string().contains("unsupported agent store schema"));
        let db = pglite::PGlite::open_multi_process(&dir, Default::default()).await?;
        let rows = db.query("SELECT version, id FROM agent_store_version CROSS JOIN agent_sessions", &[]).await?;
        assert_eq!((rows[0].get::<i32>(0)?, rows[0].get::<i64>(1)?), (newer, session));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn an_unversioned_store_keeps_its_searchable_memories_on_upgrade() -> Result<(), Box<dyn Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let session = mailcraft_agent_store::start_session(&db, "fixture").await?;
        let id = mailcraft_agent_store::memory::remember(&db, "fixture", session, "model", "existing note", &[0., 1.]).await?;
        let newest = db.query("SELECT version FROM agent_store_version", &[]).await?[0].get::<i32>(0)?;
        // The first desktop build had the same application tables and no version marker: it is
        // taken as version 1 and moved through the steps to the newest.
        db.exec("DROP TABLE agent_store_version").await?;
        db.close().await?;
        let db = mailcraft_agent_store::open(&dir).await?;
        let rows = db.query("SELECT version FROM agent_store_version", &[]).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get::<i32>(0)?, newest);
        assert_eq!(mailcraft_agent_store::memory::nearest(&db, "fixture", session, "model", &[0., 1.], 2).await?, [(id, "existing note".into())]);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_recorded_foreign_architecture_is_preserved() -> Result<(), Box<dyn Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let rows = db.query("SELECT architecture FROM agent_store_version", &[]).await?;
        assert_eq!(rows[0].get::<String>(0)?, std::env::consts::ARCH);
        db.exec("UPDATE agent_store_version SET architecture='fixture-other-cpu'").await?;
        db.close().await?;
        let error = mailcraft_agent_store::open(&dir).await.err().ok_or("foreign architecture opened")?;
        assert!(error.to_string().contains("different CPU architecture"));
        let db = pglite::PGlite::open_multi_process(&dir, Default::default()).await?;
        let rows = db.query("SELECT architecture FROM agent_store_version", &[]).await?;
        assert_eq!(rows[0].get::<String>(0)?, "fixture-other-cpu");
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_reconnected_agent_can_page_its_committed_events() -> Result<(), Box<dyn Error>> {
    use mailcraft_agent_store::external::{create, events_after, remember};
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("agents");
        let db = mailcraft_agent_store::open(&dir).await?;
        let (session, token) = create(&db).await?;
        let (other, other_token) = create(&db).await?;
        let first = events_after(&db, session, &token, 0, 1).await?;
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].1, "session.started");
        remember(&db, other, &other_token, "model", "other", &[1.]).await?;
        remember(&db, session, &token, "model", "ours", &[1.]).await?;
        db.close().await?;
        let db = mailcraft_agent_store::open(&dir).await?;
        let rest = events_after(&db, session, &token, first[0].0, 10).await?;
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].1, "memory.saved");
        assert!(events_after(&db, session, &token, rest[0].0, 10).await?.is_empty());
        assert!(events_after(&db, session, &other_token, 0, 10).await.is_err());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn desktop_delivers_every_committed_event_after_a_consumer_pause() -> Result<(), Box<dyn Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = mailcraft_agent_store::open(&folder.path().join("agents")).await?;
        let notices = mailcraft_agent_store::desktop_queries::subscribe(&db).await?;
        db.exec("INSERT INTO agent_sessions(owner) VALUES ('fixture')").await?;
        db.exec("INSERT INTO agent_events(session_id, kind) SELECT 1, 'fixture' FROM generate_series(1, 1024)").await?;
        // The forwarder has 256 slots. A paused consumer must retain the remaining committed IDs.
        std::thread::sleep(Duration::from_millis(250));
        for expected in 1..=1024 {
            assert_eq!(notices.recv_timeout(Duration::from_secs(5))?, ("event", expected, None));
        }
        drop(notices);
        db.close().await?;
        Ok(())
    })
}
