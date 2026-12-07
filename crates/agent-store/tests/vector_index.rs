#![cfg(any(target_os = "linux", target_os = "macos"))]
use mailcraft_agent_store::{external, open};

#[test]
fn large_tied_partition_keeps_id_order_and_cannot_read_other_sessions_or_models() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("db")).await?;
        let (a, token) = external::create(&db).await?;
        let (b, other) = external::create(&db).await?;
        let vector = [1.; 32];
        let raw = format!("{vector:?}");
        db.query(
            "INSERT INTO agent_memories(session_id,model,body,embedding)
            SELECT $1,'main',n::text,$2::text::vector FROM generate_series(1,520) n ORDER BY n::integer",
            &[&a, &raw],
        )
        .await?;
        external::remember(&db, a, &token, "other model", "wrong model", &vector).await?;
        external::remember(&db, b, &other, "main", "other session", &vector).await?;
        external::remember(&db, a, &token, "main", "other dimensions", &[1., 1.]).await?;
        // Reopen data predating this index. All rows, including other model dimensions, survive.
        db.exec("DROP INDEX IF EXISTS agent_memories_cosine_32").await?;
        db.close().await?;
        let db = open(&folder.path().join("db")).await?;
        let rebuilt = db.query("SELECT to_regclass('agent_memories_cosine_32') IS NOT NULL", &[]).await?;
        assert!(!rebuilt[0].get::<bool>(0)?);
        assert!(external::nearest(&db, a, &other, "main", &vector, 8).await.is_err());
        let writer = db.transaction().await?;
        writer.exec("LOCK TABLE agent_memories IN ROW EXCLUSIVE MODE").await?;
        // Contending optional maintenance must never block readers or poison the exact query.
        let fallback = external::nearest(&db, a, &token, "main", &vector, 8).await?;
        assert_eq!(fallback.len(), 8);
        let absent = writer.query("SELECT to_regclass('agent_memories_cosine_32') IS NULL", &[]).await?;
        assert!(absent[0].get::<bool>(0)?);
        writer.rollback().await?;
        let hits = external::nearest(&db, a, &token, "main", &vector, 8).await?;
        let indexed = db.query("SELECT to_regclass('agent_memories_cosine_32') IS NOT NULL", &[]).await?;
        assert!(indexed[0].get::<bool>(0)?);
        assert_eq!(hits.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4", "5", "6", "7", "8"]);
        assert_eq!(external::nearest(&db, b, &other, "main", &vector, 8).await?[0].1, "other session");
        assert!(external::nearest(&db, a, &other, "main", &vector, 8).await.is_err());
        assert_eq!(external::nearest(&db, a, &token, "main", &[1., 1.], 8).await?[0].1, "other dimensions");
        db.close().await?;
        Ok(())
    })
}
