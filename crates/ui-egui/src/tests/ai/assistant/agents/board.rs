//! The Agents tab as a board (issue #217): in the expanded assistant a box for each agent, side
//! by side, each saying its kind, state, what it's doing, the decisions waiting, its model and
//! what it cost today; a helper in its parent's box. A box expands in place to its chat (or its
//! details) and collapses back with Collapse or Esc, the keyboard back on it and the board
//! scrolled where it was; arrow keys go from box to box, and nothing takes the keyboard by
//! itself. The narrow pane keeps the list.

use egui::accesskit::Role;

use super::*;
use crate::panes::assistant::agents::{Key, box_id};

/// The boxes on the board a screen reader is told of (buttons named by an agent's name, kind,
/// state and when, and described), in reading order (line by line, from the start of each).
fn boxes(ctx: &egui::Context, a: &mut MailApp) -> Vec<Named> {
    let a_box =
        |n: &Named| n.role == Role::Button && n.description.is_some() && n.rect.is_some() && n.name().is_some_and(|x| x.matches(", ").count() >= 3);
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

/// The expanded assistant shows the board, boxes side by side and described; the narrow pane
/// the list, a row under another and nothing more said of them.
#[test]
fn the_board_is_shown_when_wide_and_the_list_when_narrow() {
    let (mut a, ctx) = ready_agents("agents-board-wide");
    open_view(&ctx, &mut a);
    let digest = box_named(&ctx, &mut a, "Morning digest, Automation, Idle, ");
    let chat = box_named(&ctx, &mut a, "Sort the newsletters, Chat, Done, ");
    let (d, c) = (digest.rect.expect("on screen"), chat.rect.expect("on screen"));
    assert_eq!(d.top(), c.top(), "side by side: {d:?} {c:?}");
    assert!(digest.description.as_deref().is_some_and(|x| x.contains("Each day at 07:30")), "{:?}", digest.description);
    // The narrow pane: the list.
    a.ui.assistant.expanded = false;
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents_open);
    assert!(boxes(&ctx, &mut a).is_empty(), "no boxes");
    let rows: Vec<Named> = ["Morning digest, Automation, Idle, ", "Sort the newsletters, Chat, Done, "]
        .iter()
        .map(|start| starting(&ctx, &mut a, start).into_iter().next().unwrap_or_else(|| panic!("no row {start}")))
        .collect();
    let (one, two) = (rows[0].rect.expect("on screen"), rows[1].rect.expect("on screen"));
    assert!(one.top() != two.top() && one.left() == two.left(), "one under the other: {one:?} {two:?}");
}

