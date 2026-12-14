//! The business hub's whole story on the sample mailbox and a real agents' store: MailCraft's AI
//! proposes a deal from a conversation and a task for it, the person approves each, the task is
//! one of MailCraft's own and linked to the deal, both reach the store, the deal is listed and
//! opens its conversation, and it is all there again after a restart and after a backup and its
//! restore; then it's changed by hand, and its conversation follows its message to another
//! folder, both kept by the store.
// This test's helpers treat a failed step as a failed assertion.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use mailcraft_engine::hub::{Deal, HubWrite, LinkKind, NotKept, Stage};
use mailcraft_engine::model::dates::Clock;
use mailcraft_engine::model::{AiAnswer, AiDone, AiToolCall, Event as MailEvent};
use mailcraft_engine::{Session, sample, store::Store};
use mailcraft_ui_egui::{MailApp, NullBackend, NullServices, StorageWork};
use serde_json::json;

const NOW: i64 = 1_791_979_200;
const STORYBOARD: &str = "Storyboard review on Thursday";
const WAIT: Duration = Duration::from_secs(60);

/// The sample mailbox in `dir`, as MailCraft opens it, with a model on this computer its mail
/// may go to.
fn sample_app(dir: &Path) -> MailApp {
    let store = Store::open(dir.join("mail")).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let mut app = MailApp::new(Session::open(Some(store), Clock::new(NOW, 0)), Box::new(NullBackend), Box::new(NullServices(NOW)));
    app.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    app.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    app
}

/// Frames go by until the store keeps everything the window has.
fn settle(store: &Events, app: &mut MailApp) {
    let end = Instant::now() + WAIT;
    store.follow(app);
    while !app.session.hub.settled() {
        assert!(Instant::now() < end, "the store didn't answer: {:?}", app.session.hub.error());
        std::thread::sleep(Duration::from_millis(20));
        store.follow(app);
    }
}

/// The model answers what chat `chat` waits on by calling `tool` with `input`, and the person
/// approves it: what's said of it.
fn proposed_and_approved(app: &mut MailApp, chat: &str, tool: &str, input: serde_json::Value) -> String {
    let id = app.session.ai.assistant.asking(chat).expect("the chat waits on its model");
    let call = AiToolCall { id: format!("call_{tool}"), name: tool.into(), input };
    let answer = AiAnswer { calls: vec![call], ..AiAnswer::default() };
    app.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    app.session.run("assistant.decide", &json!({"chat": chat, "approve": true})).unwrap();
    let runs = &app.session.ai.assistant.chat(chat).unwrap().runs;
    runs.last().unwrap().result.clone()
}

/// The open deals as the window lists them.
fn open_deals(app: &MailApp) -> Vec<Deal> {
    app.session.hub.deals().iter().filter(|d| d.stage.open()).cloned().collect()
}

/// A backup saved or restored through the store, as File › Info's agent storage does.
fn storage(store: &Events, work: StorageWork) {
    let (reply, answer) = std::sync::mpsc::channel();
    store.requests.as_ref().unwrap().send(Work::Storage(mailcraft_ui_egui::StorageRequest { work, reply })).unwrap();
    answer.recv_timeout(WAIT).unwrap().unwrap();
}

