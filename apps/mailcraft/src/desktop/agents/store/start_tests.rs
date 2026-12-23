//! Fork issue 237: a store slow to start, or whose start failed for a reason that passes, is
//! waited for or tried again, and never offered its backup: only its helper's own word that its
//! files can't be used here offers it.
//! Synthetic data only.
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{Dialog, MailApp, NullBackend, NullServices};
use serde_json::json;

/// Beside a test's store: how its helper starts. `fail`: it ends without a word; a number: it
/// waits that many milliseconds before it serves.
const SAID: &str = "test-helper-start";
/// Beside a test's store that says how its helper starts: a line for each time it started.
const STARTS: &str = "test-helper-starts";
/// Beside a store while a MailCraft has it open.
const OPEN_MARKER: &str = "agent-store-open";

/// Said after a third of a second, tried again after half of one, the offer's backup looked at
/// five times a second.
const QUICK: Pace = Pace {
    said_after: Duration::from_millis(300),
    retry_first: Duration::from_millis(500),
    retry_most: Duration::from_secs(2),
    offer_look: Duration::from_millis(200),
};

/// The test helper, before it serves the store in `cluster`: as its test said beside it.
pub(super) fn as_the_test_says(cluster: &Path) {
    let Ok(said) = std::fs::read_to_string(cluster.with_file_name(SAID)) else { return };
    if let Ok(mut starts) = std::fs::OpenOptions::new().create(true).append(true).open(cluster.with_file_name(STARTS)) {
        use std::io::Write;
        let _ = writeln!(starts, "started");
    }
    match said.trim() {
        "fail" => std::process::exit(1),
        wait => std::thread::sleep(Duration::from_millis(wait.parse().unwrap_or(0))),
    }
}

fn app() -> MailApp {
    MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)))
}

/// The window drawn: a frame for its fonts, then one with what it shows.
fn draw(ctx: &egui::Context, app: &mut MailApp) {
    for _ in 0..2 {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 800.))), ..Default::default() };
        // No renderer here: the texture uploads are dropped.
        ctx.run_ui(input, |ui| app.ui(ui)).textures_delta.clear();
    }
}

/// A store with an agent's session in it and its backup beside it, closed: its data folder,
/// and the session's credential.
fn store_with_backup(name: &str) -> Result<(PathBuf, String), mailcraft_agent_store::StoreError> {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-start-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cluster = root.join("agent-store");
    let (_, credential) = pollster::block_on(async {
        let db = mailcraft_agent_store::open(&cluster).await?;
        let made = mailcraft_agent_store::external::create_named(&db, "planner", "monday").await?;
        mailcraft_agent_store::backup::current::Keeper::new(&cluster).keep(&db).await?;
        db.close().await?;
        Ok::<_, mailcraft_agent_store::StoreError>(made)
    })?;
    Ok((root, credential))
}

/// The sessions `credential` opens, asked of the store: its answer, or null when none came.
fn sessions(store: &Events, credential: &str) -> Value {
    let (req, answer) = ControlRequest::new("agents.sessions", json!({"credentials":[credential],"limit":5}));
    store.request(req);
    answer.recv_timeout(Duration::from_secs(180)).unwrap_or(Value::Null)
}

fn notices(app: &MailApp) -> Vec<&str> {
    app.session.notices.iter().map(|notice| notice.text.as_str()).collect()
}

fn said(app: &MailApp, start: &str) -> bool {
    app.session.notices.iter().any(|notice| notice.text.starts_with(start))
}

fn starts(root: &Path) -> usize {
    std::fs::read_to_string(root.join(STARTS)).map(|said| said.lines().count()).unwrap_or(0)
}

