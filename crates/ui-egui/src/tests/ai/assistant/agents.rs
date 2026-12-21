//! The assistant's Agents view (fork issue 143): a tab beside Chat (and Browser) in the expanded
//! assistant, reached from the conversations' switcher in the narrow pane, shown only where AI is
//! on. It lists the chats with MailCraft's AI, as the switcher says each stands, and its
//! automations, and where there's an agents' store (the desktop app answers File › Info's
//! requests) the store's sessions too, every page of them: filters by state with their counts,
//! a search, a row for each agent, and the details of the one picked with what can be done to it.
//! The store here is the test's: its answers are handed back on the requests' channels.

use egui::accesskit::Role;
use mailcraft_engine::model::{AiAnswer, AiDone};

use super::*;
use crate::{DirectoryRequest, DirectoryRow, DirectoryView, StorageReply, StorageWork};

mod board;

/// The sample app with a model on this computer, a chat answered and an automation kept, the
/// assistant's pane open.
fn ready_agents(name: &str) -> (MailApp, egui::Context) {
    ready_agents_with(name, |_| {})
}

/// [`ready_agents`], with `before` done to the app before any chat is begun.
fn ready_agents_with(name: &str, before: impl FnOnce(&mut MailApp)) -> (MailApp, egui::Context) {
    let (mut a, ctx) = ready(name);
    before(&mut a);
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.run("assistant.send", json!({"text": "Sort the newsletters"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    let q = a.session.ai.assistant.asking(&chat).expect("asked");
    let answer = AiAnswer { text: "Sorted.".into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: Some(answer), error: None } });
    a.run("automation.save", json!({"name": "Morning digest", "job": "Tell me what came in overnight", "when": {"kind": "daily", "at": "07:30"}}));
    a.run("assistant.pane", json!({"on": true}));
    settle(&ctx, &mut a);
    (a, ctx)
}

fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

fn size() -> egui::Vec2 {
    windows::layout::SIZE.with(std::cell::Cell::get)
}

/// The expanded assistant, its Agents tab clicked.
fn open_view(ctx: &egui::Context, a: &mut MailApp) {
    a.ui.assistant.expanded = true;
    settle(ctx, a);
    let tab = named(ctx, a, size()).into_iter().filter(|n| n.role == Role::Tab && n.name() == Some("Agents")).find_map(|n| n.centre());
    click(ctx, a, tab.expect("the Agents tab"));
    settle(ctx, a);
    assert!(a.ui.assistant.agents_open);
}

/// The names a screen reader is told of that start with `start`.
fn starting(ctx: &egui::Context, a: &mut MailApp, start: &str) -> Vec<Named> {
    named(ctx, a, size()).into_iter().filter(|n| n.name().is_some_and(|x| x.starts_with(start))).collect()
}

/// The name of the first thing a screen reader is told of that starts with `start`.
fn first_named(ctx: &egui::Context, a: &mut MailApp, start: &str) -> Option<String> {
    starting(ctx, a, start).first().and_then(|n| n.name().map(str::to_string))
}

/// A click on agent row `start` (its name, kind and state).
fn pick(ctx: &egui::Context, a: &mut MailApp, start: &str) {
    let row = starting(ctx, a, start);
    click(ctx, a, row.first().and_then(Named::centre).unwrap_or_else(|| panic!("no row {start}")));
    frame(ctx, a, vec![]);
}

/// A session of the test's store, as its list gives it.
fn run(id: i64, agent: &str, title: &str, at: i64, ended: Option<i64>) -> DirectoryRow {
    DirectoryRow::Run { id, title: title.into(), agent: agent.into(), at, started: at - 600, ended }
}

/// The store's next request, which must be a page of the view's list.
fn list_page(a: &mut MailApp) -> DirectoryRequest {
    let request = a.take_local_directory_request().expect("a page of the list asked for");
    assert_eq!(request.view, DirectoryView::Agents);
    request
}

/// The store's list answered with `rows` on its first page and nothing more on the next (the view
/// reads pages while one holds a session at work).
fn store_lists(ctx: &egui::Context, a: &mut MailApp, rows: Vec<DirectoryRow>) {
    let first = list_page(a);
    assert_eq!((first.before, first.end), (None, None));
    first.reply.send(Ok(rows)).ok().unwrap();
    settle(ctx, a);
    while let Some(next) = a.take_local_directory_request() {
        assert_eq!(next.view, DirectoryView::Agents, "only the list's next page");
        assert!(next.before.is_some());
        next.reply.send(Ok(Vec::new())).ok().unwrap();
        settle(ctx, a);
    }
}

#[test]
fn without_a_store_the_view_lists_the_chats_and_automations() {
    let (mut a, ctx) = ready_agents("agents-view-no-store");
    open_view(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Sort the newsletters") && has(&t, "Morning digest"), "{t:?}");
    assert!(has(&t, "Each day at 07:30"), "the automation says when it runs: {t:?}");
    assert!(has(&t, "Agents"), "the pane's head says which view: {t:?}");
    // The filters by state, with their counts: the chat answered is done, the automation idle.
    assert_eq!(first_named(&ctx, &mut a, "Done, ").as_deref(), Some("Done, 1"));
    click_named(&ctx, &mut a, "Idle, 1");
    frame(&ctx, &mut a, vec![]);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Morning digest") && !has(&t, "Sort the newsletters"), "the idle ones alone: {t:?}");
    assert!(a.take_local_directory_request().is_none(), "nothing asks a store that isn't there");
    // Chat comes back to the conversation; nothing of the view is in the module bar.
    let chat = named(&ctx, &mut a, size()).into_iter().filter(|n| n.role == Role::Tab && n.name() == Some("Chat")).find_map(|n| n.centre());
    click(&ctx, &mut a, chat.expect("the Chat tab"));
    frame(&ctx, &mut a, vec![]);
    assert!(!a.ui.assistant.agents_open);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Sorted."), "the chat again");
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.role == Role::Button && n.name() == Some("Agents")), "no module of its own");
}