#[test]
fn a_deal_and_its_task_proposed_from_a_conversation_outlast_a_restart_and_a_restore() {
    let dir = std::env::temp_dir().join(format!("mailcraft-deals-story-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.as_path();
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let mut app = sample_app(root);
    let store = Events::start(root, egui::Context::default()).unwrap();
    settle(&store, &mut app);
    assert!(app.session.hub.available() && app.session.hub.deals().is_empty());

    // From the conversation, MailCraft's AI proposes the deal; approved, it's made.
    let story = app.session.list.iter().find(|m| m.subject == STORYBOARD).map(|m| m.key.to_id()).expect("in the Inbox");
    let chat =
        app.session.run("assistant.send", &json!({"text": "Make a deal of Zoe's storyboard mail, and a task to send the frames"})).unwrap()["chat"]
            .as_str()
            .unwrap()
            .to_string();
    let deal = json!({"title": "Storyboard revisions", "organisation": "Northwind Films", "stage": "proposal", "value": "4800",
        "currency": "EUR", "next_step": "2026-10-20", "conversation": story});
    let done = proposed_and_approved(&mut app, &chat, "add_deal", deal);
    assert!(done.contains("Done: added to the deals, as d"), "{done}");
    let named = done.trim_end_matches('.').rsplit(' ').next().unwrap().to_string();

    // The task for it is a task as the window adds one, linked to the deal.
    let task = json!({"title": "Send the revised frames", "due": "2026-10-19", "deal": named});
    let done = proposed_and_approved(&mut app, &chat, "add_task", task);
    assert!(done.ends_with(&format!("It's linked to the deal {named}.")), "{done}");
    let uid = app.session.tasks("Send the revised frames").first().map(|t| t.task.uid.clone()).expect("one of MailCraft's tasks");
    settle(&store, &mut app);

    let check = |app: &mut MailApp| {
        let open = open_deals(app);
        assert_eq!(open.len(), 1, "{open:?}");
        let d = &open[0];
        assert_eq!(
            (d.title.as_str(), d.stage, d.value.as_deref(), d.next_step.as_deref()),
            ("Storyboard revisions", Stage::Proposal, Some("4800"), Some("2026-10-20"))
        );
        let kinds: Vec<(LinkKind, &str)> = d.links.iter().map(|l| (l.kind, l.item.as_str())).collect();
        assert_eq!(kinds, [(LinkKind::Message, story.as_str()), (LinkKind::Task, uid.as_str())]);
        // Opened back to its conversation, and to its task.
        app.session.run("hub.open", &json!({"deal": d.uid, "link": 0})).unwrap();
        assert_eq!(app.session.reading.as_ref().map(|r| r.key.to_id()), Some(story.clone()));
        assert_eq!(app.session.run("hub.open", &json!({"deal": d.uid, "link": 1})).unwrap()["task"], uid.as_str());
        assert!(app.session.tasks("Send the revised frames").iter().any(|t| t.task.uid == uid), "the task is still a task");
    };
    check(&mut app);

    // Restarted: MailCraft and its store again, from their folders.
    drop(store);
    drop(app);
    let mut app = sample_app(root);
    let store = Events::start(root, egui::Context::default()).unwrap();
    settle(&store, &mut app);
    check(&mut app);

    // Backed up; won since; restored: as it was at the backup.
    let backup = root.join("agents.mailcraft-agents");
    storage(&store, StorageWork::Save(backup.clone()));
    let mut won = open_deals(&app)[0].clone();
    won.stage = Stage::Won;
    app.session.hub.write(HubWrite::Save { deal: won }).unwrap();
    settle(&store, &mut app);
    assert!(open_deals(&app).is_empty());
    // Restored as File › Info's agent storage does it: the window reads the deals again itself.
    app.restore_agent_store(backup);
    let end = Instant::now() + WAIT;
    store.follow(&mut app);
    while !(app.session.hub.settled() && !open_deals(&app).is_empty()) {
        assert!(Instant::now() < end, "the window never read the restored deals: {:?}", app.session.hub.deals());
        std::thread::sleep(Duration::from_millis(20));
        store.follow(&mut app);
    }
    check(&mut app);

    // Changed by hand, as its form saves it: kept by the store, and read back from it.
    let d = open_deals(&app)[0].clone();
    let saved = app.session.run("hub.save", &json!({"deal": d.uid, "organisation": "Northwind Pictures"})).unwrap();
    assert_eq!(saved["undo"], true);
    settle(&store, &mut app);
    app.session.hub.reload();
    settle(&store, &mut app);
    assert_eq!(open_deals(&app)[0].organisation, "Northwind Pictures");

    // Its conversation's message moved to Archive: the link follows it there, in the store too.
    app.session.run("list.select", &json!({"key": story})).unwrap();
    app.session.run("mail.move", &json!({"folder": "role:archive"})).unwrap();
    app.session.follow_deal_links();
    settle(&store, &mut app);
    app.session.hub.reload();
    settle(&store, &mut app);
    let link = open_deals(&app)[0].links[0].clone();
    assert_ne!(link.item, story, "followed");
    assert!(link.message_id.is_some(), "kept with its Message-ID");
    let opened = app.session.run("hub.open", &json!({"deal": d.uid, "link": 0})).unwrap();
    assert_eq!(opened["key"], link.item.as_str(), "{opened}");
    assert!(app.session.reading.as_ref().is_some_and(|r| r.key.to_id() == link.item), "the conversation opens where it is now");
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A batch the store refuses (a link to a deal it hasn't) is let go, with the store's deals read
/// again, so a change approved after it is still kept.
#[test]
fn a_batch_the_store_refuses_holds_back_nothing_after_it() {
    let dir = std::env::temp_dir().join(format!("mailcraft-deals-refused-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.as_path();
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    let store = Events::start(root, egui::Context::default()).unwrap();
    let hub = |writes: Vec<HubWrite>| {
        let (reply, answer) = std::sync::mpsc::channel();
        store.requests.as_ref().unwrap().send(Work::Hub(mailcraft_ui_egui::HubRequest { writes, reply })).unwrap();
        answer.recv_timeout(WAIT).unwrap()
    };
    let rebrand = Deal { uid: "deal-1".into(), title: "Rebrand".into(), ..Deal::default() };
    assert_eq!(hub(vec![HubWrite::Save { deal: rebrand.clone() }]).unwrap().len(), 1);
    let task = mailcraft_engine::hub::Link::task("sample", "task-1");
    let gone = HubWrite::Link { deal: "deal-gone".into(), link: task.clone() };
    match hub(vec![gone]) {
        Err(NotKept::Refused { deals, .. }) => assert_eq!(deals.iter().map(|d| d.uid.as_str()).collect::<Vec<_>>(), ["deal-1"]),
        other => panic!("not refused: {other:?}"),
    }
    let kept = hub(vec![HubWrite::Link { deal: "deal-1".into(), link: task.clone() }]).unwrap();
    assert_eq!(kept[0].links, [task]);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}
