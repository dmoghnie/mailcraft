//! The Agents tab as a board (issues #217, #236): in the expanded assistant one box for each
//! agent, side by side, the Assistant first with every chat begun by hand inside it, each saying
//! what it's for, its state, its conversations counted, the decisions waiting, what it's doing,
//! its model and what it cost today, and what it's granted. A chat is never a box. A box
//! expands in place to the agent's summary and its conversations, the chat of the one picked
//! beside them, and collapses back with Collapse or Esc, the keyboard back on it and the board
//! scrolled where it was; arrow keys go from box to box, and nothing takes the keyboard by
//! itself. The narrow pane keeps the list.

use egui::accesskit::Role;

use super::*;
use crate::panes::assistant::agents::{Key, box_id};

/// The boxes on the board a screen reader is told of (buttons named by an agent's name and
/// state, and described by the rest: its model and whose mail it reads after its conversations,
/// counted, where the list's row ends with those), in reading order (line by line, from the
/// start of each).
fn boxes(ctx: &egui::Context, a: &mut MailApp) -> Vec<Named> {
    let a_box = |n: &Named| {
        let ends_counted = |d: &str| d.rsplit(", ").next().is_some_and(|last| last.contains(" running · "));
        let lines = n.description.as_deref().is_some_and(|d| d.contains(", ") && !ends_counted(d));
        n.role == Role::Button && lines && n.rect.is_some() && n.name().is_some_and(|x| x.contains(", "))
    };
    let mut found: Vec<Named> = named(ctx, a, size()).into_iter().filter(a_box).collect();
    found.sort_by(|x, y| {
        let (x, y) = (x.rect.unwrap_or(egui::Rect::NOTHING), y.rect.unwrap_or(egui::Rect::NOTHING));
        x.top().total_cmp(&y.top()).then(x.left().total_cmp(&y.left()))
    });
    found
}

/// The box whose name starts with `start`.
fn box_named(ctx: &egui::Context, a: &mut MailApp, start: &str) -> Named {
    let all = boxes(ctx, a);
    let names: Vec<String> = all.iter().filter_map(|n| n.name().map(str::to_string)).collect();
    all.into_iter().find(|n| n.name().is_some_and(|x| x.starts_with(start))).unwrap_or_else(|| panic!("no box {start}: {names:?}"))
}

/// What a screen reader is told of a box beyond its name.
fn said(n: &Named) -> String {
    n.description.clone().unwrap_or_default()
}

/// The key of the agent called `name`.
fn agent_key(a: &mut MailApp, name: &str) -> Key {
    let id = a.session.agents().into_iter().find(|x| x.name == name).map(|x| x.id).unwrap_or_else(|| panic!("no agent {name}"));
    Key::Agent(id)
}

/// What has the keyboard.
fn focused(ctx: &egui::Context) -> Option<egui::Id> {
    ctx.memory(|m| m.focused())
}

/// The keyboard put on box `key`, as Tab or a screen reader would.
fn focus_on(ctx: &egui::Context, a: &mut MailApp, key: &Key) {
    ctx.memory_mut(|m| m.request_focus(box_id(key)));
    settle(ctx, a);
    assert_eq!(focused(ctx), Some(box_id(key)), "the keyboard on it");
}

/// A key pressed, and the frames after it.
fn pressing(ctx: &egui::Context, a: &mut MailApp, k: egui::Key) {
    frame(ctx, a, vec![key(k, Modifiers::NONE)]);
    settle(ctx, a);
}