/// Without a model (AI off) there's no Agents view: the assistant asks to set one up.
#[test]
fn without_ai_there_is_no_agents_view() {
    let (mut a, _) = app("agents-view-ai-off");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("assistant.pane", json!({"on": true}));
    a.ui.assistant.expanded = true;
    a.ui.assistant.agents_open = true;
    settle(&ctx, &mut a);
    assert!(!a.ui.assistant.agents_open);
    let names = named(&ctx, &mut a, size());
    assert!(!names.iter().any(|n| n.name() == Some("Agents")), "{:?}", names.iter().filter_map(Named::name).collect::<Vec<_>>());
    assert!(names.iter().any(|n| n.name() == Some("Set up AI")));
}

/// The narrow pane reaches the view from the conversations' switcher; an agent picked there shows
/// its details in place of the list, with the way back to it.
#[test]
fn the_narrow_pane_reaches_it_from_the_switcher() {
    let (mut a, ctx) = ready_agents("agents-view-narrow");
    assert!(!a.ui.assistant.expanded);
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.role == Role::Tab && n.name() == Some("Agents")), "no tabs in the narrow pane");
    press(&ctx, &mut a, Role::Button, "Agents");
    assert!(a.ui.assistant.agents_open);
    pick(&ctx, &mut a, "Morning digest, Automation, Idle, ");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Schedule") && has(&t, "Recent activity"), "its details: {t:?}");
    assert!(!has(&t, "Sort the newsletters"), "in place of the list: {t:?}");
    click_named(&ctx, &mut a, "All agents");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Sort the newsletters"), "the list again");
    // The switcher's button again: back to the chat.
    press(&ctx, &mut a, Role::Button, "Agents");
    assert!(!a.ui.assistant.agents_open, "toggled off");
}

/// A click on the control of `role` a screen reader names `name`.
fn press(ctx: &egui::Context, a: &mut MailApp, role: Role, name: &str) {
    let all = named(ctx, a, size());
    let at = all.iter().filter(|n| n.role == role && n.name() == Some(name)).find_map(Named::centre);
    click(ctx, a, at.unwrap_or_else(|| panic!("no {name}: {:?}", all.iter().filter_map(Named::name).collect::<Vec<_>>())));
    settle(ctx, a);
}

