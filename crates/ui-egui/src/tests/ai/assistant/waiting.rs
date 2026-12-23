//! Waiting for you (fork issue 141), as the person answers from it: an agent's ask says what
//! it's about as the asking window does, a script is brought to that window to be read in full,
//! Deny answers, the chat shown is answered on its cards alone, and a chat not read yet opens.
use super::chat::{assert_waits, click_top, nodes};
use super::*;
use crate::AgentAnswer;

mod decisions;
mod keyboard;
mod layouts;

/// Agents on, asking before they run a command.
fn agents_ask(a: &mut MailApp) {
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
}

/// What chat `chat`'s proposal `call` is listed as: its row's words, and its name.
fn listed_as(a: &MailApp, chat: &str, call: &str) -> String {
    let item = a.ui.assistant.review.item(chat, call).unwrap_or_else(|| panic!("{chat} {call} isn't listed"));
    crate::i18n::line(item.line.as_ref(), &item.what)
}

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

/// A few frames, for what was asked to show.
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// An agent's second ask, which the asking window doesn't show yet, says in the rail what it's
/// about (the message, whom to) as that window would; Deny there answers it, and nothing runs.
#[test]
fn an_agents_ask_in_the_rail_says_what_its_about_and_is_denied_there() {
    let (mut a, ctx) = ready("assistant-141-ask-about");
    a.run("assistant.pane", json!({"on": true}));
    agents_ask(&mut a);
    let m = a.session.list.first().cloned().expect("the sample's mail");
    let AgentAnswer::Asking(first) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    let params = json!({"key": m.key.to_id(), "to": "riley@elsewhere.example"});
    let AgentAnswer::Asking(second) = a.agent_request("engine.execute", &json!({"command": "view.mail", "params": params})) else { panic!("asked") };
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    let message = format!("Message: “{}”", m.subject);
    for line in ["To: riley@elsewhere.example", message.as_str()] {
        assert!(has(&t, line), "{line}, in the rail though the asking window shows the first ask: {t:?}");
    }
    // The second has its buttons in the rail, the first in its window alone.
    let asked = nodes(&ctx, &mut a);
    assert_eq!(asked.iter().filter(|n| n.name() == Some("Deny")).count(), 2, "one Deny each");
    // The first answered in its window: the second, Denied where its buttons are now.
    a.agent_decide(first, false, false);
    a.agent_decisions();
    settle(&ctx, &mut a);
    click_top(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(t, Err(_))] if *t == second), "denied: {decided:?}");
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail, "nothing ran");
    assert!(a.ui.agents.asks.is_empty());
}

/// A script an agent asks to write, its text taken from a message, is never allowed from the
/// rail: the rail says so and what it is, and Show in full brings it to the asking window, its
/// text open there, still unanswered.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
#[test]
fn a_script_an_agent_asks_for_is_shown_in_full_before_its_answered() {
    let (mut a, ctx) = ready("assistant-141-ask-script");
    a.run("assistant.pane", json!({"on": true}));
    agents_ask(&mut a);
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    let write = json!({"session": 3, "credential": "00000000-0000-0000-0000-000000000001", "name": "sum", "about": "Adds",
        "source": "40 + 2", "fromMail": true});
    let AgentAnswer::Asking(script) = a.agent_request("agents.scriptWrite", &write) else { panic!("asked") };
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    for line in ["Script: sum", "Its text came from a message's content"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(!has(&t, "40 + 2"), "its text isn't shown yet: {t:?}");
    let all = nodes(&ctx, &mut a);
    let allow = all.iter().filter(|n| n.name() == Some("Allow")).count();
    assert_eq!(allow, 1, "Allow for the calendar alone, in its window (its buttons are in one place), never for the script");
    click_top(&ctx, &mut a, "Show in full");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.agents.asks.first().map(|x| x.ticket), Some(script), "brought to the asking window");
    assert_eq!(a.ui.agents.asks.len(), 2, "the other still waits");
    assert!(has(&texts(&ctx, &mut a), "40 + 2"), "its text, open there");
    assert!(a.agent_decisions().is_empty(), "not answered");
}