/// A chat begun with `text` whose model proposes a task: it waits for the person.
fn waiting_chat(a: &mut MailApp, text: &str) -> String {
    a.run("assistant.send", json!({"text": text}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(a, &chat, "", None, &[("add_task", json!({"title": "Review the agenda"}))]);
    a.ui.assistant.select_chat(None);
    chat
}

/// A chat begun with `text` whose model hasn't answered yet: at work.
fn working_chat(a: &mut MailApp, text: &str) -> String {
    a.run("assistant.send", json!({"text": text}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    a.ui.assistant.select_chat(None);
    chat
}

/// `n` chats a MailCraft before agents kept, each answered, written before any chat is read.
fn old_chats(a: &mut MailApp, n: usize) {
    let store = a.session.store.clone().unwrap();
    let now = a.session.clock.now;
    for i in 1..=n {
        let at = now - 86_400 - i64::try_from(i).unwrap();
        let chat = json!({"id": format!("c{i}"), "title": format!("Old chat {i}"), "created": at, "updated": at,
            "turns": [{"role": "user", "text": format!("Question {i}"), "at": at}, {"role": "assistant", "text": "Answered.", "at": at}]});
        std::fs::write(store.root().join(format!("assistant-c{i}.json")), chat.to_string()).unwrap();
    }
}

/// The owner's bug (issue #236): with 50 chats kept, the board showed a box for each. It shows
/// one box for each agent: the Assistant, which the 50 chats and the one begun since are
/// conversations of, and one for each of three automations; no chat is a box.
#[test]
fn fifty_chats_are_one_box_the_assistants_and_each_automation_has_its_own() {
    let (mut a, ctx) = ready_agents_with("agents-board-fifty", |a| old_chats(a, 50));
    a.run("automation.save", json!({"name": "Invoices", "job": "File each invoice", "when": {"kind": "arrives", "query": "subject:invoice"}}));
    a.run(
        "automation.save",
        json!({"name": "Weekly tidy", "job": "Archive what's done", "when": {"kind": "daily", "at": "10:00", "days": [0]}, "off": true}),
    );
    open_view(&ctx, &mut a);
    let all = boxes(&ctx, &mut a);
    let names: Vec<String> = all.iter().filter_map(|n| n.name().map(str::to_string)).collect();
    assert_eq!(all.len(), 4, "the Assistant and three agents, not a box for each chat: {names:?}");
    assert_eq!(names[0], "Assistant, Idle", "the Assistant first");
    assert!(said(&all[0]).contains("0 running · 0 waiting · 51 done"), "its chats, counted in it: {}", said(&all[0]));
    for name in ["Morning digest, Idle", "Invoices, Idle", "Weekly tidy, Paused"] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    assert!(!names.iter().any(|n| n.contains("chat") || n.contains("Sort the newsletters")), "no chat is a box: {names:?}");
    assert_eq!(first_named(&ctx, &mut a, "All, ").as_deref(), Some("All, 4"), "the filters count boxes");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(!has(&t, "Old chat 7") && !has(&t, "Sort the newsletters"), "no chat's name on the board: {t:?}");
    // Not one of the old chats' files was written to show it.
    assert!(a.session.ai.assistant.heads().filter(|h| h.title.starts_with("Old chat")).all(|h| h.agent.is_none()));
}

/// The expanded assistant shows the board, boxes side by side and described; the narrow pane
/// the list, a row under another and its instances counted.
#[test]
fn the_board_is_shown_when_wide_and_the_list_when_narrow() {
    let (mut a, ctx) = ready_agents("agents-board-wide");
    open_view(&ctx, &mut a);
    let digest = box_named(&ctx, &mut a, "Morning digest, Idle");
    let assistant = box_named(&ctx, &mut a, "Assistant, Idle");
    let (d, c) = (digest.rect.expect("on screen"), assistant.rect.expect("on screen"));
    assert_eq!(d.top(), c.top(), "side by side: {d:?} {c:?}");
    assert!(c.left() < d.left(), "the Assistant first");
    assert!(said(&digest).contains("Next run "), "{}", said(&digest));
    // The narrow pane: the list.
    a.ui.assistant.expanded = false;
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents_open);
    assert!(boxes(&ctx, &mut a).is_empty(), "no boxes");
    let rows: Vec<Named> = ["Assistant, Idle", "Morning digest, Idle"]
        .iter()
        .map(|start| starting(&ctx, &mut a, start).into_iter().next().unwrap_or_else(|| panic!("no row {start}")))
        .collect();
    let (one, two) = (rows[0].rect.expect("on screen"), rows[1].rect.expect("on screen"));
    assert!(one.top() < two.top() && one.left() == two.left(), "one under the other: {one:?} {two:?}");
    assert_eq!(
        rows[0].description.as_deref(),
        Some("Your own chats, 0 running · 0 waiting · 1 done"),
        "what it's for, and its conversations, counted"
    );
}

/// A row of the list tells a screen reader what it paints under the agent's name: what the
/// agent asks (its decision's next step), then its conversations. It told only the counts.
#[test]
fn a_rows_description_says_what_the_agent_asks() {
    let (mut a, ctx) = ready_agents("agents-list-described");
    waiting_chat(&mut a, "Plan the review");
    open_view(&ctx, &mut a);
    a.ui.assistant.expanded = false;
    settle(&ctx, &mut a);
    let row = starting(&ctx, &mut a, "Assistant, Needs you").into_iter().next().expect("its row");
    let said = row.description.unwrap_or_default();
    assert!(said.contains("Review the agenda") && said.contains("1 waiting"), "{said}");
    assert!(said.find("Review the agenda") < said.find("1 waiting"), "what it asks first: {said}");
}

/// A box's lines (design 6.1): what it's for; the decisions waiting; its conversations counted;
/// what it's doing, in the chat's words and never a tool's raw name; its next run and how its
/// last went; its model named once with where it runs, and what it cost today where the model
/// has prices; and what it's granted, in short.
#[test]
fn a_box_says_what_its_agent_is_for_and_how_it_stands() {
    let (mut a, ctx) = ready_agents_with("agents-board-lines", |a| {
        let id = a.session.prefs.ai.profiles[0].id.clone();
        let priced = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small",
            "prices": {"read": 2_000_000, "written": 10_000_000}});
        a.run("ai.saveProfile", priced);
    });
    // A chat whose answer was counted: it cost 300 × 2 + 100 × 10 millionths.
    a.run("assistant.send", json!({"text": "Plan the week"}));
    let planned = a.ui.assistant.chat.clone().expect("the chat begun");
    let q = a.session.ai.assistant.asking(&planned).expect("asked");
    let answer = AiAnswer { text: "Planned.".into(), input_tokens: Some(300), output_tokens: Some(100), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: Some(answer), error: None } });
    a.ui.assistant.select_chat(None);
    open_view(&ctx, &mut a);
    let assistant = box_named(&ctx, &mut a, "Assistant, Idle");
    let lines = said(&assistant);
    assert!(lines.starts_with("Your own chats, 0 running · 0 waiting · 2 done, "), "what it's for, then its conversations: {lines}");
    // Both its chats' replies today, summed: the one counted cost 300 × 2 + 100 × 10 millionths.
    let both = a.session.ai_cost_today_by_chat().values().sum::<u64>();
    assert!(both > 1600 && a.session.ai_cost_today_by_chat().get(planned.as_str()) == Some(&1600), "{both}");
    let cost = format!("Local · local · Cost today: {}", crate::i18n::money(both));
    assert!(lines.contains(&cost), "its model once, where it runs, what its chats cost: {lines}");
    assert!(!lines.contains(&mailcraft_engine::money_said(both)), "written as money, never as the count kept: {lines}");
    assert!(!lines.contains("small") && !lines.contains("localhost"), "not the model's id nor its server beside its name: {lines}");
    assert!(lines.contains(", Mail: "), "what it's granted, in short: {lines}");
    assert!(!lines.contains("Next run") && !lines.contains("Last"), "it has no trigger: {lines}");
    // An automation's agent: what its trigger does, when it runs next, and no cost it didn't have.
    let digest = said(&box_named(&ctx, &mut a, "Morning digest, Idle"));
    assert!(digest.starts_with("Tell me what came in overnight, 0 running · 0 waiting · 0 done, Next run "), "{digest}");
    assert!(digest.contains("Local · local") && !digest.contains("Cost today"), "{digest}");
    // It runs: while it works its box says what it's doing in the chat's own words.
    a.run("automation.run", json!({"name": "Morning digest"}));
    let run = a.session.ai.assistant.automations().first().and_then(|x| x.last.as_ref()?.chat.clone()).expect("its run");
    model_says(&mut a, &run, "", None, &[("find_messages", json!({"query": "is:unread", "folder": "inbox"}))]);
    settle(&ctx, &mut a);
    let working = said(&box_named(&ctx, &mut a, "Morning digest, Working"));
    assert!(working.contains("1 running · 0 waiting · 0 done"), "{working}");
    assert!(working.contains("Searched the mail"), "what it's doing, in words: {working}");
    assert!(!working.contains("find_messages"), "never a tool's raw name: {working}");
    assert!(!working.contains("Next run"), "what it's doing says where it is: {working}");
    // It proposes a change: the decision waits on its box, and its last run says so once it's idle.
    model_says(&mut a, &run, "", None, &[("add_task", json!({"title": "Answer Zoe"}))]);
    settle(&ctx, &mut a);
    let waits = said(&box_named(&ctx, &mut a, "Morning digest, Needs you"));
    assert!(waits.contains("Decisions waiting: 1, 0 running · 1 waiting · 0 done"), "{waits}");
    assert!(waits.contains("Last: changes proposed (1) · "), "{waits}");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Decisions waiting: 1") && has(&t, "Needs you"), "drawn in its box: {t:?}");
}