#[test]
fn an_automation_is_paused_and_resumed_from_its_details() {
    let (mut a, ctx) = ready_agents("agents-view-pause");
    open_view(&ctx, &mut a);
    let row = starting(&ctx, &mut a, "Morning digest, Automation, Idle, ");
    assert_eq!(row.len(), 1, "its row, named for a screen reader");
    assert_eq!(row[0].role, Role::Button);
    pick(&ctx, &mut a, "Morning digest, Automation, Idle, ");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Schedule") && has(&t, "Recent activity") && has(&t, "Open"), "its details: {t:?}");
    assert!(!has(&t, "Sort the newsletters"), "its box expanded, in place of the board: {t:?}");
    click_named(&ctx, &mut a, "Pause");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.ai.assistant.automations().iter().all(|x| x.off), "turned off");
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Paused"));
    click_named(&ctx, &mut a, "Resume");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.ai.assistant.automations().iter().all(|x| !x.off), "on again");
    // Never run, it opens the automations' settings.
    click_named(&ctx, &mut a, "Open");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.backstage.as_ref().is_some_and(|b| b.page == crate::backstage::Page::Ai(mailcraft_engine::AiSection::Automations)));
}

#[test]
fn a_chat_opens_in_the_chat_view_and_stays_unread_until_then() {
    let (mut a, ctx) = ready_agents("agents-view-chat");
    // Another chat, answered while the pane shows a new one: unread.
    a.run("assistant.send", json!({"text": "Find the invoices"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    a.ui.assistant.select_chat(None);
    model_says(&mut a, &chat, "Found two.", None, &[]);
    // The narrow pane's list: its details are the list's (on the board, a chat's box is its chat).
    press(&ctx, &mut a, Role::Button, "Agents");
    pick(&ctx, &mut a, "Find the invoices, Chat, Done, ");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Model") && has(&t, "Storage use"), "{t:?}");
    let unread = |a: &MailApp| a.session.ai.assistant.heads().find(|h| h.id == chat).is_some_and(|h| h.unread);
    assert!(unread(&a), "its details don't read it");
    click_named(&ctx, &mut a, "Open");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "the pane shows it");
    assert!(!a.ui.assistant.agents_open, "in the Chat view");
}

/// A locked chat (gap 41: sealed with a key this computer's keychain hasn't) is listed as
/// locked, with no date, says why, and doesn't open, as in the conversations' switcher.
#[test]
fn a_locked_chat_says_why_and_doesnt_open() {
    use mailcraft_engine::chat_seal::{self, ChatKey};
    let (mut a, ctx) = ready_agents_with("agents-view-locked", |a| {
        let store = a.session.store.clone().unwrap();
        let name = "assistant-c9.json";
        let sealed = chat_seal::seal_fresh(br#"{"title": "Sealed elsewhere"}"#, name, &ChatKey::random().unwrap()).unwrap();
        std::fs::write(store.root().join(name), sealed).unwrap();
    });
    open_view(&ctx, &mut a);
    assert_eq!(first_named(&ctx, &mut a, "Locked chat, ").as_deref(), Some("Locked chat, Chat, Idle, Locked"));
    pick(&ctx, &mut a, "Locked chat, ");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(
        has(
            &t,
            "This chat is encrypted with a key this computer's keychain doesn't have. It opens only on the computer it was kept on. You can delete it."
        ),
        "{t:?}"
    );
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.role == Role::Button && n.name() == Some("Open")), "no Open");
}

#[test]
fn the_stores_sessions_are_listed_with_their_details_and_one_is_ended() {
    let (mut a, ctx) = ready_agents("agents-view-store");
    // The desktop app looks for File › Info's requests: there's a store.
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    store_lists(&ctx, &mut a, vec![run(7, "Planner", "Agenda", now - 30, None), run(5, "script", "Tidy inbox", now - 3600, None)]);
    assert_eq!(starting(&ctx, &mut a, "Tidy inbox, Kept script, Idle, ").len(), 1);
    pick(&ctx, &mut a, "Planner, Connected agent, Running, ");
    // Its details, asked of the store: its activity, every page of its channels and the tasks it
    // holds, then its storage.
    let mut asked = Vec::new();
    while let Some(request) = a.take_local_directory_request() {
        let channel = |id, name: &str| DirectoryRow::Conversation { id, group: true, channel: Some(name.into()) };
        let rows = match (request.view, request.before) {
            (DirectoryView::Events(7), None) => vec![DirectoryRow::Event { id: 3, title: "task.claimed".into(), at: now - 30 }],
            (DirectoryView::Channels(7), None) => vec![channel(60, "ops")],
            (DirectoryView::Channels(7), Some(60)) => vec![channel(4, "archive")],
            (DirectoryView::Channels(7), Some(4)) => Vec::new(),
            (DirectoryView::Held(7), None) => vec![DirectoryRow::Task {
                id: 9,
                title: "Book the room".into(),
                offerer: 1,
                agent: "Lead".into(),
                for_session: None,
                for_conversation: None,
                claimer: Some(7),
                result: None,
            }],
            other => panic!("not this view's: {other:?}"),
        };
        asked.push((request.view, request.before));
        request.reply.send(Ok(rows)).ok().unwrap();
        // The next page of its channels is asked once this one came.
        a.ui.assistant.agents.store.poll();
    }
    assert_eq!(asked.len(), 5, "{asked:?}");
    let storage = a.take_local_storage_request().expect("its storage use asked");
    assert!(matches!(storage.work, StorageWork::Usage(7)));
    storage
        .reply
        .send(Ok(Some(StorageReply { run: 2048, agent: 4096, run_limit: 1 << 20, agent_limit: 1 << 21, tables: 0, kept: false })))
        .ok()
        .unwrap();
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    for what in [
        "Acts as",
        "Planner (Session 7)",
        "Model",
        "Not known",
        "Tasks held",
        "Book the room",
        "Channels",
        "ops",
        "archive",
        "Storage use",
        "task.claimed",
    ] {
        assert!(has(&t, what), "{what}: {t:?}");
    }
    // Ended, asked first in red; the list read again with it ended.
    click_named(&ctx, &mut a, "End session…");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "End session");
    frame(&ctx, &mut a, vec![]);
    let list = list_page(&mut a);
    assert_eq!((list.before, list.end), (None, Some(7)), "ended first, File › Info's way");
    list.reply.send(Ok(vec![run(7, "Planner", "Agenda", now, Some(now))])).ok().unwrap();
    while let Some(r) = a.take_local_directory_request() {
        r.reply.send(Ok(Vec::new())).ok().unwrap();
    }
    settle(&ctx, &mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Connected agent · Done"), "its box, expanded, says it ended");
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.name() == Some("End session…")), "nothing more to end");
    // Open: its page in File › Info.
    click_named(&ctx, &mut a, "Open");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.backstage.as_ref().is_some_and(|b| b.page == crate::backstage::Page::Info));
    assert_eq!(a.ui.agents.directory.selected.as_ref().map(|(id, _)| *id), Some(7));
    let page = a.take_local_directory_request().expect("its activity read for its page");
    assert_eq!(page.view, DirectoryView::Events(7));
}