/// Each kind of agent has its box saying what it is, where it stands and what it's doing: a chat
/// with its model and what it cost today, an automation with its next run, an open loop's chat, a
/// connected agent and a kept script of the agents' store; a helper is in the box of the chat
/// that started it, not one of its own.
#[test]
fn each_kind_of_agent_has_its_box() {
    let (mut a, ctx) = ready_agents_with("agents-board-kinds", |a| {
        let id = a.session.prefs.ai.profiles[0].id.clone();
        let priced = json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small",
            "prices": {"read": 2_000_000, "written": 10_000_000}});
        a.run("ai.saveProfile", priced);
        let store = a.session.store.clone().unwrap();
        let at = a.session.clock.now - 60;
        let looped = json!({"id": "c9", "title": "Chase the print shop", "created": at, "updated": at, "automationOrigin": "loop",
            "turns": [{"role": "user", "text": "The print shop hasn't answered"}]});
        std::fs::write(store.root().join("assistant-c9.json"), looped.to_string()).unwrap();
    });
    // A chat whose answer was counted: it cost 300 × 2 + 100 × 10 millionths.
    a.run("assistant.send", json!({"text": "Plan the week"}));
    let planned = a.ui.assistant.chat.clone().expect("the chat begun");
    let q = a.session.ai.assistant.asking(&planned).expect("asked");
    let answer = AiAnswer { text: "Planned.".into(), input_tokens: Some(300), output_tokens: Some(100), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: Some(answer), error: None } });
    // A chat that hands a task to a helper.
    a.run("assistant.send", json!({"text": "What does Zoe want?"}));
    let asked = a.ui.assistant.chat.clone().expect("the chat begun");
    model_says(&mut a, &asked, "", None, &[("delegate", json!({"task": "Find what Zoe wants", "title": "Zoe's storyboard"}))]);
    assert!(a.session.ai.assistant.heads().any(|h| h.parent.as_deref() == Some(asked.as_str())), "a helper began");
    a.ui.assistant.select_chat(None);
    // The desktop app looks for File › Info's requests: there's a store.
    assert!(a.take_local_directory_request().is_none());
    open_view(&ctx, &mut a);
    let now = a.session.clock.now;
    store_lists(&ctx, &mut a, vec![run(7, "Planner", "Agenda", now - 30, None), run(5, "script", "Tidy inbox", now - 3600, None)]);
    let said = |n: &Named| n.description.clone().unwrap_or_default();
    let chat = box_named(&ctx, &mut a, "Plan the week, Chat, Done, ");
    assert!(said(&chat).contains("Local · small at "), "its model and where: {}", said(&chat));
    assert!(said(&chat).contains("Cost today: 0.0016"), "{}", said(&chat));
    let digest = box_named(&ctx, &mut a, "Morning digest, Automation, Idle, ");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Automation · Idle · Next run "), "its next run: {t:?}");
    assert!(said(&digest).contains("Each day at 07:30"), "{}", said(&digest));
    box_named(&ctx, &mut a, "Chase the print shop, Open loop, ");
    box_named(&ctx, &mut a, "Planner, Connected agent, Running, ");
    box_named(&ctx, &mut a, "Tidy inbox, Kept script, Idle, ");
    let parent = box_named(&ctx, &mut a, "What does Zoe want?, Chat, ");
    assert!(said(&parent).contains("Helper: Zoe's storyboard · "), "its helper, in its box: {}", said(&parent));
    assert!(has(&t, "Helper: Zoe's storyboard · "), "drawn in its box: {t:?}");
    assert!(!boxes(&ctx, &mut a).iter().any(|n| n.name().is_some_and(|x| x.contains(", Helper, "))), "no box of its own");
    // The connected agent's channels, once its details read them, are in its box.
    pick(&ctx, &mut a, "Planner, Connected agent, ");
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
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    let planner = box_named(&ctx, &mut a, "Planner, Connected agent, ");
    assert!(said(&planner).contains("Channels: ops"), "{}", said(&planner));
}

/// What a box says its agent is doing is in words, never a tool's own name (issue #235): a
/// kept script's step by its name in words, at work ("Last step: …") and done; Chrome's as the
/// chat's lines say them; and so in its details' recent activity.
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
    let said = |n: &Named| n.description.clone().unwrap_or_default();
    let working = box_named(&ctx, &mut a, "Check the mail scan, Chat, Running, ");
    assert!(said(&working).contains("Last step: Ran postscanmail check"), "{}", said(&working));
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Last step: Ran postscanmail check") && !has(&t, "postscanmail_check"), "{t:?}");
    model_says(&mut a, &chat, "It's gone.", None, &[]);
    settle(&ctx, &mut a);
    let done = box_named(&ctx, &mut a, "Check the mail scan, Chat, Done, ");
    assert!(said(&done).contains("Ran postscanmail check") && !said(&done).contains("postscanmail_check"), "{}", said(&done));
    // Its details' recent activity, in the narrow pane's list, says it so too.
    a.ui.assistant.expanded = false;
    settle(&ctx, &mut a);
    pick(&ctx, &mut a, "Check the mail scan, Chat, ");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Recent activity") && has(&t, "Ran postscanmail check") && !has(&t, "postscanmail_check"), "{t:?}");
}