/// The Assistant is first whatever it's doing; then the other agents, those waiting for the
/// person first, then those at work, then the idle, then the paused.
#[test]
fn the_boxes_are_ordered_the_assistant_then_waiting_working_idle_paused() {
    let (mut a, ctx) = ready_agents("agents-board-order");
    a.run("automation.save", json!({"name": "Invoices", "job": "File each invoice", "when": {"kind": "arrives"}}));
    a.run("automation.save", json!({"name": "Receipts", "job": "File each receipt", "when": {"kind": "arrives"}}));
    a.run("automation.save", json!({"name": "Weekly tidy", "job": "Archive what's done", "when": {"kind": "daily", "at": "10:00"}, "off": true}));
    // One at work, one that proposed a change.
    a.run("automation.run", json!({"name": "Receipts"}));
    a.run("automation.run", json!({"name": "Invoices"}));
    let run =
        a.session.ai.assistant.automations().iter().find(|x| x.name == "Invoices").and_then(|x| x.last.as_ref()?.chat.clone()).expect("its run");
    model_says(&mut a, &run, "", None, &[("add_task", json!({"title": "Pay the print shop"}))]);
    open_view(&ctx, &mut a);
    let order: Vec<String> = boxes(&ctx, &mut a).iter().filter_map(|n| n.name().map(str::to_string)).collect();
    assert_eq!(order, ["Assistant, Idle", "Invoices, Needs you", "Receipts, Working", "Morning digest, Idle", "Weekly tidy, Paused"]);
}