/// Every page of the store's sessions at work is read, the next under the oldest at work the
/// last one gave, until one gives none: a session behind the first page is listed too.
#[test]
fn every_page_of_the_stores_sessions_is_read() {
    let (mut a, ctx) = ready_agents("agents-view-pages");
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    let first = list_page(&mut a);
    first.reply.send(Ok(vec![run(90, "Helper", "Errand", now, Some(now)), run(40, "Planner", "Agenda", now - 30, None)])).ok().unwrap();
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents.store.sessions == crate::panes::assistant::agents::store::Part::Loading, "shown once every page came");
    let second = list_page(&mut a);
    assert_eq!((second.before, second.end), (Some(40), None), "under the oldest at work");
    second.reply.send(Ok(vec![run(3, "Archivist", "Old work", now - 30, None)])).ok().unwrap();
    settle(&ctx, &mut a);
    let third = list_page(&mut a);
    assert_eq!(third.before, Some(3));
    third.reply.send(Ok(Vec::new())).ok().unwrap();
    settle(&ctx, &mut a);
    assert!(a.take_local_directory_request().is_none(), "the last page held none at work");
    for row in ["Planner, Connected agent, Running, ", "Archivist, Connected agent, Running, ", "Helper, Connected agent, Done, "] {
        assert_eq!(starting(&ctx, &mut a, row).len(), 1, "{row}");
    }
}

/// A request the store can't take yet comes back to the view and is asked again; File › Info's
/// come first.
#[test]
fn a_request_the_store_cant_take_is_asked_again() {
    let (mut a, ctx) = ready_agents("agents-view-later");
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let first = list_page(&mut a);
    a.local_directory_request_later(first);
    let again = list_page(&mut a);
    again.reply.send(Ok(vec![run(3, "Helper", "Notes", a.session.clock.now, None)])).ok().unwrap();
    settle(&ctx, &mut a);
    while let Some(r) = a.take_local_directory_request() {
        r.reply.send(Ok(Vec::new())).ok().unwrap();
        settle(&ctx, &mut a);
    }
    assert_eq!(starting(&ctx, &mut a, "Helper, Connected agent, ").len(), 1);
}

