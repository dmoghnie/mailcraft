//! The assistant's Agents view (fork issue 143, issue #236): a tab beside Chat (and Browser) in
//! the expanded assistant, reached from the conversations' switcher in the narrow pane, shown
//! only where AI is on. It lists MailCraft's agents, the Assistant first with every chat begun
//! by hand inside it, then an agent for each automation, and where there's an agents' store (the
//! desktop app answers File › Info's requests) the outside clients whose sessions it holds,
//! every page of them: filters by state with their counts, a search, a row for each agent, and
//! the one picked shown with what can be done to it. A chat is never listed as an agent.
//! The store here is the test's: its answers are handed back on the requests' channels.

use egui::accesskit::Role;
use mailcraft_engine::model::{AiAnswer, AiDone};

use super::*;
use crate::{DirectoryRequest, DirectoryRow, DirectoryView, StorageReply, StorageWork};

mod board;
mod editor;
mod list;
mod proposal;
mod triggers;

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
fn without_a_store_the_view_lists_the_assistant_and_an_agent_for_the_automation() {
    let (mut a, ctx) = ready_agents("agents-view-no-store");
    open_view(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Assistant") && has(&t, "Morning digest"), "{t:?}");
    assert!(!has(&t, "Sort the newsletters"), "a chat is inside its agent, never listed as one: {t:?}");
    assert!(has(&t, "Tell me what came in overnight"), "the automation's agent says what it's for: {t:?}");
    assert!(has(&t, "Agents"), "the pane's head says which view: {t:?}");
    // The filters by state, with their counts: both are idle.
    assert_eq!(first_named(&ctx, &mut a, "All, ").as_deref(), Some("All, 2"));
    assert_eq!(first_named(&ctx, &mut a, "Idle, ").as_deref(), Some("Idle, 2"));
    click_named(&ctx, &mut a, "Paused, 0");
    frame(&ctx, &mut a, vec![]);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "No agent matches") && !has(&t, "Morning digest"), "none is paused: {t:?}");
    click_named(&ctx, &mut a, "Clear search");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Morning digest"), "every agent again");
    assert!(a.take_local_directory_request().is_none(), "nothing asks a store that isn't there");
    // Chat comes back to the conversation; nothing of the view is in the module bar.
    let chat = named(&ctx, &mut a, size()).into_iter().filter(|n| n.role == Role::Tab && n.name() == Some("Chat")).find_map(|n| n.centre());
    click(&ctx, &mut a, chat.expect("the Chat tab"));
    frame(&ctx, &mut a, vec![]);
    assert!(!a.ui.assistant.agents_open);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Sorted."), "the chat again");
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.role == Role::Button && n.name() == Some("Agents")), "no module of its own");
}