/// A click expands a box in place of the board: the agent's summary at the start (what needs
/// the person, its conversations by how each stands, what it's granted) and the chat of the
/// conversation that needs the person beside it, where its decision is answered from its card;
/// Collapse puts the board back, the keyboard on that box.
#[test]
fn a_box_expands_to_its_summary_and_its_chat_side_by_side_and_collapses_back() {
    let (mut a, ctx) = ready_agents("agents-board-expand");
    let chat = waiting_chat(&mut a, "Plan the review");
    open_view(&ctx, &mut a);
    let assistant = agent_key(&mut a, "Assistant");
    let at = box_named(&ctx, &mut a, "Assistant, Needs you").centre().expect("on screen");
    click(&ctx, &mut a, at);
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.agents.board.open, Some(assistant.clone()));
    assert!(a.ui.assistant.agents_open, "still the Agents tab");
    let t = drawn_strings(&ctx, &mut a, size());
    for what in
        ["Collapse", "Your own chats", "Needs you (1)", "Conversations", "New chat", "Running (0)", "Waiting for you (1)", "Earlier (1)", "Grants"]
    {
        assert!(has(&t, what), "{what}: {t:?}");
    }
    assert!(!has(&t, "Morning digest"), "filling the board: {t:?}");
    assert!(!has(&t, "Triggers"), "the Assistant has none: {t:?}");
    // Two columns: its summary at the start, the chat that needs the person beside it.
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "the one that needs you is the one shown");
    let names = named(&ctx, &mut a, size());
    let left_of = |name: &str| names.iter().find(|n| n.name() == Some(name)).and_then(|n| n.rect).unwrap_or_else(|| panic!("no {name}")).left();
    assert!(left_of("Waiting for you (1)") < left_of("Approve"), "the summary before the chat");
    let (summary, card) =
        (names.iter().find(|n| n.name() == Some("Waiting for you (1)")).unwrap(), names.iter().find(|n| n.name() == Some("Approve")).unwrap());
    assert!(summary.rect.unwrap().right() <= card.rect.unwrap().left(), "side by side, not one over the other");
    click_named(&ctx, &mut a, "Approve");
    settle(&ctx, &mut a);
    let proposed = a.session.ai.assistant.chat(&chat).is_some_and(|c| c.runs.iter().any(|r| r.state == mailcraft_engine::RunState::Proposed));
    assert!(!proposed, "answered from its card");
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.agents.board.open, None);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Morning digest"), "the board again");
    assert_eq!(focused(&ctx), Some(box_id(&assistant)), "the keyboard back on its box");
}

/// Earlier conversations are folded under their count (issue #235): unfolded by the arrow at
/// their heading's start, each is a row, and the one picked is shown beside the summary. The
/// conversation shown doesn't change by itself after that.
#[test]
fn earlier_conversations_are_folded_with_their_count() {
    let (mut a, ctx) = ready_agents_with("agents-board-earlier", |a| old_chats(a, 14));
    open_view(&ctx, &mut a);
    pick(&ctx, &mut a, "Assistant, Idle");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Earlier (15)"), "folded, its count shown: {t:?}");
    assert!(!has(&t, "Old chat 7"), "none of them listed: {t:?}");
    assert!(has(&t, "Sorted."), "the newest is the one shown: {t:?}");
    let fold = starting(&ctx, &mut a, "Earlier (15)");
    assert_eq!(fold.len(), 1, "its heading, a button");
    assert_eq!(fold[0].role, Role::Button);
    click_named(&ctx, &mut a, "Earlier (15)");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Old chat 7") && has(&t, "Sort the newsletters"), "each a row: {t:?}");
    click_named(&ctx, &mut a, "Old chat 7");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some("c7"));
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Question 7"), "its chat, beside the summary");
    // Something else comes to need the person: the conversation shown stays the one picked.
    waiting_chat(&mut a, "Plan the review");
    a.ui.assistant.select_chat(Some("c7".into()));
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some("c7"), "nothing changes what's shown by itself");
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Waiting for you (1)"));
}