/// The boxes go as the list's rows do: those waiting for the person first, then those at work,
/// then the rest.
#[test]
fn the_boxes_are_ordered_waiting_then_working_then_idle() {
    let (mut a, ctx) = ready_agents("agents-board-order");
    working_chat(&mut a, "Find the invoices");
    waiting_chat(&mut a, "Plan the review");
    open_view(&ctx, &mut a);
    let order: Vec<String> = boxes(&ctx, &mut a).iter().filter_map(|n| n.name().map(str::to_string)).collect();
    let starts = [
        "Plan the review, Chat, Needs you, ",
        "Find the invoices, Chat, Running, ",
        "Morning digest, Automation, Idle, ",
        "Sort the newsletters, Chat, Done, ",
    ];
    assert_eq!(order.len(), starts.len(), "{order:?}");
    for (name, start) in order.iter().zip(starts) {
        assert!(name.starts_with(start), "{start} in its place: {order:?}");
    }
    let waiting = box_named(&ctx, &mut a, "Plan the review, ");
    assert!(waiting.description.as_deref().is_some_and(|d| d.starts_with("Waiting: 1, ")), "{:?}", waiting.description);
}

/// A click expands a chat's box to the chat, in place of the board; its waiting decision is
/// answered there, from its card; Collapse puts the board back, the keyboard on that box,
/// though it moved.
#[test]
fn a_box_expands_to_its_chat_and_collapses_back_to_it() {
    let (mut a, ctx) = ready_agents("agents-board-expand");
    let chat = waiting_chat(&mut a, "Plan the review");
    open_view(&ctx, &mut a);
    let at = box_named(&ctx, &mut a, "Plan the review, Chat, Needs you, ").centre().expect("on screen");
    click(&ctx, &mut a, at);
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.agents.board.open, Some(Key::Chat(chat.clone())));
    assert!(a.ui.assistant.agents_open, "still the Agents tab");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Collapse") && has(&t, "Plan the review"), "{t:?}");
    assert!(!has(&t, "Morning digest"), "filling the board: {t:?}");
    click_named(&ctx, &mut a, "Approve");
    settle(&ctx, &mut a);
    let proposed = a.session.ai.assistant.chat(&chat).is_some_and(|c| c.runs.iter().any(|r| r.state == mailcraft_engine::RunState::Proposed));
    assert!(!proposed, "answered from its card");
    click_named(&ctx, &mut a, "Collapse");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.agents.board.open, None);
    assert!(has(&drawn_strings(&ctx, &mut a, size()), "Morning digest"), "the board again");
    assert_eq!(focused(&ctx), Some(box_id(&Key::Chat(chat))), "the keyboard back on its box");
}

/// From the keyboard: Enter on a box expands it, Collapse taking the keyboard (Enter on it
/// collapses the box); Esc collapses it too, the keyboard back on the box each time. Esc in the chat's box to write in leaves the box first.
#[test]
fn enter_expands_and_escape_collapses_from_the_keyboard() {
    let (mut a, ctx) = ready_agents("agents-board-keys");
    open_view(&ctx, &mut a);
    let digest = Key::Automation("Morning digest".into());
    focus_on(&ctx, &mut a, &digest);
    pressing(&ctx, &mut a, egui::Key::Enter);
    assert_eq!(a.ui.assistant.agents.board.open, Some(digest.clone()), "expanded");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "Schedule") && has(&t, "Recent activity"), "its details: {t:?}");
    // Collapse has the keyboard: Enter on it collapses the box.
    pressing(&ctx, &mut a, egui::Key::Enter);
    assert_eq!(a.ui.assistant.agents.board.open, None, "collapsed by Collapse");
    assert_eq!(focused(&ctx), Some(box_id(&digest)), "the keyboard back on its box");
    pressing(&ctx, &mut a, egui::Key::Enter);
    assert_eq!(a.ui.assistant.agents.board.open, Some(digest.clone()), "expanded again");
    pressing(&ctx, &mut a, egui::Key::Escape);
    assert_eq!(a.ui.assistant.agents.board.open, None, "collapsed by Esc");
    assert_eq!(focused(&ctx), Some(box_id(&digest)), "the keyboard back on its box");
    // A chat's box: Esc while writing leaves the text box, the next collapses.
    let chat = a.session.ai.assistant.heads().find(|h| h.title.contains("newsletters")).map(|h| h.id.clone()).expect("the chat");
    let chat = Key::Chat(chat);
    focus_on(&ctx, &mut a, &chat);
    pressing(&ctx, &mut a, egui::Key::Space);
    assert_eq!(a.ui.assistant.agents.board.open, Some(chat.clone()), "Space expands it too");
    a.ui.assistant.focus = true;
    settle(&ctx, &mut a);
    assert!(ctx.text_edit_focused(), "writing");
    pressing(&ctx, &mut a, egui::Key::Escape);
    assert_eq!(a.ui.assistant.agents.board.open, Some(chat.clone()), "Esc left the text box alone");
    pressing(&ctx, &mut a, egui::Key::Escape);
    assert_eq!(a.ui.assistant.agents.board.open, None, "then collapsed");
    assert_eq!(focused(&ctx), Some(box_id(&chat)));
}

