//! Issue 128: a data folder copied to a computer with another kind of processor, with two
//! separately started stdio MCP clients. Before the move they open sessions and talk; MailCraft
//! quits (its last backup of the store taken); the folder is copied, its store marked as another
//! processor's; on the copy the store is refused, the window offers its backup, and once the
//! person chose it the same clients, with the same credentials, read their conversation again.
use super::mailbox_clients::Client;
use super::*;
use mailcraft_engine::{Session, model::dates::Clock};
use mailcraft_ui_egui::{NullBackend, NullServices};

fn with(session: &Value, mut fields: Value) -> Value {
    fields["session"] = session["session"].clone();
    fields["credential"] = session["credential"].clone();
    fields
}

fn app() -> MailApp {
    let mut app = MailApp::new(Session::open(None, Clock::new(0, 0)), Box::new(NullBackend), Box::new(NullServices(0)));
    app.session.prefs.agents = true;
    app.session.prefs.agents_run = true;
    app
}

/// Answer the window's questions (each allowed) until `work` ends.
// The test driver treats a client that panicked as a failed assertion.
#[allow(clippy::unwrap_used)]
fn serve<T: Send + 'static>(
    app: &mut MailApp,
    channel: &mut Channel,
    store: &store::Events,
    ctx: &egui::Context,
    work: std::thread::JoinHandle<T>,
) -> T {
    let start = Instant::now();
    while !work.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(90), "clients timed out");
        channel.follow(app, ctx, Some(store));
        for (ticket, _, _) in &channel.asking {
            app.agent_decide(*ticket, true, false);
        }
        store.follow(app);
        std::thread::sleep(Duration::from_millis(5));
    }
    work.join().unwrap()
}

// A folder that can't be copied fails the test.
#[allow(clippy::unwrap_used)]
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_folder(&entry.path(), &to.join(entry.file_name()));
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
#[ignore = "requires the built mailcraft-cli at MAILCRAFT_TEST_MCP_CLI"]
fn agents_carry_on_with_their_credentials_in_a_folder_moved_to_another_processor() {
    let cli = PathBuf::from(std::env::var_os("MAILCRAFT_TEST_MCP_CLI").unwrap());
    let top = std::env::temp_dir().join(format!("mailcraft-stdio-moved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    let (first, second) = (top.join("first-computer"), top.join("second-computer"));
    std::fs::create_dir_all(&first).unwrap();
    let ctx = egui::Context::default();

    // On the first computer.
    let mut window = app();
    let store = store::Events::start(&first, ctx.clone()).unwrap();
    let mut channel = Channel::new(Some(first.clone()));
    channel.follow(&mut window, &ctx, Some(&store));
    let (path, program) = (first.clone(), cli.clone());
    let talked = std::thread::spawn(move || {
        let mut a = Client::open(&program, &path, "planner");
        let mut b = Client::open(&program, &path, "writer");
        let a_session = a.call("create_agent_session", json!({"agent":"Planner","run":"Move"}));
        let b_session = b.call("create_agent_session", json!({"agent":"Writer","run":"Move"}));
        let id = a.call("create_agent_conversation", with(&a_session, json!({"recipients":[b_session["session"]]})))["conversation"].clone();
        a.call("send_agent_message", with(&a_session, json!({"conversation":id,"requestId":"q","body":"Draft the invoice reply."})));
        (a_session, b_session, id)
    });
    let (a_session, b_session, id) = serve(&mut window, &mut channel, &store, &ctx, talked);
    // MailCraft quits: the store's last backup is taken as it closes.
    channel.stop();
    drop(store);
    assert!(first.join("agent-store-backup.json").is_file(), "the backup was taken at quit");
    assert!(!first.join("agent-store-open").exists(), "the store closed properly");
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&first.join("agent-store")).await.unwrap();
        db.exec("UPDATE agent_store_version SET architecture='fixture-other-cpu'").await.unwrap();
        db.close().await.unwrap();
    });
    copy_folder(&first, &second);

    // On the second computer: refused, offered, carried on.
    let mut window = app();
    let store = store::Events::start(&second, ctx.clone()).unwrap();
    let mut channel = Channel::new(Some(second.clone()));
    let offered = Instant::now();
    while !matches!(window.ui.dialog, Some(mailcraft_ui_egui::Dialog::AgentStoreBackup { .. })) {
        assert!(offered.elapsed() < Duration::from_secs(60), "the backup wasn't offered");
        store.follow(&mut window);
        ctx.run_ui(egui::RawInput::default(), |ui| window.ui(ui)).textures_delta.clear();
        std::thread::sleep(Duration::from_millis(5));
    }
    window.ui.dialog = None;
    window.carry_on_agent_store();
    store.follow(&mut window);
    channel.follow(&mut window, &ctx, Some(&store));
    let (path, program) = (second.clone(), cli);
    let read = std::thread::spawn(move || {
        let mut a = Client::open(&program, &path, "planner-again");
        let mut b = Client::open(&program, &path, "writer-again");
        let inbox = b.call("read_agent_messages", with(&b_session, json!({"conversation":id,"limit":8})));
        let mine = a.call("read_agent_messages", with(&a_session, json!({"conversation":id,"limit":8})));
        (inbox, mine)
    });
    let (inbox, mine) = serve(&mut window, &mut channel, &store, &ctx, read);
    assert_eq!(inbox["messages"][0]["body"], "Draft the invoice reply.");
    assert_eq!(mine["messages"][0]["body"], "Draft the invoice reply.");
    channel.stop();
    drop(store);
    assert!(second.join("agent-store-set-aside-1").join("PG_VERSION").is_file(), "the refused store is kept");
    std::fs::remove_dir_all(top).unwrap();
}