/// Narrower than two columns, the box expanded shows its summary alone; a conversation picked is
/// shown in its place, with the way back over it.
#[test]
fn without_room_for_two_columns_the_summary_is_shown_alone() {
    let _dressed = windows::layout::Dressed::new(egui::vec2(660.0, 700.0), "");
    let (mut a, ctx) = ready_agents("agents-board-narrow-box");
    waiting_chat(&mut a, "Plan the review");
    open_view(&ctx, &mut a);
    assert!(!boxes(&ctx, &mut a).is_empty(), "still the board: room for two boxes");
    pick(&ctx, &mut a, "Assistant, Needs you");
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Waiting for you (1)") && has(&t, "Grants"), "its summary: {t:?}");
    assert!(!named(&ctx, &mut a, size()).iter().any(|n| n.name() == Some("Approve")), "alone: no chat beside it");
    // The banner over the view names the chat too, and its title opens the chat in its own
    // view: the summary's row is the one under it.
    let rows = named(&ctx, &mut a, size()).into_iter().filter(|n| n.name() == Some("Plan the review") && !n.disabled);
    let row = rows.filter_map(|n| n.centre()).max_by(|x, y| x.y.total_cmp(&y.y)).expect("the conversation's row");
    click(&ctx, &mut a, row);
    settle(&ctx, &mut a);
    let names = named(&ctx, &mut a, size());
    assert!(names.iter().any(|n| n.name() == Some("Approve")), "the chat, in the summary's place");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Back to Assistant") && !has(&t, "Grants"), "{t:?}");
    click_named(&ctx, &mut a, "Back to Assistant");
    settle(&ctx, &mut a);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Grants"), "its summary again");
}

/// Outside clients are boxes after MailCraft's own agents, one for each client's name whatever
/// its sessions, saying its sessions, when it was last active and, once read, its channels;
/// expanded, a client shows today's details of its session.
#[test]
fn an_outside_client_has_one_box_for_its_sessions() {
    let (mut a, ctx) = ready_agents("agents-board-clients");
    // The desktop app looks for File › Info's requests: there's a store.
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    let sessions = vec![
        run(7, "Planner", "Agenda", now - 30, None),
        run(6, "Planner", "Last week", now - 86_400, Some(now - 80_000)),
        run(5, "script", "Tidy inbox", now - 3600, None),
    ];
    store_lists(&ctx, &mut a, sessions);
    let order: Vec<String> = boxes(&ctx, &mut a).iter().filter_map(|n| n.name().map(str::to_string)).collect();
    assert_eq!(
        order,
        ["Assistant, Idle", "Morning digest, Idle", "Planner, Working"],
        "one box for the client, after MailCraft's own; none for a script"
    );
    let planner = box_named(&ctx, &mut a, "Planner, Working");
    assert!(said(&planner).starts_with("Connected agent, Sessions: 1 at work · 1 ended, Agenda, Last active "), "{}", said(&planner));
    // Its channels, once its details read them, are in its box.
    pick(&ctx, &mut a, "Planner, Working");
    while let Some(request) = a.take_local_directory_request() {
        let rows = match request.view {
            DirectoryView::Channels(7) if request.before.is_none() => {
                vec![DirectoryRow::Conversation { id: 60, group: true, channel: Some("ops".into()) }]
            }
            _ => Vec::new(),
        };
        request.reply.send(Ok(rows)).ok().unwrap();
        a.ui.assistant.agents.store.poll();
    }
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    for what in ["Acts as", "Planner (Session 7)", "Recent activity", "End session…", "Session 6 · Last week · Ended"] {
        assert!(has(&t, what), "{what}: {t:?}");
    }
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    let planner = box_named(&ctx, &mut a, "Planner, Working");
    assert!(said(&planner).contains("Channels: ops"), "{}", said(&planner));
    assert_eq!(focused(&ctx), Some(box_id(&Key::Client("Planner".into()))), "the keyboard back on its box");
}

