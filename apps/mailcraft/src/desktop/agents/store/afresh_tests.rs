//! Fork issue 79: a store whose own files are damaged, with no backup to carry on from, starts
//! again empty, and the window says where the old folder is kept. Synthetic data only.
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{MailApp, NullBackend, NullServices};
use serde_json::json;

#[test]
fn a_damaged_store_starts_afresh_and_the_window_says_where_the_old_one_is() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-afresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cluster = root.join("agent-store");
    let (_, credential) = pollster::block_on(async {
        let db = mailcraft_agent_store::open(&cluster).await.unwrap();
        let made = mailcraft_agent_store::external::create_named(&db, "planner", "monday").await.unwrap();
        db.close().await.unwrap();
        made
    });
    // Its control file damaged, as a torn write would (past the bytes saying which build wrote
    // it); its version file still there.
    let control = cluster.join("global").join("pg_control");
    let mut bytes = std::fs::read(&control).unwrap();
    bytes.iter_mut().skip(16).take(64).for_each(|byte| *byte ^= 0x5a);
    std::fs::write(&control, bytes).unwrap();
    let store = Events::start(&root, egui::Context::default()).unwrap();
    // The old session isn't in the new store: its credential opens nothing, and nothing fails.
    let (req, answer) = ControlRequest::new("agents.sessions", json!({"credentials":[credential],"limit":5}));
    store.request(req);
    let reply = answer.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["sessions"], json!([]));
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    store.follow(&mut app);
    let aside = root.join("agent-store-set-aside-1");
    let said = app.session.notices.iter().map(|notice| notice.text.as_str()).collect::<Vec<_>>();
    assert_eq!(
        said,
        [format!(
            "Agent storage couldn't open its files and had no backup to carry on from, so it started again, empty. Its old folder is kept at {}.",
            aside.display()
        )]
    );
    drop(store);
    assert!(aside.join("PG_VERSION").is_file(), "the damaged folder is kept");
    assert!(cluster.join("PG_VERSION").is_file(), "a new store in its place");
    std::fs::remove_dir_all(root).unwrap();
}