/// The expanded assistant's Agents tab has no "Conversations" heading over its tabs: the board
/// lists the conversations inside their agents (issue #235). The Chat tab keeps its list.
#[test]
fn the_agents_tab_has_no_conversations_heading_over_it() {
    let (mut a, ctx) = ready_agents("agents-view-no-heading");
    a.run("assistant.send", json!({"text": "Find the invoices"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let heading =
        |ctx: &egui::Context, a: &mut MailApp| named(ctx, a, size()).iter().any(|n| n.role == Role::Button && n.name() == Some("Conversations"));
    assert!(heading(&ctx, &mut a), "the Chat tab's list of conversations");
    open_view(&ctx, &mut a);
    assert!(!heading(&ctx, &mut a), "none over the board");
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
    pick(&ctx, &mut a, "Morning digest, Idle");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Triggers") && has(&t, "Each day at 07:30") && has(&t, "Grants"), "its summary: {t:?}");
    assert!(!has(&t, "Assistant"), "in place of the list: {t:?}");
    click_named(&ctx, &mut a, "All agents");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Assistant"), "the list again");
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

/// An agent made for an automation is paused and resumed, and its trigger run now, from its
/// head: what can be done to it today is what an automation always could.
#[test]
fn an_agent_is_paused_resumed_and_run_now_from_its_head() {
    let (mut a, ctx) = ready_agents("agents-view-pause");
    open_view(&ctx, &mut a);
    let row = starting(&ctx, &mut a, "Morning digest, Idle");
    assert_eq!(row.len(), 1, "its box, named for a screen reader");
    assert_eq!(row[0].role, Role::Button);
    pick(&ctx, &mut a, "Morning digest, Idle");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Triggers") && has(&t, "Each day at 07:30") && has(&t, "Run now"), "its box expanded: {t:?}");
    assert!(has(&t, "A new conversation of Morning digest"), "it never ran: what's said next begins one: {t:?}");
    let paused = |a: &mut MailApp| a.session.agents().iter().any(|x| x.name == "Morning digest" && x.off);
    click_named(&ctx, &mut a, "Pause");
    frame(&ctx, &mut a, vec![]);
    assert!(paused(&mut a), "the agent paused, all its triggers at once");
    assert!(a.session.ai.assistant.automations().iter().all(|x| !x.off), "each trigger keeps its own switch");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Paused"), "{t:?}");
    click_named(&ctx, &mut a, "Resume");
    frame(&ctx, &mut a, vec![]);
    assert!(!paused(&mut a), "on again");
    // Run now, a menu of its triggers: the run's conversation is the one shown, in the chat's
    // own view.
    click_named(&ctx, &mut a, "Run now");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Morning digest");
    settle(&ctx, &mut a);
    let run = a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()?.chat.clone()).expect("it ran");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(run.as_str()), "its run shown beside its summary");
    assert!(a.ui.assistant.agents_open, "still the Agents tab");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Running (1)") && has(&t, "Working"), "{t:?}");
    // The Assistant has no trigger: nothing to run or pause.
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    pick(&ctx, &mut a, "Assistant, ");
    let names = named(&ctx, &mut a, size());
    assert!(!names.iter().any(|n| matches!(n.name(), Some("Pause" | "Resume" | "Run now" | "Edit agent"))), "the Assistant is built in");
}

/// In the narrow pane an agent picked shows its summary alone; a conversation picked there is
/// shown in its place, with the way back over it. Listing a conversation doesn't read it:
/// showing it does.
#[test]
fn the_narrow_pane_shows_a_conversation_in_the_summarys_place() {
    let (mut a, ctx) = ready_agents("agents-view-chat");
    // Another chat, answered while the pane shows a new one: unread.
    a.run("assistant.send", json!({"text": "Find the invoices"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    a.ui.assistant.select_chat(None);
    model_says(&mut a, &chat, "Found two.", None, &[]);
    press(&ctx, &mut a, Role::Button, "Agents");
    pick(&ctx, &mut a, "Assistant, Idle");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Conversations") && has(&t, "Earlier (2)") && has(&t, "Grants"), "its summary: {t:?}");
    assert!(!has(&t, "Found two."), "alone: no chat beside it: {t:?}");
    let unread = |a: &MailApp| a.session.ai.assistant.heads().find(|h| h.id == chat).is_some_and(|h| h.unread);
    assert!(unread(&a), "its summary doesn't read it");
    // Earlier ones are folded: unfolded, the conversation is picked.
    assert!(!has(&t, "Find the invoices"), "folded: {t:?}");
    click_named(&ctx, &mut a, "Earlier (2)");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Find the invoices");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Found two.") && has(&t, "Back to Assistant"), "the chat, in the summary's place: {t:?}");
    assert!(!has(&t, "Grants"), "{t:?}");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()));
    assert!(a.ui.assistant.agents_open, "still the Agents view");
    assert!(!unread(&a), "shown, it's read");
    click_named(&ctx, &mut a, "Back to Assistant");
    frame(&ctx, &mut a, vec![]);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Grants") && !has(&t, "Found two."), "its summary again: {t:?}");
}

/// A locked chat (gap 41: sealed with a key this computer's keychain hasn't) is the Assistant's:
/// listed among its conversations as locked, with no date, it says why and doesn't open.
#[test]
fn a_locked_chat_is_the_assistants_says_why_and_doesnt_open() {
    use mailcraft_engine::chat_seal::{self, ChatKey};
    let (mut a, ctx) = ready_agents_with("agents-view-locked", |a| {
        let store = a.session.store.clone().unwrap();
        let name = "assistant-c9.json";
        let sealed = chat_seal::seal_fresh(br#"{"title": "Sealed elsewhere"}"#, name, &ChatKey::random().unwrap()).unwrap();
        std::fs::write(store.root().join(name), sealed).unwrap();
    });
    open_view(&ctx, &mut a);
    assert!(starting(&ctx, &mut a, "Locked chat").is_empty(), "never a box of its own");
    pick(&ctx, &mut a, "Assistant, ");
    click_named(&ctx, &mut a, "Earlier (2)");
    frame(&ctx, &mut a, vec![]);
    let row = starting(&ctx, &mut a, "Locked chat");
    assert_eq!(row.len(), 1, "listed under the Assistant");
    assert!(row[0].description.as_deref().is_some_and(|d| d.contains("Locked")), "{:?}", row[0].description);
    click_named(&ctx, &mut a, "Locked chat");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(
        has(
            &t,
            "This chat is encrypted with a key this computer's keychain doesn't have. It opens only on the computer it was kept on. You can delete it."
        ),
        "{t:?}"
    );
    assert_ne!(a.ui.assistant.chat.as_deref(), Some("c9"), "not opened");
}

/// An outside client is listed by the name it gave, its sessions of the store inside it; a
/// kept script's session is a script's storage, not an agent, and isn't listed.
#[test]
fn an_outside_client_is_listed_with_its_sessions_details_and_one_is_ended() {
    let (mut a, ctx) = ready_agents("agents-view-store");
    // The desktop app looks for File › Info's requests: there's a store.
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    store_lists(&ctx, &mut a, vec![run(7, "Planner", "Agenda", now - 30, None), run(5, "script", "Tidy inbox", now - 3600, None)]);
    assert!(starting(&ctx, &mut a, "Tidy inbox").is_empty(), "a kept script's session isn't an agent");
    pick(&ctx, &mut a, "Planner, Working");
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
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Connected agent · Idle") && has(&t, "Sessions: 0 at work · 1 ended"), "its box, expanded, says it ended: {t:?}");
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
    for row in ["Planner, Working", "Archivist, Working", "Helper, Idle"] {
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
    assert_eq!(starting(&ctx, &mut a, "Helper, ").len(), 1);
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
        let (agents, running) = if lang == "de" { ("Agenten", "In Arbeit") } else { ("Agents", "Working") };
        let names: Vec<Named> = named(&ctx, &mut a, size());
        let role = if expanded { Role::Tab } else { Role::Button };
        assert!(
            names.iter().any(|n| n.role == role && n.name() == Some(agents)),
            "{lang}: {:?}",
            names.iter().filter_map(Named::name).collect::<Vec<_>>()
        );
        let pill = names.iter().find(|n| n.name() == Some(&format!("{running}, 1"))).expect("the working filter, named with its count");
        let within = |r: Option<egui::Rect>| r.is_some_and(|r| r.min.x >= 0.0 && r.max.x <= size().x);
        assert!(within(pill.rect), "{lang} expanded {expanded}: within the window");
        let row = names.iter().find(|n| n.name().is_some_and(|x| x.starts_with("Planner, "))).expect("the client's row");
        assert!(within(row.rect), "{lang} expanded {expanded}");
        let dot = if dark { crate::theme::Tokens::dark().ok } else { crate::theme::Tokens::light().ok };
        let out = sized_frame(&ctx, &mut a, size(), vec![]);
        let drawn_dot = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.fill == dot));
        assert!(drawn_dot, "{lang} dark {dark}: the working dot in the theme's own colour");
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

/// A chat whose change waits for the person's approval makes its agent need them, as the
/// switcher says of the chat: its row says what waits, and the Needs you filter counts it.
#[test]
fn an_agent_whose_chat_waits_for_an_approval_needs_you() {
    let (mut a, ctx) = ready_agents("agents-view-approval");
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(&mut a, &chat, "", None, &[("add_task", json!({"title": "Review the agenda"}))]);
    open_view(&ctx, &mut a);
    assert_eq!(starting(&ctx, &mut a, "Assistant, Needs you").len(), 1);
    assert!(starting(&ctx, &mut a, "Plan the review").is_empty(), "the chat itself is no agent");
    click_named(&ctx, &mut a, "Needs you, 1");
    frame(&ctx, &mut a, vec![]);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Assistant") && !has(&t, "Morning digest"), "those needing you alone: {t:?}");
    assert!(has(&t, "Decisions waiting: 1"), "{t:?}");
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
    assert_eq!(starting(&ctx, &mut a, "Assistant, Needs you").len(), 1);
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
    assert_eq!(starting(&ctx, &mut a, "Planner, Working").len(), 1);
    let request = json!({"session": 7, "credential": "00000000-0000-0000-0000-000000000001", "conversation": 2, "body": "Done", "requestId": "r1"});
    assert!(matches!(a.agent_request("agents.messageSend", &request), crate::AgentAnswer::Asking(_)), "asked");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(starting(&ctx, &mut a, "Planner, Needs you").len(), 1);
}

/// An agent whose run failed (it began, its chat's model failed) says why on its box and among
/// its triggers, and Run now runs it again.
#[test]
fn an_agent_whose_run_failed_says_why_and_runs_again() {
    let (mut a, ctx) = ready_agents("agents-view-failed-automation");
    a.run("automation.run", json!({"name": "Morning digest"}));
    let last = |a: &MailApp| a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()?.chat.clone());
    let chat = last(&a).expect("its run's chat");
    model_says(&mut a, &chat, "", Some("The model's server: HTTP 503"), &[]);
    assert!(a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()).is_some_and(|r| r.error.is_none()), "it began");
    open_view(&ctx, &mut a);
    let row = first_named(&ctx, &mut a, "Morning digest, Failed").expect("its box, failed");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(t.iter().any(|x| x.trim() == "The model's server: HTTP 503"), "why, on its box: {t:?}");
    assert!(has(&t, "Last: failed · "), "{t:?}");
    pick(&ctx, &mut a, &row);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Earlier (1)") && has(&t, "Last: failed · "), "its run among its earlier conversations, and how it went: {t:?}");
    click_named(&ctx, &mut a, "Run now");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Morning digest");
    frame(&ctx, &mut a, vec![]);
    let again = last(&a).expect("run again");
    assert_ne!(again, chat);
    assert!(a.session.ai.assistant.asking(&again).is_some(), "its model asked");
}

