//! Waiting for you (fork issue 141), as the person answers from it: an agent's ask says what
//! it's about as the asking window does, a script is brought to that window to be read in full,
//! Deny answers, the chat shown is answered on its cards alone, and a chat not read yet opens.
use super::chat::{assert_waits, click_top, nodes};
use super::*;
use crate::AgentAnswer;

/// Agents on, asking before they run a command.
fn agents_ask(a: &mut MailApp) {
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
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
    // The first answered in its window: the second, Denied from the rail (above that window).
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
    assert_eq!(allow, 2, "Allow for the calendar alone, in the rail and its window, never for the script");
    click_top(&ctx, &mut a, "Show in full");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.agents.asks.first().map(|x| x.ticket), Some(script), "brought to the asking window");
    assert_eq!(a.ui.agents.asks.len(), 2, "the other still waits");
    assert!(has(&texts(&ctx, &mut a), "40 + 2"), "its text, open there");
    assert!(a.agent_decisions().is_empty(), "not answered");
}

/// The chat shown's change is answered on its card, not in the rail beside it as well; another
/// chat's is in the rail, and Deny there declines it.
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
    assert!(has(&texts(&ctx, &mut a), "Nothing waits for you"));
    // Another chat shown: the first's change is in the rail, and denied there.
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    assert_waits(&a, &chat);
    settle(&ctx, &mut a);
    click_top(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    assert!(!a.session.ai.assistant.chat(&chat).is_some_and(mailcraft_engine::Chat::waits_on_person), "declined");
    assert!(a.session.tasks("Review the agenda").is_empty(), "nothing made");
}

/// A chat that waits on the person, kept from before and not read yet, is listed in the banner
/// by its title with one control to open it, which shows its change to decide.
#[test]
fn a_chat_not_read_yet_that_waits_opens_from_the_banner() {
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
    assert!(a.session.ai.assistant.chat(&chat).is_none(), "not read yet");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting for you: 1") && has(&t, "Plan the review") && has(&t, "Needs your approval"), "{t:?}");
    let all = nodes(&ctx, &mut a);
    assert!(!all.iter().any(|n| n.role == egui::accesskit::Role::Link && n.name() == Some("Plan the review")), "its title isn't a second way in");
    click_top(&ctx, &mut a, "Open the chat");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "opened");
    assert!(has(&texts(&ctx, &mut a), "Approve"), "its change to decide, on its card");
}
