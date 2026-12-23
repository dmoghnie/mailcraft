//! The indexed documents' records (fork issue 213): kept by the window a batch at a time, all or
//! none; found by their source and by an item's id there; replaced, let go one by one and all at
//! once; refused out of bounds; never in the store's own backup; and reached over the desktop's
//! private method alone.
use super::{Record, Write};
use crate::{backup, desktop_queries, documents, open};
use serde_json::json;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn record(id: &str, path: &str, item: &str) -> Record {
    Record {
        id: id.into(),
        folder: "a1b2c3d4".into(),
        path: path.into(),
        source: "postscan-mail".into(),
        source_name: "PostScan Mail".into(),
        source_id: item.into(),
        date: 1_790_000_000,
        size: 4_096,
        modified: 1_790_000_100,
        indexed: 1_790_000_200,
        hash: "0123456789abcdef0123456789abcdef".into(),
        kind: "pdf".into(),
        pages: Some(2),
        cut: false,
    }
}

#[test]
fn records_are_kept_found_by_their_source_and_let_go() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agents");
        let db = open(&cluster).await?;
        let ledger = record("s0000000001", "2026/Quartz/ledger.pdf", "197299");
        let letter = record("s0000000002", "2026/Quartz/letter.pdf", "197300");
        assert_eq!(documents::apply(&db, &[Write::Reset, Write::Put(Box::new(ledger.clone())), Write::Put(Box::new(letter.clone()))]).await?, 2);

        // By its source, and by the item's id there.
        assert_eq!(documents::by_source(&db, "postscan-mail", Some("197299"), 10).await?, std::slice::from_ref(&ledger));
        assert_eq!(documents::by_source(&db, "postscan-mail", None, 10).await?.len(), 2);
        assert!(documents::by_source(&db, "drive", None, 10).await?.is_empty());

        // Read again, a record takes the place of the one with its id.
        let again = Record { size: 8_192, cut: true, pages: None, ..ledger.clone() };
        assert_eq!(documents::apply(&db, &[Write::Put(Box::new(again.clone()))]).await?, 2);
        assert_eq!(documents::by_source(&db, "postscan-mail", Some("197299"), 10).await?, [again]);

        // All or none: a record out of bounds takes the batch's other writes with it.
        for bad in [
            Record { id: "d0000000003".into(), ..letter.clone() },
            Record { path: "../outside.pdf".into(), ..record("s0000000003", "x", "1") },
            Record { path: "/etc/hosts".into(), ..record("s0000000003", "x", "1") },
            Record { kind: "program".into(), ..record("s0000000003", "x.pdf", "1") },
            Record { size: -1, ..record("s0000000003", "x.pdf", "1") },
            Record { folder: String::new(), ..record("s0000000003", "x.pdf", "1") },
        ] {
            let refused = documents::apply(&db, &[Write::Drop("s0000000002".into()), Write::Put(Box::new(bad))]).await;
            assert!(refused.is_err());
            assert_eq!(documents::count(&db).await?, 2, "nothing of a refused batch is kept");
        }
        assert!(documents::apply(&db, &[Write::Drop("not an id".into())]).await.is_err());
        let many: Vec<Write> = (0..=documents::WRITES_MOST).map(|_| Write::Reset).collect();
        assert!(documents::apply(&db, &many).await.is_err());

        // Kept across a restart, and never in the store's own backup.
        db.close().await?;
        let db = open(&cluster).await?;
        assert_eq!(documents::count(&db).await?, 2);
        assert!(!String::from_utf8_lossy(&backup::save(&db).await?).contains("Quartz"));

        assert_eq!(documents::apply(&db, &[Write::Drop("s0000000001".into())]).await?, 1);
        assert_eq!(documents::apply(&db, &[Write::Reset]).await?, 0);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn the_window_keeps_them_over_its_private_method() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let document = json!({
            "id": "s0000000001", "folder": "a1b2c3d4", "path": "2026/Quartz/ledger.pdf", "source": "postscan-mail",
            "sourceName": "PostScan Mail", "sourceId": "197299", "date": 1_790_000_000i64, "size": 4096, "modified": 1_790_000_100i64,
            "indexed": 1_790_000_200i64, "hash": "0123456789abcdef", "kind": "pdf", "pages": 2,
        });
        let writes = json!({"writes": [{"op": "reset"}, {"op": "put", "document": document}]});
        assert_eq!(desktop_queries::call(&db, "local.documents", &writes).await, Ok(json!({"kept": 1})));
        let kept = documents::by_source(&db, "postscan-mail", Some("197299"), 10).await?;
        assert_eq!((kept.len(), kept[0].path.as_str(), kept[0].pages, kept[0].cut), (1, "2026/Quartz/ledger.pdf", Some(2), false));
        let dropped = json!({"writes": [{"op": "drop", "id": "s0000000001"}]});
        assert_eq!(desktop_queries::call(&db, "local.documents", &dropped).await, Ok(json!({"kept": 0})));
        for junk in [
            json!({}),
            json!({"writes": "all"}),
            json!({"writes": [{"op": "erase"}]}),
            json!({"writes": [{"op": "put", "document": {"id": 7}}]}),
            json!({"writes": [{"op": "put", "document": {"id": "s0000000001", "folder": "a", "path": "../x", "kind": "pdf"}}]}),
            json!({"writes": [{"op": "drop"}]}),
        ] {
            assert!(desktop_queries::call(&db, "local.documents", &junk).await.is_err(), "{junk}");
        }
        db.close().await?;
        Ok(())
    })
}