/// From the keyboard: Enter on a box expands it, Collapse taking the keyboard (Enter on it
/// collapses the box); Esc collapses it too, the keyboard back on the box each time. Esc in the
/// chat's box to write in leaves the box first.
#[test]
fn enter_expands_and_escape_collapses_from_the_keyboard() {
    let (mut a, ctx) = ready_agents("agents-board-keys");
    open_view(&ctx, &mut a);
    let digest = agent_key(&mut a, "Morning digest");
    focus_on(&ctx, &mut a, &digest);
    pressing(&ctx, &mut a, egui::Key::Enter);
    assert_eq!(a.ui.assistant.agents.board.open, Some(digest.clone()), "expanded");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Triggers") && has(&t, "Each day at 07:30"), "its summary: {t:?}");
    // Collapse has the keyboard: Enter on it collapses the box.
    pressing(&ctx, &mut a, egui::Key::Enter);
    assert_eq!(a.ui.assistant.agents.board.open, None, "collapsed by Collapse");
    assert_eq!(focused(&ctx), Some(box_id(&digest)), "the keyboard back on its box");
    pressing(&ctx, &mut a, egui::Key::Enter);
    assert_eq!(a.ui.assistant.agents.board.open, Some(digest.clone()), "expanded again");
    pressing(&ctx, &mut a, egui::Key::Escape);
    assert_eq!(a.ui.assistant.agents.board.open, None, "collapsed by Esc");
    assert_eq!(focused(&ctx), Some(box_id(&digest)), "the keyboard back on its box");
    // The Assistant's box holds a chat: Esc while writing leaves the text box, the next collapses.
    let assistant = agent_key(&mut a, "Assistant");
    focus_on(&ctx, &mut a, &assistant);
    pressing(&ctx, &mut a, egui::Key::Space);
    assert_eq!(a.ui.assistant.agents.board.open, Some(assistant.clone()), "Space expands it too");
    a.ui.assistant.focus = true;
    settle(&ctx, &mut a);
    assert!(ctx.text_edit_focused(), "writing");
    pressing(&ctx, &mut a, egui::Key::Escape);
    assert_eq!(a.ui.assistant.agents.board.open, Some(assistant.clone()), "Esc left the text box alone");
    pressing(&ctx, &mut a, egui::Key::Escape);
    assert_eq!(a.ui.assistant.agents.board.open, None, "then collapsed");
    assert_eq!(focused(&ctx), Some(box_id(&assistant)));
}

/// Arrow keys go from box to box: beside it, under it and over it, staying on the board at its
/// edges.
#[test]
fn arrow_keys_move_between_boxes() {
    let (mut a, ctx) = ready_agents("agents-board-arrows");
    for n in 0..4 {
        a.run("automation.save", json!({"name": format!("Errand {n}"), "job": "Tidy up", "when": {"kind": "daily", "at": "09:00"}}));
    }
    open_view(&ctx, &mut a);
    let order = boxes(&ctx, &mut a);
    let rects: Vec<egui::Rect> = order.iter().filter_map(|n| n.rect).collect();
    let columns = rects.iter().filter(|r| r.top() == rects[0].top()).count();
    assert!(columns >= 2 && columns < rects.len(), "more than one line of boxes: {columns} of {}", rects.len());
    let keys: Vec<Key> = order
        .iter()
        .filter_map(|n| n.name())
        .map(|name| name.split(", ").next().unwrap_or_default().to_string())
        .map(|name| agent_key(&mut a, &name))
        .collect();
    focus_on(&ctx, &mut a, &keys[0]);
    pressing(&ctx, &mut a, egui::Key::ArrowLeft);
    assert_eq!(focused(&ctx), Some(box_id(&keys[0])), "at the start: stays");
    pressing(&ctx, &mut a, egui::Key::ArrowUp);
    assert_eq!(focused(&ctx), Some(box_id(&keys[0])), "at the top: stays");
    pressing(&ctx, &mut a, egui::Key::ArrowRight);
    assert_eq!(focused(&ctx), Some(box_id(&keys[1])), "beside it");
    pressing(&ctx, &mut a, egui::Key::ArrowLeft);
    assert_eq!(focused(&ctx), Some(box_id(&keys[0])), "back");
    pressing(&ctx, &mut a, egui::Key::ArrowDown);
    assert_eq!(focused(&ctx), Some(box_id(&keys[columns])), "under it");
    pressing(&ctx, &mut a, egui::Key::ArrowUp);
    assert_eq!(focused(&ctx), Some(box_id(&keys[0])), "over it");
}