/// As on a busy computer, where the store's first answer took minutes (its database program
/// unpacked again): the wait ran out, the window said the store's files didn't open and offered
/// to restore its backup, and the store opened by itself a minute later.
#[test]
fn a_store_slow_to_start_is_waited_for_and_never_offered_its_backup() {
    let (root, credential) = store_with_backup("slow").unwrap();
    std::fs::write(root.join(SAID), "4000").unwrap();
    let store = Events::start_paced(&root, egui::Context::default(), QUICK).unwrap();
    let (mut app, ctx) = (app(), egui::Context::default());
    // Past the wait the window says so, and the store is waited for on.
    let until = Instant::now() + Duration::from_secs(120);
    while !said(&app, "Agent storage is taking a while to start.") {
        assert!(Instant::now() < until, "never said to be starting: {:?}", notices(&app));
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(20));
    }
    draw(&ctx, &mut app);
    assert!(app.ui.dialog.is_none(), "no backup is offered for a slow start");
    // The helper waited for answers: it wasn't given up on and started over.
    let reply = sessions(&store, &credential);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["sessions"][0]["agent"], "planner");
    store.follow(&mut app);
    draw(&ctx, &mut app);
    assert!(app.ui.dialog.is_none(), "nor once it opened");
    assert!(!said(&app, "Agent storage could not open"), "{:?}", notices(&app));
    assert_eq!(notices(&app).last(), Some(&"Agent storage is open now."), "said, after it was said to be slow");
    assert_eq!(starts(&root), 1, "one helper, waited for");
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// A helper that ended without saying why (it crashed, another MailCraft still had the store):
/// nothing says the store's files are at fault, so no backup is offered, and the store is
/// started again unasked.
#[test]
fn a_start_that_ended_without_a_word_is_tried_again_and_never_offered_its_backup() {
    let (root, credential) = store_with_backup("lost").unwrap();
    std::fs::write(root.join(SAID), "fail").unwrap();
    let store = Events::start_paced(&root, egui::Context::default(), QUICK).unwrap();
    let (mut app, ctx) = (app(), egui::Context::default());
    assert_eq!(sessions(&store, &credential), json!({"ok":false,"error":STORE_UNAVAILABLE}));
    store.follow(&mut app);
    draw(&ctx, &mut app);
    assert!(said(&app, "Agent storage could not open"), "{:?}", notices(&app));
    assert!(app.ui.dialog.is_none(), "no backup is offered: nothing said its files are at fault");
    // With nothing more asked of it, it's started again, more than once (one start may still be
    // for what the window asked as it was drawn).
    let (asked, until) = (starts(&root), Instant::now() + Duration::from_secs(120));
    while starts(&root) < asked + 2 {
        assert!(Instant::now() < until, "not started again unasked: {} starts", starts(&root));
        std::thread::sleep(Duration::from_millis(50));
    }
    // What stopped it passes: the next of those starts opens it.
    std::fs::write(root.join(SAID), "0").unwrap();
    let until = Instant::now() + Duration::from_secs(120);
    while !root.join(OPEN_MARKER).is_file() {
        assert!(Instant::now() < until, "never opened");
        std::thread::sleep(Duration::from_millis(50));
    }
    // And the window, which said it couldn't open, says that it has.
    let until = Instant::now() + Duration::from_secs(120);
    while !said(&app, "Agent storage is open now.") {
        assert!(Instant::now() < until, "never said to be open: {:?}", notices(&app));
        store.follow(&mut app);
        std::thread::sleep(Duration::from_millis(50));
    }
    let reply = sessions(&store, &credential);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["sessions"][0]["agent"], "planner");
    store.follow(&mut app);
    draw(&ctx, &mut app);
    assert!(app.ui.dialog.is_none());
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

/// The helper's own word that the store's files are damaged (PostgreSQL said so of its control
/// file) still offers the backup beside them, and such a start isn't tried again unasked.
#[test]
fn files_the_helper_calls_damaged_are_offered_their_backup() {
    let (root, credential) = store_with_backup("damaged").unwrap();
    // Its control file damaged, as a torn write would (past the bytes saying which build wrote it).
    let control = root.join("agent-store").join("global").join("pg_control");
    let mut bytes = std::fs::read(&control).unwrap();
    bytes.iter_mut().skip(16).take(64).for_each(|byte| *byte ^= 0x5a);
    std::fs::write(&control, bytes).unwrap();
    std::fs::write(root.join(SAID), "0").unwrap();
    let store = Events::start_paced(&root, egui::Context::default(), QUICK).unwrap();
    let (mut app, ctx) = (app(), egui::Context::default());
    assert_eq!(sessions(&store, &credential), json!({"ok":false,"error":STORE_UNAVAILABLE}));
    store.follow(&mut app);
    draw(&ctx, &mut app);
    assert!(matches!(app.ui.dialog, Some(Dialog::AgentStoreBackup { refusal: None, .. })), "the backup is offered: {:?}", notices(&app));
    // Started as MailCraft did, for the request, and for what the window asked: once those are
    // answered, not again by itself, however long it's left.
    let until = Instant::now() + Duration::from_secs(60);
    let mut tried = starts(&root);
    loop {
        std::thread::sleep(QUICK.retry_most * 2);
        let now = starts(&root);
        if now == tried {
            break;
        }
        assert!(Instant::now() < until, "damaged files don't pass, and are still tried again unasked: {now} starts");
        tried = now;
    }
    drop(store);
    assert!(root.join("agent-store").join("PG_VERSION").is_file(), "the store is left where it is");
    assert!(!root.join("agent-store-set-aside-1").exists(), "nothing is set aside unasked while a backup can be offered");
    std::fs::remove_dir_all(root).unwrap();
}