/// After MailCraft opens again, an agent whose run failed says why before it's picked: its
/// run's chat, not read yet, is read (left unread) for the reason.
#[test]
fn an_agent_whose_run_failed_says_why_after_mailcraft_opens_again() {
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
    assert!(first_named(&ctx, &mut a, "Morning digest, Failed").is_some(), "its box, failed");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(t.iter().any(|x| x.trim() == "The model's server: HTTP 503"), "why, on its box: {t:?}");
    assert_eq!(unread(&a), before, "left as it was, read or not");
}

/// Kept scripts' sessions of the agents' store aren't agents: none is listed, at work or not.
/// Sessions of one client are one agent, whatever their number.
#[test]
fn kept_scripts_sessions_arent_listed_and_a_clients_sessions_are_one_agent() {
    let (mut a, ctx) = ready_agents("agents-view-idle-script");
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    let sessions = vec![
        run(7, "script", "Sort receipts", now - 30, None),
        run(5, "script", "Tidy inbox", now - 3600, None),
        run(9, "Claude Code", "Review the board", now - 30, None),
        run(4, "Claude Code", "Yesterday's work", now - 86_400, Some(now - 80_000)),
        run(3, "Codex", "Notes", now - 7200, None),
    ];
    store_lists(&ctx, &mut a, sessions);
    assert!(starting(&ctx, &mut a, "Sort receipts").is_empty() && starting(&ctx, &mut a, "Tidy inbox").is_empty(), "no script is an agent");
    assert_eq!(first_named(&ctx, &mut a, "All, ").as_deref(), Some("All, 4"), "the Assistant, the automation's agent and two clients");
    let claude = starting(&ctx, &mut a, "Claude Code, Working");
    assert_eq!(claude.len(), 1, "one box for the client, whatever its sessions");
    let said = claude[0].description.clone().unwrap_or_default();
    assert!(said.contains("Connected agent") && said.contains("Sessions: 1 at work · 1 ended") && said.contains("Last active "), "{said}");
    assert_eq!(starting(&ctx, &mut a, "Codex, Idle").len(), 1);
    // Expanded, its sessions are listed, the newest at work shown; another is picked.
    pick(&ctx, &mut a, "Claude Code, Working");
    while let Some(r) = a.take_local_directory_request() {
        assert!(
            matches!(r.view, DirectoryView::Events(9) | DirectoryView::Channels(9) | DirectoryView::Held(9)),
            "the session at work's details: {:?}",
            r.view
        );
        r.reply.send(Ok(Vec::new())).ok().unwrap();
        a.ui.assistant.agents.store.poll();
    }
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Session 9 · Review the board · Working") && has(&t, "Session 4 · Yesterday's work · Ended"), "{t:?}");
    assert!(has(&t, "Claude Code (Session 9)"), "{t:?}");
    click_named(&ctx, &mut a, "Session 4 · Yesterday's work · Ended");
    settle(&ctx, &mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Claude Code (Session 4)"));
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.name() == Some("End session…")), "an ended one has nothing to end");
}