/// An agent's state changing moves boxes about: the keyboard stays on the box it was on, and
/// nothing expands.
#[test]
fn a_change_of_state_doesnt_take_the_keyboard() {
    let (mut a, ctx) = ready_agents("agents-board-focus-kept");
    a.run("automation.save", json!({"name": "Invoices", "job": "File each invoice", "when": {"kind": "arrives"}}));
    open_view(&ctx, &mut a);
    let digest = agent_key(&mut a, "Morning digest");
    focus_on(&ctx, &mut a, &digest);
    let before = box_named(&ctx, &mut a, "Morning digest, ").rect;
    // Another agent comes to need the person, before the one with the keyboard; a chat begins.
    a.run("automation.run", json!({"name": "Invoices"}));
    let run =
        a.session.ai.assistant.automations().iter().find(|x| x.name == "Invoices").and_then(|x| x.last.as_ref()?.chat.clone()).expect("its run");
    model_says(&mut a, &run, "", None, &[("add_task", json!({"title": "Pay the print shop"}))]);
    working_chat(&mut a, "Find the invoices");
    settle(&ctx, &mut a);
    assert!(box_named(&ctx, &mut a, "Invoices, Needs you").rect.is_some(), "its state changed");
    assert!(box_named(&ctx, &mut a, "Assistant, Working").rect.is_some());
    assert_ne!(box_named(&ctx, &mut a, "Morning digest, ").rect, before, "the boxes moved");
    assert_eq!(focused(&ctx), Some(box_id(&digest)), "the keyboard where it was");
    assert_eq!(a.ui.assistant.agents.board.open, None, "nothing expanded");
}

/// The board scrolled down stays where it was after a box expands and collapses.
#[test]
fn the_boards_scroll_is_kept_across_a_box_expanded() {
    let _dressed = windows::layout::Dressed::new(egui::vec2(1280.0, 640.0), "");
    let (mut a, ctx) = ready_agents("agents-board-scroll");
    for n in 0..12 {
        a.run("automation.save", json!({"name": format!("Errand {n:02}"), "job": "Tidy up", "when": {"kind": "daily", "at": "09:00"}}));
    }
    open_view(&ctx, &mut a);
    let first = box_named(&ctx, &mut a, "Assistant, ").rect.expect("on screen");
    let over = first.center();
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    frame(&ctx, &mut a, vec![Event::PointerMoved(over), wheel]);
    for _ in 0..30 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(over)]);
    }
    let scrolled = a.ui.assistant.agents.board.scroll_offset();
    assert!(scrolled > 0.0, "scrolled down");
    let shown = boxes(&ctx, &mut a).into_iter().find(|n| n.rect.is_some_and(|r| r.top() > first.top())).expect("a box in sight");
    let (name, at) = (shown.label.clone().unwrap_or_default(), shown.rect);
    click_named(&ctx, &mut a, &name);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents.board.open.is_some(), "expanded");
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.agents.board.scroll_offset(), scrolled, "scrolled as it was");
    let again = boxes(&ctx, &mut a).into_iter().find(|n| n.label.as_deref() == Some(name.as_str())).and_then(|n| n.rect);
    assert_eq!(again, at, "its box where it was");
}