/// The view in each theme and in German, in the expanded assistant and the narrow pane:
/// everything named, nothing past the window's edge.
#[test]
fn the_view_reads_in_both_themes_and_in_german() {
    for (dark, lang, expanded) in [(false, "en", true), (true, "en", false), (false, "de", false), (true, "de", true)] {
        let (mut a, ctx) = ready_agents(&format!("agents-view-look-{lang}-{dark}-{expanded}"));
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        assert!(a.take_local_directory_request().is_none());
        a.ui.assistant.expanded = expanded;
        a.ui.assistant.agents_open = true;
        settle(&ctx, &mut a);
        let now = a.session.clock.now;
        store_lists(&ctx, &mut a, vec![run(7, "Planner", "Agenda", now, None)]);
        let (agents, running) = if lang == "de" { ("Agenten", "Läuft") } else { ("Agents", "Running") };
        let names: Vec<Named> = named(&ctx, &mut a, size());
        let role = if expanded { Role::Tab } else { Role::Button };
        assert!(
            names.iter().any(|n| n.role == role && n.name() == Some(agents)),
            "{lang}: {:?}",
            names.iter().filter_map(Named::name).collect::<Vec<_>>()
        );
        let pill = names.iter().find(|n| n.name() == Some(&format!("{running}, 1"))).expect("the running filter, named with its count");
        let within = |r: Option<egui::Rect>| r.is_some_and(|r| r.min.x >= 0.0 && r.max.x <= size().x);
        assert!(within(pill.rect), "{lang} expanded {expanded}: within the window");
        let row = names.iter().find(|n| n.name().is_some_and(|x| x.starts_with("Planner, "))).expect("the session's row");
        assert!(within(row.rect), "{lang} expanded {expanded}");
        let dot = if dark { crate::theme::Tokens::dark().ok } else { crate::theme::Tokens::light().ok };
        let out = sized_frame(&ctx, &mut a, size(), vec![]);
        let drawn_dot = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.fill == dot));
        assert!(drawn_dot, "{lang} dark {dark}: the running dot in the theme's own colour");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// The model answers what chat `chat` asked with `text`, or fails with `error`, calling `tools`.
fn model_says(a: &mut MailApp, chat: &str, text: &str, error: Option<&str>, tools: &[(&str, serde_json::Value)]) {
    let id = a.session.ai.assistant.asking(chat).expect("the chat waits on its model");
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| mailcraft_engine::model::AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let answer = error.is_none().then(|| AiAnswer { text: text.into(), calls, ..AiAnswer::default() });
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer, error: error.map(str::to_string) } });
}

/// A chat whose change waits for the person's approval needs them, as the switcher says: its row
/// says what waits, and the Needs you filter counts it.
#[test]
fn a_chat_waiting_for_an_approval_needs_you() {
    let (mut a, ctx) = ready_agents("agents-view-approval");
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(&mut a, &chat, "", None, &[("add_task", json!({"title": "Review the agenda"}))]);
    open_view(&ctx, &mut a);
    assert_eq!(starting(&ctx, &mut a, "Plan the review, Chat, Needs you, ").len(), 1);
    click_named(&ctx, &mut a, "Needs you, 1");
    frame(&ctx, &mut a, vec![]);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Plan the review") && !has(&t, "Morning digest"), "those needing you alone: {t:?}");
}

