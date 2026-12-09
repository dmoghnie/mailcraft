//! Fork issue 79: a store whose own files are damaged, with no backup to carry on from, starts
//! again empty, and the window says where the old folder is kept, at every start until the
//! person dismisses it.
//! Synthetic data only.
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{MailApp, NullBackend, NullServices};
use serde_json::json;

/// Beside the store while a notice of a folder set aside for a new one is owed.
const JOURNAL: &str = "agent-store-afresh.json";

fn app() -> MailApp {
    MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)))
}

/// A request answered: the store has started, and told the window what it had to.
fn sessions(store: &Events, credential: &str) -> Value {
    let (req, answer) = ControlRequest::new("agents.sessions", json!({"credentials":[credential],"limit":5}));
    store.request(req);
    // None in time: null, which every check of it fails.
    answer.recv_timeout(Duration::from_secs(60)).unwrap_or(Value::Null)
}

/// The window drawn: a frame for its fonts, then one with what it shows.
fn draw(ctx: &egui::Context, app: &mut MailApp) {
    for _ in 0..2 {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 800.))), ..Default::default() };
        // No renderer here: the texture uploads are dropped.
        ctx.run_ui(input, |ui| app.ui(ui)).textures_delta.clear();
    }
}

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
    let aside = root.join("agent-store-set-aside-1");

    // MailCraft stops before the window shows the notice: it isn't lost.
    let store = Events::start(&root, egui::Context::default()).unwrap();
    // The old session isn't in the new store: its credential opens nothing, and nothing fails.
    let reply = sessions(&store, &credential);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["sessions"], json!([]));
    drop(store);
    assert!(root.join(JOURNAL).is_file(), "still owed");

    let store = Events::start(&root, egui::Context::default()).unwrap();
    assert_eq!(sessions(&store, &credential)["ok"], true);
    let mut app = app();
    // The window isn't drawn (it started put away, or is minimized): nothing is dismissed, so
    // nothing is told to the store, however long it waits.
    for _ in 0..20 {
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(root.join(JOURNAL).is_file(), "owed while the window isn't drawn");
    assert_eq!(app.agent_store_afresh_owed(), [aside.display().to_string()]);
    // Drawn, with other notices coming: on screen till dismissed, and owed till then.
    let ctx = egui::Context::default();
    draw(&ctx, &mut app);
    app.session.notice("Sent.", false);
    draw(&ctx, &mut app);
    for _ in 0..20 {
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(root.join(JOURNAL).is_file(), "owed while not dismissed");
    assert_eq!(app.agent_store_afresh_owed(), [aside.display().to_string()]);
    // Dismissed: the helper hears it, and it isn't owed.
    app.dismiss_agent_store_afresh(&aside.display().to_string());
    assert!(app.agent_store_afresh_owed().is_empty());
    let until = Instant::now() + Duration::from_secs(60);
    while root.join(JOURNAL).exists() && Instant::now() < until {
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!root.join(JOURNAL).exists(), "the helper heard it was dismissed");
    drop(store);

    let store = Events::start(&root, egui::Context::default()).unwrap();
    assert_eq!(sessions(&store, &credential)["ok"], true);
    let mut app = self::app();
    store.follow(&mut app);
    assert!(app.agent_store_afresh_owed().is_empty(), "said till dismissed, never again");
    drop(store);
    assert!(aside.join("PG_VERSION").is_file(), "the damaged folder is kept");
    assert!(cluster.join("PG_VERSION").is_file(), "a new store in its place");
    std::fs::remove_dir_all(root).unwrap();
}