/// The board in each theme and in German: every box named within the window, its words its
/// language's, and its state's dot in the theme's colour.
#[test]
fn the_board_reads_in_both_themes_and_in_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de"), (true, "de")] {
        let (mut a, ctx) = ready_agents(&format!("agents-board-look-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        a.ui.assistant.expanded = true;
        a.ui.assistant.agents_open = true;
        settle(&ctx, &mut a);
        let (assistant, idle, next, own, mail) = if lang == "de" {
            ("Assistent", "Untätig", "Nächste Ausführung", "Ihre eigenen Chats", "E-Mail: ")
        } else {
            ("Assistant", "Idle", "Next run", "Your own chats", "Mail: ")
        };
        let digest = box_named(&ctx, &mut a, &format!("Morning digest, {idle}"));
        let within = |r: Option<egui::Rect>| r.is_some_and(|r| r.min.x >= 0.0 && r.max.x <= size().x);
        assert!(within(digest.rect), "{lang}: within the window");
        assert!(within(box_named(&ctx, &mut a, &format!("{assistant}, {idle}")).rect), "{lang}: the Assistant, in the window's language");
        let t = drawn_strings(&ctx, &mut a, size());
        for what in [next, own, mail, idle] {
            assert!(has(&t, what), "{lang}: {what}: {t:?}");
        }
        let dot = if dark { crate::theme::Tokens::dark().faint } else { crate::theme::Tokens::light().faint };
        let out = sized_frame(&ctx, &mut a, size(), vec![]);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.fill == dot)), "{lang} dark {dark}: the idle dot");
        // Expanded: its summary's headings in the window's language.
        let key = agent_key(&mut a, "Morning digest");
        focus_on(&ctx, &mut a, &key);
        pressing(&ctx, &mut a, egui::Key::Enter);
        let t = drawn_strings(&ctx, &mut a, size());
        let headings = if lang == "de" { ["Unterhaltungen", "Auslöser", "Freigaben"] } else { ["Conversations", "Triggers", "Grants"] };
        for what in headings {
            assert!(has(&t, what), "{lang}: {what}: {t:?}");
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// The agents' file lost, the board says the agents were made again with nothing granted.
#[test]
fn the_board_says_when_the_agents_grants_were_reset() {
    let (mut a, ctx) = ready_agents("agents-board-reset");
    let store = a.session.store.clone().unwrap();
    store.flush_docs();
    let prefs = a.session.prefs.clone();
    assert!(prefs.ai.agents_migrated);
    std::fs::write(store.root().join(mailcraft_engine::blueprints::AGENTS_DOC), b"{ damaged").unwrap();
    let mut reopened = Session::open(Some(store), Clock::new(NOW, 0));
    reopened.prefs = prefs;
    a = MailApp::new(reopened, Box::new(NullBackend), Box::new(NullServices(NOW)));
    a.run("assistant.pane", json!({"on": true}));
    open_view(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Agents' settings couldn't be read: their grants were reset"), "{t:?}");
    let digest = said(&box_named(&ctx, &mut a, "Morning digest, Idle"));
    assert!(digest.contains("Mail: none"), "nothing granted: {digest}");
    assert!(said(&box_named(&ctx, &mut a, "Assistant, Idle")).contains("Mail: "), "the Assistant as it was");
}

/// `--cmd ui.agents` opens the Agents tab to look at it: expanded, the board; docked, the list.
#[test]
fn the_agents_tab_opens_from_the_command_line() {
    let (mut a, ctx) = ready_agents("agents-board-opened");
    a.open_agents(true);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents_open && a.ui.assistant.expanded);
    box_named(&ctx, &mut a, "Morning digest, Idle");
    // One agent named: its box expanded, as a click expands it.
    a.open_agent("assistant", false);
    settle(&ctx, &mut a);
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Collapse") && has(&t, "Earlier (1)") && !has(&t, "Morning digest"), "{t:?}");
    a.ui.assistant.agents.collapse();
    a.open_agents(false);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents_open && !a.ui.assistant.expanded);
    assert!(boxes(&ctx, &mut a).is_empty(), "the list");
    assert_eq!(starting(&ctx, &mut a, "Morning digest, Idle").len(), 1);
}

/// What a box says its agent is doing is in words, never a tool's own name (issue #235): a
/// kept script's step by its name in words, Chrome's as the chat's lines say them.
#[test]
fn a_boxs_line_says_a_step_in_words_never_a_tools_name() {
    use crate::panes::assistant::step_said;
    assert_eq!(step_said("postscanmail_check"), "Ran postscanmail check");
    assert_eq!(step_said("chrome_key"), "Press a key in a Chrome tab");
    assert_eq!(step_said("chrome_read"), "Read a Chrome tab");
    assert_eq!(step_said("find_messages"), "Searched the mail");
    for tool in ["chrome_snapshot", "chrome_click", "chrome_wait", "weekly-report", "mcp__files__read", "run_script", "delegate"] {
        let said = step_said(tool);
        assert!(!said.contains('_') && said != tool && said.contains(' '), "{tool}: {said}");
    }
    let (mut a, ctx) = ready_agents("agents-board-words");
    a.run("assistant.send", json!({"text": "Check the mail scan"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    // A script it had kept is gone: the call is refused, its line the tool's own name.
    model_says(&mut a, &chat, "", None, &[("postscanmail_check", json!({}))]);
    assert_eq!(a.session.ai.assistant.chat(&chat).and_then(|c| c.runs.last()).map(|r| r.what.as_str()), Some("postscanmail_check"));
    a.ui.assistant.select_chat(None);
    open_view(&ctx, &mut a);
    // The Assistant's box, at work in that chat: the step in words.
    let working = box_named(&ctx, &mut a, "Assistant, Working");
    assert!(said(&working).contains("Ran postscanmail check"), "{}", said(&working));
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Ran postscanmail check") || t.iter().any(|x| x.contains("Ran postscanmail check")), "{t:?}");
    assert!(!t.iter().any(|x| x.contains("postscanmail_check")), "never the tool's own name: {t:?}");
}