/// A kept script that handed the person a page to finish on waits on them, as the conversations'
/// switcher counts it (issue 121): Needs you, not Running.
#[test]
fn a_chat_whose_script_handed_over_a_page_needs_you() {
    let (mut a, ctx) = ready_agents("agents-view-handoff");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.run(
        "ai.saveProfile",
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "scripts": true}),
    );
    a.run("ai.allow", json!({"account": "sample", "reach": "off"}));
    a.run("script.save", json!({"name": "open_sample", "about": "Show the sample tab", "code": r#"browser(#{action:"request_handoff"})"#}));
    a.run("ai.scriptWeb", json!({"on": true}));
    a.run("ai.scriptBrowser", json!({"on": true, "endpoint": "cef"}));
    a.run("assistant.send", json!({"text": "Open the page"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(&mut a, &chat, "", None, &[("open_sample", json!({}))]);
    let request = a.session.take_jobs().into_iter().find_map(|job| match job {
        mailcraft_engine::model::Job::Ai { work: mailcraft_engine::model::AiWork::Browser { id, .. } } => Some(id),
        _ => None,
    });
    a.session.apply(MailEvent::Ai { done: AiDone::BrowserHandoff { id: request.expect("the page asked for") } });
    assert!(a.session.browser_handoff_chats().any(|c| c == chat));
    open_view(&ctx, &mut a);
    assert_eq!(starting(&ctx, &mut a, "Open the page, Chat, Needs you, ").len(), 1);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "The script is waiting for you to finish on this page."));
    assert_eq!(first_named(&ctx, &mut a, "Needs you, ").as_deref(), Some("Needs you, 1"));
}

/// A session of the store whose request waits in the asking window needs the person.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_store_session_asking_the_person_needs_you() {
    let (mut a, ctx) = ready_agents("agents-view-store-asks");
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    store_lists(&ctx, &mut a, vec![run(7, "Planner", "Agenda", now - 30, None)]);
    assert_eq!(starting(&ctx, &mut a, "Planner, Connected agent, Running, ").len(), 1);
    let request = json!({"session": 7, "credential": "00000000-0000-0000-0000-000000000001", "conversation": 2, "body": "Done", "requestId": "r1"});
    assert!(matches!(a.agent_request("agents.messageSend", &request), crate::AgentAnswer::Asking(_)), "asked");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(starting(&ctx, &mut a, "Planner, Connected agent, Needs you, ").len(), 1);
}

/// A failed automation (its run began, its chat's model failed) says why on its row and in its
/// activity, and Try again runs it again.
#[test]
fn a_failed_automation_says_why_and_is_tried_again() {
    let (mut a, ctx) = ready_agents("agents-view-failed-automation");
    a.run("automation.run", json!({"name": "Morning digest"}));
    let last = |a: &MailApp| a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()?.chat.clone());
    let chat = last(&a).expect("its run's chat");
    model_says(&mut a, &chat, "", Some("The model's server: HTTP 503"), &[]);
    assert!(a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()).is_some_and(|r| r.error.is_none()), "it began");
    open_view(&ctx, &mut a);
    let row = first_named(&ctx, &mut a, "Morning digest, Automation, Failed, ").expect("its row, failed");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(t.iter().any(|x| x.trim() == "The model's server: HTTP 503"), "why, on its row: {t:?}");
    pick(&ctx, &mut a, &row);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Failed: The model's server: HTTP 503") && !has(&t, "Ran"), "its activity: {t:?}");
    click_named(&ctx, &mut a, "Try again");
    frame(&ctx, &mut a, vec![]);
    let again = last(&a).expect("run again");
    assert_ne!(again, chat);
    assert!(a.session.ai.assistant.asking(&again).is_some(), "its model asked");
}

/// After MailCraft opens again, a failed automation's row says why before it's picked: its
/// chat, not read yet, is read (left unread) for the reason.
#[test]
fn a_failed_automation_says_why_after_mailcraft_opens_again() {
    let (mut a, ctx) = ready_agents("agents-view-failed-reopened");
    a.run("automation.run", json!({"name": "Morning digest"}));
    let last = |a: &MailApp| a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()?.chat.clone());
    let chat = last(&a).expect("its run's chat");
    model_says(&mut a, &chat, "", Some("The model's server: HTTP 503"), &[]);
    // The window tells of the run's end, as it would before MailCraft closes.
    settle(&ctx, &mut a);
    let store = a.session.store.clone().expect("a store");
    store.flush_docs();
    // The app keeps its settings itself, and hands them to the session it opens.
    let prefs = a.session.prefs.clone();
    let mut reopened = Session::open(Some(store), Clock::new(NOW, 0));
    reopened.prefs = prefs;
    a = MailApp::new(reopened, Box::new(NullBackend), Box::new(NullServices(NOW)));
    a.run("assistant.pane", json!({"on": true}));
    settle(&ctx, &mut a);
    assert!(a.session.ai.assistant.chat(&chat).is_none(), "its chat not read yet");
    let unread = |a: &MailApp| a.session.ai.assistant.heads().find(|h| h.id == chat).map(|h| h.unread);
    let before = unread(&a);
    open_view(&ctx, &mut a);
    assert!(first_named(&ctx, &mut a, "Morning digest, Automation, Failed, ").is_some(), "its row, failed");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(t.iter().any(|x| x.trim() == "The model's server: HTTP 503"), "why, on its row: {t:?}");
    assert_eq!(unread(&a), before, "left as it was, read or not");
}