/// Arrow keys go from box to box: beside it, under it and over it, staying on the board at its
/// edges.
#[test]
fn arrow_keys_move_between_boxes() {
    let (mut a, ctx) = ready_agents("agents-board-arrows");
    working_chat(&mut a, "Find the invoices");
    waiting_chat(&mut a, "Plan the review");
    open_view(&ctx, &mut a);
    let order = boxes(&ctx, &mut a);
    let rects: Vec<egui::Rect> = order.iter().filter_map(|n| n.rect).collect();
    let columns = rects.iter().filter(|r| r.top() == rects[0].top()).count();
    assert!(columns >= 2 && columns < rects.len(), "more than one line of boxes: {columns} of {}", rects.len());
    let keys: Vec<Key> = order
        .iter()
        .filter_map(|n| n.name())
        .map(|name| {
            let title = name.split(", ").next().unwrap_or_default();
            if title == "Morning digest" {
                Key::Automation(title.into())
            } else {
                Key::Chat(a.session.ai.assistant.heads().find(|h| h.title == title).map(|h| h.id.clone()).expect("its chat"))
            }
        })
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

/// Something new waiting for the person, and an agent's state changing, move boxes about: the
/// keyboard stays on the box it was on, and nothing expands.
#[test]
fn a_new_agent_or_a_change_of_state_doesnt_take_the_keyboard() {
    let (mut a, ctx) = ready_agents("agents-board-focus-kept");
    let working = working_chat(&mut a, "Find the invoices");
    open_view(&ctx, &mut a);
    let digest = Key::Automation("Morning digest".into());
    focus_on(&ctx, &mut a, &digest);
    let before = box_named(&ctx, &mut a, "Morning digest, ").rect;
    // A new chat waits for the person, before every other box; the one at work answers.
    waiting_chat(&mut a, "Plan the review");
    model_says(&mut a, &working, "Found two.", None, &[]);
    settle(&ctx, &mut a);
    assert!(box_named(&ctx, &mut a, "Find the invoices, Chat, Done, ").rect.is_some(), "its state changed");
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
    let first = box_named(&ctx, &mut a, "Errand 00, ").rect.expect("on screen");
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
        let (automation, idle, next) =
            if lang == "de" { ("Automatisierung", "Untätig", "Nächste Ausführung") } else { ("Automation", "Idle", "Next run") };
        let digest = box_named(&ctx, &mut a, &format!("Morning digest, {automation}, {idle}, "));
        let within = |r: Option<egui::Rect>| r.is_some_and(|r| r.min.x >= 0.0 && r.max.x <= size().x);
        assert!(within(digest.rect), "{lang}: within the window");
        let t = drawn_strings(&ctx, &mut a, size());
        assert!(has(&t, &format!("{automation} · ")) && has(&t, next), "{lang}: {t:?}");
        let dot = if dark { crate::theme::Tokens::dark().faint } else { crate::theme::Tokens::light().faint };
        let out = sized_frame(&ctx, &mut a, size(), vec![]);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.fill == dot)), "{lang} dark {dark}: the idle dot");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// `--cmd ui.agents` opens the Agents tab to look at it: expanded, the board; docked, the list.
#[test]
fn the_agents_tab_opens_from_the_command_line() {
    let (mut a, ctx) = ready_agents("agents-board-opened");
    a.open_agents(true);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents_open && a.ui.assistant.expanded);
    box_named(&ctx, &mut a, "Morning digest, Automation, Idle, ");
    a.open_agents(false);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.agents_open && !a.ui.assistant.expanded);
    assert!(boxes(&ctx, &mut a).is_empty(), "the list");
    assert_eq!(starting(&ctx, &mut a, "Morning digest, Automation, Idle, ").len(), 1);
}