/// The chat shown's change is answered on its card, not in the rail beside it as well: the rail
/// counts it and leads to its card, and says no other requests wait (it said "Nothing waits for
/// you" beside a card that waited). Another chat's is in the rail, and Deny there declines it.
#[test]
fn the_rail_leaves_the_shown_chat_to_its_cards_and_denies_another_chats_change() {
    let (mut a, ctx) = ready("assistant-141-rail-shown");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let all = nodes(&ctx, &mut a);
    let named = |n: &str| all.iter().any(|x| x.name() == Some(n));
    assert!(named("Approve") && named("Decline"), "on its card");
    assert!(!named("Allow") && !named("Deny"), "not again in the rail");
    assert!(named("Show in chat"), "its row leads to its card");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting for you: 1") && has(&t, "No other requests") && !has(&t, "Nothing waits for you"), "{t:?}");
    // Another chat shown: the first's change is in the rail, and denied there.
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    assert_waits(&a, &chat);
    settle(&ctx, &mut a);
    click_top(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    assert!(!a.session.ai.assistant.chat(&chat).is_some_and(mailcraft_engine::Chat::waits_on_person), "declined");
    assert!(a.session.tasks("Review the agenda").is_empty(), "nothing made");
}

/// A chat that waits on the person, kept from before, is read for the review inbox as the
/// window opens: its change is listed in the banner under its title, which opens
/// it, its change to decide on its card.
#[test]
fn a_chat_kept_from_before_that_waits_is_listed_in_the_banner() {
    let (mut a, dir) = app("assistant-141-unread-head");
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    // Kept, as each frame keeps it, and on the disk (written on the store's thread), then the
    // window opened again.
    a.session.take_jobs();
    a.session.store.as_ref().expect("a store").flush_docs();
    drop(a);
    let store = scratch_store(Store::open(&dir).unwrap());
    let mut a = MailApp::new(Session::open(Some(store), Clock::new(NOW, 0)), Box::new(NullBackend), Box::new(NullServices(NOW)));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("assistant.pane", json!({"on": true}));
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting for you: 1") && has(&t, "Plan the review") && has(&t, "Add the task “Review the agenda”"), "{t:?}");
    click_named(&ctx, &mut a, "Plan the review");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "opened");
    assert!(has(&texts(&ctx, &mut a), "Approve"), "its change to decide, on its card");
}

/// The ticks of the review inbox, by what each change does.
fn ticks(ctx: &egui::Context, a: &mut MailApp) -> Vec<Named> {
    // The box's Memory switch is a tick box too: not one of the review's.
    nodes(ctx, a).into_iter().filter(|n| n.role == egui::accesskit::Role::CheckBox && n.label.as_deref() != Some("Memory")).collect()
}

/// Approve selected and Decline selected are a pair: one height, and both quiet while nothing
/// is ticked (Decline was egui's own button, shorter, and Approve's quiet look stood out beside it
/// in the dark).
#[test]
fn the_review_inboxs_two_buttons_are_a_pair() {
    let (mut a, ctx) = ready("review-inbox-pair");
    a.run("assistant.pane", json!({"on": true}));
    let ids: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    for (asked, id) in ["Flag Zoe's mail", "Flag Sam's mail"].iter().zip(&ids) {
        a.run("assistant.send", json!({"text": asked}));
        let chat = a.ui.assistant.chat.clone().unwrap();
        answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    }
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let shown = nodes(&ctx, &mut a);
    let button = |name: &str| shown.iter().find(|n| n.label.as_deref() == Some(name)).cloned().unwrap_or_else(|| panic!("{name}: {shown:?}"));
    let (approve, decline) = (button("Approve selected (0)"), button("Decline selected"));
    assert!(approve.disabled && decline.disabled, "nothing ticked: {approve:?} {decline:?}");
    let height = |n: &Named| n.rect.map(|r| r.height()).unwrap_or_default();
    assert_eq!(height(&approve), height(&decline), "one height: {approve:?} {decline:?}");
}

