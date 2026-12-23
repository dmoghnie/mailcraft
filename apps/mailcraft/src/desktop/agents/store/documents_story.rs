//! The indexed documents' records from the window to the agents' store (fork issue 213), through
//! the store's own worker and helper: a batch kept, found there by its source and the item's id,
//! one the store refuses said so, and the window's bounds the store's own.
// This test treats a failed step as a failed assertion.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use mailcraft_engine::{DocWrite, DocsNotKept, IndexedDocument};
use mailcraft_ui_egui::DocumentsRequest;

const WAIT: Duration = Duration::from_secs(60);

#[test]
fn the_windows_records_reach_the_store_and_a_refused_batch_is_said() {
    let dir = std::env::temp_dir().join(format!("mailcraft-documents-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.as_path();
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let store = Events::start(root, egui::Context::default()).unwrap();
    let send = |writes: Vec<DocWrite>| {
        let (reply, answer) = std::sync::mpsc::channel();
        store.requests.as_ref().unwrap().send(Work::Documents(DocumentsRequest { writes, reply })).unwrap();
        answer.recv_timeout(WAIT).unwrap()
    };
    let document = IndexedDocument {
        id: "s0123456789".into(),
        folder: "a1b2c3d4".into(),
        path: "2026/Quartz/ledger.pdf".into(),
        source: "postscan-mail".into(),
        source_name: "PostScan Mail".into(),
        source_id: "197299".into(),
        date: 1_790_000_000,
        size: 4_096,
        modified: 1_790_000_100,
        indexed: 1_790_000_200,
        hash: "0123456789abcdef0123456789abcdef".into(),
        kind: mailcraft_engine::DocKind::Pdf,
        pages: Some(2),
        cut: false,
    };
    assert_eq!(send(vec![DocWrite::Reset, DocWrite::Put { document: document.clone() }]), Ok(()));
    // One the store says no to (a path that leaves its folder) is refused, not sent again.
    let outside = IndexedDocument { path: "../outside.pdf".into(), ..document.clone() };
    assert!(matches!(send(vec![DocWrite::Put { document: outside }]), Err(DocsNotKept::Refused(_))));
    drop(store);
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        let kept = mailcraft_agent_store::documents::by_source(&db, "postscan-mail", Some("197299"), 10).await.unwrap();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!((kept[0].path.as_str(), kept[0].kind.as_str(), kept[0].pages), ("2026/Quartz/ledger.pdf", "pdf", Some(2)));
        assert_eq!(mailcraft_agent_store::documents::count(&db).await.unwrap(), 1);
        db.close().await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What the window sends at once, and keeps in all, is within what the store takes.
#[test]
fn the_windows_bounds_are_the_stores() {
    assert_eq!(mailcraft_engine::DOC_WRITES_MOST, mailcraft_agent_store::documents::WRITES_MOST);
    assert_eq!(i64::try_from(mailcraft_engine::DOCUMENTS_MOST), Ok(mailcraft_agent_store::documents::RECORDS_MOST));
}