/// A kept script's session says it's working in agent storage only while it runs: idle, its row
/// says nothing under its name.
#[test]
fn an_idle_kept_script_doesnt_say_its_working() {
    let (mut a, ctx) = ready_agents("agents-view-idle-script");
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    store_lists(&ctx, &mut a, vec![run(7, "script", "Sort receipts", now - 30, None), run(5, "script", "Tidy inbox", now - 3600, None)]);
    assert_eq!(starting(&ctx, &mut a, "Sort receipts, Kept script, Running, ").len(), 1);
    assert_eq!(starting(&ctx, &mut a, "Tidy inbox, Kept script, Idle, ").len(), 1);
    let t = drawn_strings(&ctx, &mut a, size());
    assert_eq!(t.iter().filter(|x| x.trim() == "Working in agent storage").count(), 1, "the running one alone: {t:?}");
}

/// A chat whose model failed is listed as failed, saying why, and Try again asks its model again.
#[test]
fn a_failed_chat_is_asked_again() {
    let (mut a, ctx) = ready_agents("agents-view-failed-chat");
    a.run("assistant.send", json!({"text": "Check receipts"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(&mut a, &chat, "", Some("The model's server: HTTP 503"), &[]);
    open_view(&ctx, &mut a);
    pick(&ctx, &mut a, "Check receipts, Chat, Failed, ");
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "The model's server: HTTP 503"));
    assert!(a.session.ai.assistant.asking(&chat).is_none());
    click_named(&ctx, &mut a, "Try again");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.ai.assistant.asking(&chat).is_some(), "asked again");
}

/// The view's box searches the agents: the list and the filters' counts are of those found.
#[test]
fn the_search_box_narrows_the_list_and_the_counts() {
    let (mut a, ctx) = ready_agents("agents-view-search");
    open_view(&ctx, &mut a);
    assert_eq!(first_named(&ctx, &mut a, "All, ").as_deref(), Some("All, 2"));
    click_named(&ctx, &mut a, "Search agents");
    frame(&ctx, &mut a, vec![Event::Text("digest".into())]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.assistant.agents.query, "digest", "typed in the view's box");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Morning digest") && !has(&t, "Sort the newsletters"), "{t:?}");
    let names: Vec<String> = named(&ctx, &mut a, size()).iter().filter_map(|n| n.name().map(str::to_string)).collect();
    for pill in ["All, 1", "Idle, 1", "Done, 0"] {
        assert!(names.iter().any(|n| n == pill), "{pill}: {names:?}");
    }
}

/// An end the store refuses leaves the list as it was and says so under the session's actions;
/// the list is read again without the end.
#[test]
fn an_end_the_store_refuses_is_said_and_the_list_stays() {
    let (mut a, ctx) = ready_agents("agents-view-end-refused");
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    store_lists(&ctx, &mut a, vec![run(7, "Planner", "Agenda", now - 30, None)]);
    pick(&ctx, &mut a, "Planner, Connected agent, Running, ");
    while let Some(r) = a.take_local_directory_request() {
        r.reply.send(Ok(Vec::new())).ok().unwrap();
    }
    click_named(&ctx, &mut a, "End session…");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "End session");
    frame(&ctx, &mut a, vec![]);
    let list = list_page(&mut a);
    assert_eq!(list.end, Some(7));
    list.reply.send(Err("The session can't be ended".into())).ok().unwrap();
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "The session couldn't be ended") && !has(&t, "Agent storage couldn't be read"), "{t:?}");
    assert!(has(&t, "Connected agent · Running"), "the session as it was: {t:?}");
    let mut again = None;
    while let Some(r) = a.take_local_directory_request() {
        if r.view == DirectoryView::Agents && r.before.is_none() {
            again = Some(r.end);
            r.reply.send(Ok(vec![run(7, "Planner", "Agenda", now - 30, None)])).ok().unwrap();
        } else {
            r.reply.send(Ok(Vec::new())).ok().unwrap();
        }
        settle(&ctx, &mut a);
    }
    assert_eq!(again, Some(None), "read again, without the end");
}
