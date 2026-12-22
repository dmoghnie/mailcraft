//! Review from the keyboard (fork issue 192): Next decision steps row by row, each row says what
//! its decision needs next, the selection stays on its decision however the list is ordered and
//! goes to the next once it's decided, a key held down decides nothing more, and a request
//! arriving takes neither the keyboard nor a key meant for what's being typed.
use egui::accesskit::Role;
use mailcraft_engine::RunState;

use super::*;

/// The name of what the keyboard is on, as a screen reader is told.
fn focused(ctx: &egui::Context, a: &mut MailApp) -> Option<String> {
    let out = sized_frame(ctx, a, windows::layout::SIZE.with(std::cell::Cell::get), vec![]);
    let update = out.platform_output.accesskit_update.as_ref().expect("AccessKit is on");
    update.nodes.iter().find(|(id, _)| *id == update.focus).and_then(|(_, n)| n.label().map(str::to_string))
}

/// Ctrl+Shift+D, then the frames it takes to land.
fn next_decision(ctx: &egui::Context, a: &mut MailApp) {
    frame(ctx, a, vec![key(Key::D, Modifiers::COMMAND | Modifiers::SHIFT)]);
    settle(ctx, a);
}

/// Three chats each proposing a flag, another chat shown, the assistant expanded: each one's
/// chat and what it proposes, as listed.
fn three_flags(name: &str) -> (MailApp, egui::Context, Vec<(String, String)>) {
    let (mut a, ctx) = ready(name);
    a.run("assistant.pane", json!({"on": true}));
    let ids: Vec<String> = a.session.list.iter().take(3).map(|m| m.key.to_id()).collect();
    for (asked, id) in ["Flag Zoe's mail", "Flag Sam's mail", "Flag Ana's mail"].iter().zip(&ids) {
        a.run("assistant.send", json!({"text": asked}));
        let chat = a.ui.assistant.chat.clone().unwrap();
        answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    }
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let listed = listed(&a);
    assert_eq!(listed.len(), 3, "{listed:?}");
    (a, ctx, listed)
}

/// Each decision's chat and what it proposes, as listed now.
fn listed(a: &MailApp) -> Vec<(String, String)> {
    a.ui.assistant.review.items.iter().map(|i| (i.chat.clone(), listed_as(a, &i.chat, &i.call))).collect()
}

/// Ctrl+Shift+D selects the first decision and puts the keyboard on its row, which says what it
/// needs next. Listed in another order, the selection and the keyboard are still on that
/// decision, now last (named by their place, the row's controls stayed where they were, on
/// another decision); Ctrl+Shift+D again goes round to the one listed first. Decided from
/// elsewhere, the selection and the keyboard go to the one listed after it.
#[test]
fn next_decision_goes_row_by_row_and_the_selection_stays_on_its_decision() {
    let (mut a, ctx, _) = three_flags("decisions-192-route");
    assert_eq!(a.ui.assistant.route.selected, None, "nothing selected until asked");
    next_decision(&ctx, &mut a);
    // As listed once asked (the list is read again for it).
    let order = crate::panes::assistant::decisions_listed(&a.session, &a.ui);
    let listed = listed(&a);
    assert_eq!(a.ui.assistant.route.selected, order.first().cloned());
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some(listed[0].1.as_str()), "its row has the keyboard");
    let row = nodes(&ctx, &mut a).into_iter().find(|n| n.role == Role::Button && n.label.as_deref() == Some(listed[0].1.as_str())).expect("its row");
    assert_eq!((row.description.as_deref(), row.selected), (Some("Allow or deny it here"), true), "{row:?}");
    // Listed the other way round, as a sort would: still the same decision, not the same place.
    a.ui.assistant.review.items.reverse();
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.route.selected, order.first().cloned(), "unaffected by the order");
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some(listed[0].1.as_str()), "the keyboard too");
    // Again: round to the one listed first now.
    next_decision(&ctx, &mut a);
    assert_eq!(a.ui.assistant.route.selected, order.get(2).cloned());
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some(listed[2].1.as_str()));
    // Decided from elsewhere: the selection, and the keyboard that was in its row, go to the
    // one that was listed after it.
    a.run("assistant.decide", json!({"chat": listed[2].0, "call": "call_0", "approve": false}));
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.route.selected, order.get(1).cloned(), "the next as it was listed");
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some(listed[1].1.as_str()));
}

/// The decision selected, and the keyboard in its row, stay where they are as the assistant goes
/// from its rail to its banner and back: one list, drawn in either place.
#[test]
fn the_selection_and_the_keyboard_stay_from_the_rail_to_the_banner_and_back() {
    let (mut a, ctx, _) = three_flags("decisions-192-layouts");
    next_decision(&ctx, &mut a);
    next_decision(&ctx, &mut a);
    let listed = listed(&a);
    let selected = a.ui.assistant.route.selected.clone();
    assert!(selected.is_some());
    for expanded in [false, true] {
        a.ui.assistant.expanded = expanded;
        settle(&ctx, &mut a);
        assert_eq!(a.ui.assistant.route.selected, selected, "expanded={expanded}");
        assert_eq!(focused(&ctx, &mut a).as_deref(), Some(listed[1].1.as_str()), "expanded={expanded}: the keyboard is still on its row");
        let copies = nodes(&ctx, &mut a).into_iter().filter(|n| n.role == Role::Button && n.label.as_deref() == Some(listed[1].1.as_str())).count();
        assert_eq!(copies, 1, "expanded={expanded}: listed once");
    }
}