/// The backup was offered for a store its helper refused; the store then opens after all (what
/// refused it was put right). The offer, still up, says of an open store that it can't open:
/// it's withdrawn, and the window says the store opened.
#[test]
fn an_offer_still_up_when_the_store_opens_is_withdrawn() {
    let (root, credential) = store_with_backup("withdrawn").unwrap();
    // Its files say another version of the database wrote them.
    let version = root.join("agent-store").join("PG_VERSION");
    let written = std::fs::read(&version).unwrap();
    std::fs::write(&version, "16\n").unwrap();
    let store = Events::start_paced(&root, egui::Context::default(), QUICK).unwrap();
    let (mut app, ctx) = (app(), egui::Context::default());
    assert_eq!(sessions(&store, &credential), json!({"ok":false,"error":STORE_UNAVAILABLE}));
    store.follow(&mut app);
    draw(&ctx, &mut app);
    let refused = Some(mailcraft_ui_egui::AgentStoreRefusal::OtherVersion);
    assert!(matches!(app.ui.dialog, Some(Dialog::AgentStoreBackup { refusal, .. }) if refusal == refused), "the backup is offered");
    // The store opens, the offer still up.
    std::fs::write(&version, written).unwrap();
    let reply = sessions(&store, &credential);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["result"]["sessions"][0]["agent"], "planner");
    store.follow(&mut app);
    draw(&ctx, &mut app);
    assert!(app.ui.dialog.is_none(), "the offer is withdrawn: {:?}", notices(&app));
    assert_eq!(notices(&app).last(), Some(&"Agent storage opened after all: there's nothing to restore."));
    // It doesn't come back, and nothing is carried on from the backup.
    for _ in 0..5 {
        store.follow(&mut app);
        draw(&ctx, &mut app);
    }
    assert!(app.ui.dialog.is_none());
    assert!(!app.take_agent_store_carry_on());
    drop(store);
    assert!(!root.join("agent-store-set-aside-1").exists(), "the open store wasn't set aside");
    std::fs::remove_dir_all(root).unwrap();
}

/// The offer stays up while the backup beside the store is replaced (another MailCraft closing
/// the same data folder writes its last one): it names the one there now, the one Restore would
/// carry on from, where it went on naming the one there when it first asked. With none left,
/// there's nothing to offer.
#[test]
fn the_offer_names_the_backup_there_is_now() {
    const FIRST: i64 = 1_765_180_800;
    const SECOND: i64 = FIRST + 7 * 86_400;
    let (root, credential) = store_with_backup("named").unwrap();
    let backup = root.join(mailcraft_agent_store::backup::current::CURRENT);
    let made_at = |made: i64| {
        let mut said: Value = serde_json::from_slice(&std::fs::read(&backup).unwrap()).unwrap();
        said["made"] = made.into();
        std::fs::write(&backup, serde_json::to_vec(&said).unwrap()).unwrap();
    };
    made_at(FIRST);
    // Its files say another version of the database wrote them: refused, and the backup offered.
    std::fs::write(root.join("agent-store").join("PG_VERSION"), "16\n").unwrap();
    let store = Events::start_paced(&root, egui::Context::default(), QUICK).unwrap();
    let (mut app, ctx) = (app(), egui::Context::default());
    assert_eq!(sessions(&store, &credential), json!({"ok":false,"error":STORE_UNAVAILABLE}));
    store.follow(&mut app);
    draw(&ctx, &mut app);
    let offered = |app: &MailApp| match app.ui.dialog {
        Some(Dialog::AgentStoreBackup { made, .. }) => Some(made),
        _ => None,
    };
    assert_eq!(offered(&app), Some(FIRST));
    // Another backup takes its place, the offer still up.
    made_at(SECOND);
    let until = Instant::now() + Duration::from_secs(60);
    while offered(&app) != Some(SECOND) {
        assert!(Instant::now() < until, "still names the backup there was: {:?}", offered(&app));
        store.follow(&mut app);
        draw(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(50));
    }
    // And none: nothing is offered.
    std::fs::remove_file(&backup).unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    while app.ui.dialog.is_some() {
        assert!(Instant::now() < until, "still offers a backup that's gone");
        store.follow(&mut app);
        draw(&ctx, &mut app);
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