/// Two other chats' changes Undo puts back are ticked and approved together, a delete beside them
/// never ticked; what was approved is undone from the list. Light, dark and German.
#[test]
fn changes_are_ticked_approved_together_and_undone_from_the_review_inbox() {
    let (mut a, ctx) = ready("review-inbox-ticks");
    a.run("assistant.pane", json!({"on": true}));
    let ids: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    a.run("assistant.send", json!({"text": "Flag Zoe's mail"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &first, "", &[("mark_messages", json!({"ids": [ids[0]], "flagged": true}))]);
    a.run("assistant.send", json!({"text": "Tidy the rest"}));
    let second = a.ui.assistant.chat.clone().unwrap();
    // Read, as it isn't yet: a mark that changes nothing leaves nothing to undo.
    answers(&mut a, &second, "", &[("mark_messages", json!({"ids": [ids[1]], "read": true})), ("delete_messages", json!({"ids": [ids[1]]}))]);
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        a.ui.dark = Some(dark);
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let approve = crate::i18n::tfmt("Approve selected ({n})", &[("n", "0")]);
        let t = texts(&ctx, &mut a);
        let found = ticks(&ctx, &mut a).len();
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert!(has(&t, &approve), "{lang} dark={dark}: {t:?}");
        assert_eq!(found, 2, "{lang} dark={dark}: the marks, not the delete");
    }
    a.ui.dark = Some(false);
    frame(&ctx, &mut a, vec![]);
    assert!(has(&texts(&ctx, &mut a), "Deletes: decided on its own"), "why the delete has no tick");
    for tick in ticks(&ctx, &mut a) {
        click(&ctx, &mut a, tick.centre().expect("on screen"));
    }
    click_top(&ctx, &mut a, "Approve selected (2)");
    settle(&ctx, &mut a);
    let state = |a: &MailApp, chat: &str, call: &str| a.session.ai.assistant.chat(chat).and_then(|c| c.run(call)).map(|r| (r.state, r.undone));
    use mailcraft_engine::RunState::{Done, Proposed};
    assert_eq!((state(&a, &first, "call_0"), state(&a, &second, "call_0")), (Some((Done, false)), Some((Done, false))), "approved together");
    assert_eq!(state(&a, &second, "call_1"), Some((Proposed, false)), "the delete still waits");
    // The set ticked is the set sent, by chat and call; what came of it is said.
    let batch = a.ui.assistant.picked.batch.clone().expect("what came of it");
    let ticked: std::collections::BTreeSet<(String, String)> = [&first, &second].iter().map(|c| ((*c).clone(), "call_0".to_string())).collect();
    assert_eq!(batch.sent.iter().cloned().collect::<std::collections::BTreeSet<_>>(), ticked, "{batch:?}");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Approved just now") && has(&t, "Approved: 2 · Still waiting: 1"), "{t:?}");
    click_top(&ctx, &mut a, "Undo all");
    settle(&ctx, &mut a);
    assert_eq!((state(&a, &first, "call_0"), state(&a, &second, "call_0")), (Some((Done, true)), Some((Done, true))), "undone from the list");
    assert!(!has(&texts(&ctx, &mut a), "Approved just now"));
}

/// What waits is shown by kind (an automation's, a chat's); Activity says changes wait, and its
/// Show, as `ui.review`, brings the review inbox.
#[test]
fn the_review_inbox_shows_by_kind_and_opens_from_activity() {
    let (mut a, ctx) = ready("review-inbox-kinds");
    let id = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("assistant.send", json!({"text": "Flag Zoe's mail"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    a.session.run("automation.save", &json!({"name": "Morning sort", "job": "Sort it", "when": {"kind": "daily", "at": "08:00"}})).unwrap();
    let auto = a.session.run("automation.run", &json!({"name": "Morning sort"})).unwrap()["chat"].as_str().unwrap().to_string();
    answers(&mut a, &auto, "", &[("move_messages", json!({"ids": [id], "folder": "archive"}))]);
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.run("assistant.pane", json!({"on": false}));
    settle(&ctx, &mut a);
    let needs = &a.ui.activity.current.needs;
    let review = needs.iter().find(|p| p.key == "review").unwrap_or_else(|| panic!("{needs:?}"));
    assert_eq!(review.title, "Waiting for you: 2", "one count of what waits");
    let show = review.action.as_ref().map(|(_, d)| d.action()).expect("its Show");
    a.act(show);
    settle(&ctx, &mut a);
    assert!(a.session.prefs.assistant_pane.shown && a.ui.assistant.expanded, "the review inbox shown");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting for you") && has(&t, "Morning sort") && has(&t, "Automation “Morning sort”"), "{t:?}");
    let flag = a.ui.assistant.review.item(&chat, "call_0").map(|i| i.what.clone()).unwrap();
    assert!(has(&t, &flag), "{t:?}");
    click_named(&ctx, &mut a, "Automations");
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Morning sort") && !has(&t, &flag), "the automation's alone: {t:?}");
    click_named(&ctx, &mut a, "All");
    settle(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), &flag));
}

/// The last change waiting, allowed from the rail: nothing waits any more, and it's still
/// listed there as approved, with its Undo, which puts it back.
#[test]
fn the_last_change_approved_from_the_rail_is_undone_there() {
    let (mut a, ctx) = ready("review-inbox-last");
    a.run("assistant.pane", json!({"on": true}));
    let id = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("assistant.send", json!({"text": "Flag Zoe's mail"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let flag = a.ui.assistant.review.item(&chat, "call_0").map(|i| i.what.clone()).expect("listed");
    click_top(&ctx, &mut a, "Allow");
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Nothing waits for you") && has(&t, "Approved just now"), "{t:?}");
    click_top(&ctx, &mut a, &format!("Undo: {flag}"));
    settle(&ctx, &mut a);
    assert!(a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).is_some_and(|r| r.undone), "undone");
}

/// A new folder approved from the review inbox beside a flag: the flag is listed as approved
/// there, with its Undo, though nothing waits any more; the folder isn't, as Undo can't put it
/// back (undone from there, it would be said undone and stay).
#[test]
fn what_undo_cant_put_back_isnt_offered_undo_in_the_review_inbox() {
    let (mut a, ctx) = ready("review-inbox-undoable");
    a.run("assistant.pane", json!({"on": true}));
    let id = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("assistant.send", json!({"text": "Sort Zoe's mail"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("create_folder", json!({"name": "Workflow Alerts"})), ("mark_messages", json!({"ids": [id], "flagged": true}))]);
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let what = |a: &MailApp, call: &str| a.ui.assistant.review.item(&chat, call).map(|i| i.what.clone()).unwrap_or_else(|| panic!("{call}"));
    let (folder, flag) = (what(&a, "call_0"), what(&a, "call_1"));
    for tick in ticks(&ctx, &mut a) {
        click(&ctx, &mut a, tick.centre().expect("on screen"));
    }
    click_top(&ctx, &mut a, "Approve selected (2)");
    settle(&ctx, &mut a);
    let done = |call: &str| a.session.ai.assistant.chat(&chat).and_then(|c| c.run(call)).map(|r| r.state);
    assert_eq!((done("call_0"), done("call_1")), (Some(mailcraft_engine::RunState::Done), Some(mailcraft_engine::RunState::Done)), "approved");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Approved just now") && has(&t, &flag), "the flag, to undo, though nothing waits now: {t:?}");
    assert!(!has(&t, &folder), "not the folder: {t:?}");
    assert!(!has(&t, "Undo all"), "one alone to undo: {t:?}");
}

/// A command that deletes (a sender's pile swept to Deleted Items) is decided on its own, never
/// ticked with the changes beside it.
#[test]
fn a_command_that_deletes_is_never_ticked_with_others() {
    let (mut a, ctx) = ready("review-inbox-command-delete");
    a.run("assistant.pane", json!({"on": true}));
    let ids: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let sweep = json!({"command": "mail.sweepPile", "params": {"key": ids[0]}});
    answers(
        &mut a,
        &chat,
        "",
        &[
            ("mark_messages", json!({"ids": [ids[0]], "flagged": true})),
            ("mark_messages", json!({"ids": [ids[1]], "read": false})),
            ("run_command", sweep),
        ],
    );
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let swept = a.ui.assistant.review.item(&chat, "call_2").cloned().expect("the sweep, waiting");
    assert!(swept.deletes, "{swept:?}");
    assert_eq!(ticks(&ctx, &mut a).len(), 2, "the marks, not the sweep");
}