/// An agent whose newest chat failed says so, and why; the chat is among its earlier ones.
#[test]
fn an_agent_whose_newest_chat_failed_says_why() {
    let (mut a, ctx) = ready_agents("agents-view-failed-chat");
    a.run("assistant.send", json!({"text": "Check receipts"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(&mut a, &chat, "", Some("The model's server: HTTP 503"), &[]);
    a.ui.assistant.select_chat(None);
    open_view(&ctx, &mut a);
    assert_eq!(starting(&ctx, &mut a, "Assistant, Failed").len(), 1);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(t.iter().any(|x| x.trim() == "The model's server: HTTP 503"), "why, on its box: {t:?}");
    assert_eq!(first_named(&ctx, &mut a, "Failed, ").as_deref(), Some("Failed, 1"));
    pick(&ctx, &mut a, "Assistant, Failed");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "the newest, shown beside its summary");
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "The model's server: HTTP 503"));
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
    assert!(has(&t, "Morning digest") && !has(&t, "Your own chats"), "{t:?}");
    let names: Vec<String> = named(&ctx, &mut a, size()).iter().filter_map(|n| n.name().map(str::to_string)).collect();
    for pill in ["All, 1", "Idle, 1", "Failed, 0"] {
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
    pick(&ctx, &mut a, "Planner, Working");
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
    assert!(has(&t, "Connected agent · Working"), "the session as it was: {t:?}");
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