/// Enter held down on a row's Allow decides that row alone: the keyboard goes to the next
/// decision's row, never to its Allow, and the key still held presses nothing there. (The
/// buttons were named by their place in the list, so the next row's Allow took the keyboard as
/// the list moved up, and the held key allowed it too.)
#[test]
fn enter_held_through_a_decision_never_decides_the_next() {
    let (mut a, ctx, _) = three_flags("decisions-192-held");
    next_decision(&ctx, &mut a);
    let listed = listed(&a);
    for _ in 0..4 {
        if focused(&ctx, &mut a).as_deref() == Some("Allow") {
            break;
        }
        frame(&ctx, &mut a, vec![key(Key::Tab, Modifiers::NONE)]);
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some("Allow"), "Tab goes from the row to its buttons");
    let enter = |repeat: bool| Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat, modifiers: Modifiers::NONE };
    frame(&ctx, &mut a, vec![enter(false)]);
    for _ in 0..8 {
        frame(&ctx, &mut a, vec![enter(true)]);
    }
    settle(&ctx, &mut a);
    let states: Vec<Option<RunState>> =
        listed.iter().map(|(chat, _)| a.session.ai.assistant.chat(chat).and_then(|c| c.run("call_0")).map(|r| r.state)).collect();
    assert_eq!(states, [Some(RunState::Done), Some(RunState::Proposed), Some(RunState::Proposed)], "one decided");
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some(listed[1].1.as_str()), "on the next decision's row, not a button");
}

/// Each row says what its decision needs next, or what holds it: the chat shown's is decided on
/// its card; a delete is decided on its own; a loop's message is opened; an agent's ask in
/// front is answered in its window, and the one behind it here.
#[test]
fn a_row_says_what_its_decision_needs_next() {
    let (mut a, ctx) = ready("decisions-192-described");
    a.run("assistant.pane", json!({"on": true}));
    agents_ask(&mut a);
    let ids: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let other = a.ui.assistant.chat.clone().unwrap();
    let start = json!({"goal": "Get the storyboard signed off", "account": "sample", "to": ["dana@client.example"], "subject": "Storyboard",
        "body": "Could you sign it off by Friday?"});
    let proposed = [
        ("mark_messages", json!({"ids": [ids[0]], "flagged": true})),
        ("mark_messages", json!({"ids": [ids[1]], "flagged": true})),
        ("delete_messages", json!({"ids": [ids[1]]})),
        ("start_loop", start),
    ];
    answers(&mut a, &other, "", &proposed);
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let shown = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &shown, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    for command in ["view.calendar", "view.mail"] {
        assert!(matches!(a.agent_request("engine.execute", &json!({"command": command})), crate::AgentAnswer::Asking(_)));
    }
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let rows = nodes(&ctx, &mut a);
    let said = |label: &str| {
        let row = rows.iter().find(|n| n.role == Role::Button && n.label.as_deref() == Some(label));
        row.and_then(|n| n.description.clone()).unwrap_or_else(|| panic!("{label}: {:?}", rows.iter().filter_map(Named::name).collect::<Vec<_>>()))
    };
    assert_eq!(said(&listed_as(&a, &shown, "call_0")), "Decide it in this chat");
    assert_eq!(said(&listed_as(&a, &other, "call_0")), "Allow or deny it here");
    assert_eq!(said(&listed_as(&a, &other, "call_2")), "Deletes: decided on its own · Allow or deny it here");
    assert_eq!(said(&listed_as(&a, &other, "call_3")), "Open the chat to decide it");
    assert_eq!(said("An AI agent wants to: Calendar"), "Answer it in the window that asks");
    assert_eq!(said("An AI agent wants to: Mail"), "Allow or deny it here");
}

/// A request arriving while the person types never brings the window forward or takes the
/// keyboard: it asks for attention. Enter then sends what was typed, and the request waits.
#[test]
fn a_request_arriving_while_typing_takes_neither_the_keyboard_nor_the_key() {
    let (mut a, ctx) = ready("decisions-192-arriving");
    a.run("assistant.pane", json!({"on": true}));
    agents_ask(&mut a);
    a.ui.assistant.draft = "Find Zoe's mail".into();
    a.ui.assistant.focus = true;
    settle(&ctx, &mut a);
    let typing = ctx.memory(|m| m.focused());
    assert!(typing.is_some() && ctx.text_edit_focused(), "the keyboard is in the box");
    let crate::AgentAnswer::Asking(ticket) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let mut commands = Vec::new();
    for _ in 0..3 {
        let out = sized_frame(&ctx, &mut a, size, vec![]);
        commands.extend(out.viewport_output.values().flat_map(|v| v.commands.clone()));
    }
    assert!(has(&texts(&ctx, &mut a), "An AI agent wants to: Calendar"), "asked, in its window");
    let forward = |c: &egui::ViewportCommand| matches!(c, egui::ViewportCommand::Focus | egui::ViewportCommand::Minimized(false));
    assert!(!commands.iter().any(forward), "the window isn't brought forward: {commands:?}");
    assert!(commands.iter().any(|c| matches!(c, egui::ViewportCommand::RequestUserAttention(_))), "it asks for attention: {commands:?}");
    assert_eq!(ctx.memory(|m| m.focused()), typing, "the keyboard stays in the box");
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.draft.is_empty() && a.ui.assistant.chat.is_some(), "Enter sent what was typed");
    assert!(a.agent_decisions().is_empty() && a.ui.agents.asks.iter().any(|x| x.ticket == ticket), "the request waits, unanswered");
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail, "nothing ran");
}
