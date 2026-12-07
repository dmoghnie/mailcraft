#![cfg(any(target_os = "macos", target_os = "linux"))]
use mailcraft_agent_store::{external, open, scratch};

#[test]
fn quota_counts_utf8_replacements_and_prevents_cross_run_overflow() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let db = open(dir.path()).await.unwrap();
        let (first, a) = external::create_named(&db, "agent", "one").await.unwrap();
        let (second, b) = external::create_named(&db, "agent", "two").await.unwrap();
        scratch::local_set_limits(&db, 10, 13).await.unwrap();
        scratch::write(&db, first, &a, "k", Some("ééé")).await.unwrap();
        assert!(scratch::write(&db, second, &a, "k", Some("x")).await.is_err());
        assert!(scratch::write(&db, second, &b, "k", Some("123456")).await.is_err());
        scratch::write(&db, second, &b, "k", Some("12345")).await.unwrap();
        let usage = scratch::local_usage(&db, second).await.unwrap();
        assert_eq!((usage.agent_bytes, usage.run_bytes), (13, 6));
        scratch::local_set_limits(&db, 2, 3).await.unwrap();
        assert_eq!(scratch::read(&db, first, &a, "k").await.unwrap().as_deref(), Some("ééé"));
        scratch::write(&db, first, &a, "k", Some("x")).await.unwrap();
        scratch::write(&db, second, &b, "k", None).await.unwrap();
        assert_eq!(scratch::local_usage(&db, first).await.unwrap().agent_bytes, 2);
        db.close().await.unwrap();
    });
}
