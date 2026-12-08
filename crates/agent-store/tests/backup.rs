#![cfg(any(target_os = "macos", target_os = "linux"))]
use mailcraft_agent_store::{backup, external, open, scratch};
#[test]
fn a_failed_restore_rolls_back_and_a_valid_backup_keeps_committed_data() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let db = open(dir.path()).await.unwrap();
        let (s, token) = external::create_named(&db, "worker", "first").await.unwrap();
        external::remember(&db, s, &token, "model", "durable memory", &[1., 0.]).await.unwrap();
        scratch::write(&db, s, &token, "note", Some("at backup")).await.unwrap();
        let saved = backup::save(&db).await.unwrap();
        scratch::write(&db, s, &token, "note", Some("after backup")).await.unwrap();
        let mut invalid: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        invalid["tables"]["agent_scratch"][0]["session_id"] = serde_json::json!(10000);
        assert!(backup::restore(&db, &serde_json::to_vec(&invalid).unwrap()).await.is_err());
        // A valid checksum cannot bypass database constraints. Exercise rollback after TRUNCATE.
        let bytes = serde_json::to_vec(&invalid["tables"]).unwrap();
        let hash = db.query("SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await.unwrap()[0].get::<String>(0).unwrap();
        invalid["sha256"] = serde_json::json!(hash);
        assert!(backup::restore(&db, &serde_json::to_vec(&invalid).unwrap()).await.is_err());
        assert_eq!(scratch::read(&db, s, &token, "note").await.unwrap().as_deref(), Some("after backup"));
        backup::restore(&db, &saved).await.unwrap();
        assert_eq!(scratch::read(&db, s, &token, "note").await.unwrap().as_deref(), Some("at backup"));
        assert_eq!(external::nearest(&db, s, &token, "model", &[1., 0.], 1).await.unwrap()[0].1, "durable memory");
        assert!(external::create(&db).await.unwrap().0 > s);
        db.close().await.unwrap();
    });
}

#[test]
fn a_backup_from_before_backups_recorded_a_version_still_restores() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let db = open(dir.path()).await.unwrap();
        let (s, token) = external::create_named(&db, "worker", "first").await.unwrap();
        scratch::write(&db, s, &token, "note", Some("at backup")).await.unwrap();
        let mut saved: serde_json::Value = serde_json::from_slice(&backup::save(&db).await.unwrap()).unwrap();
        let version = db.query("SELECT version FROM agent_store_version", &[]).await.unwrap()[0].get::<i32>(0).unwrap();
        assert_eq!(saved["schema"], version);
        // The first format named no version: its tables are at version 1.
        saved.as_object_mut().unwrap().remove("schema");
        saved["format"] = serde_json::json!("mailcraft-agent-store-v1");
        scratch::write(&db, s, &token, "note", Some("after backup")).await.unwrap();
        backup::restore(&db, &serde_json::to_vec(&saved).unwrap()).await.unwrap();
        assert_eq!(scratch::read(&db, s, &token, "note").await.unwrap().as_deref(), Some("at backup"));
        // A version-less envelope that claims the new format is refused.
        saved["format"] = serde_json::json!("mailcraft-agent-store-v2");
        assert!(backup::restore(&db, &serde_json::to_vec(&saved).unwrap()).await.is_err());
        db.close().await.unwrap();
    });
}
