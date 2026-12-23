//! Approvals from notifications (design H, owner decision 7): an automation's run that proposed
//! only low-risk changes is told of with Approve and Open, the rest with Open alone; Approve makes
//! them, Open (and a click on it) shows the chat. An open loop that came to need the person is
//! told of with Open alone, at Open loops. With no window here (work in the background), Open, a
//! click and a dialog only the window answers start the window instead, the dialog told of once.

use std::sync::{Arc, Mutex};

use super::*;
use crate::Opens;

/// What the system was asked: each notification with buttons (its id, its buttons' ids, its
/// text), the titles of those without, and the windows started.
#[derive(Default)]
struct Seen {
    shown: Vec<(u64, Vec<String>, String)>,
    plain: Vec<String>,
    opened: Vec<Opens>,
    pressed: Vec<(u64, String)>,
    clicked: Option<Option<mailcraft_engine::model::MessageKey>>,
}

type Shared = Arc<Mutex<Seen>>;

/// Services whose notifications the test presses; `windowless`: work in the background's.
struct Notified {
    seen: Shared,
    windowless: bool,
}

impl crate::Services for Notified {
    stub_services!();
    fn notify(&mut self, title: &str, _body: &str) {
        self.seen.lock().unwrap().plain.push(title.to_string());
    }
    fn notify_mail(&mut self, _wake: &egui::Context, n: &crate::MailNotice<'_>) {
        let buttons = n.buttons.iter().map(|(id, _)| (*id).to_string()).collect();
        self.seen.lock().unwrap().shown.push((n.id, buttons, n.body.to_string()));
    }
    fn notices_pressed(&mut self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.seen.lock().unwrap().pressed)
    }
    fn notification_clicked(&mut self) -> Option<Option<mailcraft_engine::model::MessageKey>> {
        self.seen.lock().unwrap().clicked.take()
    }
    fn windowless(&self) -> bool {
        self.windowless
    }
    fn open_window(&mut self, opens: &Opens) -> bool {
        if self.windowless {
            self.seen.lock().unwrap().opened.push(opens.clone());
        }
        self.windowless
    }
}

/// The app ready for MailCraft's AI, its notifications the test's.
fn notified(name: &str, windowless: bool) -> (MailApp, egui::Context, Shared) {
    let (mut a, ctx) = ready(name);
    let seen = Shared::default();
    a.services = Box::new(Notified { seen: seen.clone(), windowless });
    (a, ctx, seen)
}

/// Automation `name` run now, its model proposing `tools`: its chat, once its notification has
/// been shown (that notification's id, buttons and text).
fn proposes(
    a: &mut MailApp,
    ctx: &egui::Context,
    seen: &Shared,
    name: &str,
    tools: &[(&str, serde_json::Value)],
) -> (String, (u64, Vec<String>, String)) {
    a.run("automation.save", json!({"name": name, "job": "Tidy the Inbox", "when": {"kind": "daily", "at": "08:00"}}));
    a.run("automation.run", json!({"name": name}));
    let list = a.session.run("automation.list", &json!({})).unwrap();
    let chat = list["automations"].as_array().unwrap().iter().find(|x| x["name"] == name).unwrap()["last"]["chat"].as_str().unwrap().to_string();
    answers(a, &chat, "", tools);
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    let shown = seen.lock().unwrap().shown.last().cloned().expect("its notification");
    (chat, shown)
}

/// A move proposed alone: Approve and Open, its line said; Approve moves the message, as its
/// card's Approve does.
#[test]
fn a_low_risk_change_is_approved_from_its_notification() {
    let (mut a, ctx, seen) = notified("notified-approve", false);
    let m = a.session.list.first().cloned().expect("the sample's mail");
    let (chat, (id, buttons, body)) =
        proposes(&mut a, &ctx, &seen, "Tidy", &[("move_messages", json!({"ids": [m.key.to_id()], "folder": "archive"}))]);
    assert_eq!(buttons, ["approve", "open"]);
    assert!(body.contains("Move") && body.contains("Archive"), "its line: {body}");
    assert!(a.session.list.iter().any(|x| x.key == m.key), "nothing moved before it's approved");
    let told = |a: &MailApp| a.session.notices.iter().filter(|n| n.text.starts_with("While MailCraft was closed")).count();
    a.proposed_while_closed(&[(chat.clone(), 1)]);
    assert_eq!(told(&a), 1, "the window opening tells of what waits");
    seen.lock().unwrap().pressed.push((id, "approve".into()));
    frame(&ctx, &mut a, vec![]);
    assert!(!a.session.list.iter().any(|x| x.key == m.key), "approved: moved");
    assert!(a.session.notice_proposals(&chat).is_empty(), "nothing waits");
    assert!(!a.ui.notices.iter().any(|(n, _)| *n == id), "it answered: its buttons are let go");
    a.proposed_while_closed(&[(chat.clone(), 1)]);
    assert_eq!(told(&a), 1, "approved from its notification, it isn't told of again");
    // Pressed again (a stale notification): nothing more happens.
    seen.lock().unwrap().pressed.push((id, "approve".into()));
    frame(&ctx, &mut a, vec![]);
}

/// A delete among what a run proposed: Open alone, and Approve, were it pressed, approves
/// nothing (asked again, it's not for a notification). Open shows the chat in the window; with
/// none here, it starts the window at the chat.
#[test]
fn a_run_with_anything_else_is_opened_not_approved() {
    let (mut a, ctx, seen) = notified("notified-open", false);
    let m = a.session.list.first().cloned().expect("the sample's mail");
    let tools = [("mark_messages", json!({"ids": [m.key.to_id()], "flagged": true})), ("delete_messages", json!({"ids": [m.key.to_id()]}))];
    let (chat, (id, buttons, body)) = proposes(&mut a, &ctx, &seen, "Tidy", &tools);
    assert_eq!(buttons, ["open"]);
    assert!(body.contains('\n'), "a line each: {body}");
    a.proposed_while_closed(&[(chat.clone(), 2), ("gone".into(), 3)]);
    let said = a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert_eq!(said, "While MailCraft was closed, automations proposed 2 changes for you to approve, in MailCraft's AI.", "what still waits");
    seen.lock().unwrap().pressed.push((id, "approve".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.notice_proposals(&chat).len(), 2, "nothing approved");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "the chat is opened instead");
    a.ui.assistant.show_chat(None);
    seen.lock().unwrap().pressed.push((id, "open".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "Open shows it");
    assert!(a.session.prefs.assistant_pane.shown);

    // With no window here: Open starts the window at the chat.
    let (mut a, ctx, seen) = notified("notified-open-windowless", true);
    let m = a.session.list.first().cloned().expect("the sample's mail");
    let (chat, (id, buttons, _)) = proposes(&mut a, &ctx, &seen, "Tidy", &[("delete_messages", json!({"ids": [m.key.to_id()]}))]);
    assert_eq!(buttons, ["open"]);
    seen.lock().unwrap().pressed.push((id, "open".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(seen.lock().unwrap().opened, [Opens::Proposed { chat, calls: vec!["call_0".into()] }], "at what it told of");
}

/// With no window here, a dialog only the window answers is told of once, a kind at a time,
/// however many passes it waits; a click on that notification starts the window.
#[test]
fn with_no_window_a_dialog_is_told_once_and_a_click_starts_the_window() {
    let (mut a, ctx, seen) = notified("notified-needs-you", true);
    let pass = |a: &mut MailApp| {
        let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| a.logic(ctx));
    };
    a.ui.dialog = Some(crate::Dialog::AutoArchiveDue);
    for _ in 0..3 {
        pass(&mut a);
    }
    let needs = |seen: &Shared| seen.lock().unwrap().plain.iter().filter(|t| *t == "MailCraft needs you").count();
    assert_eq!(needs(&seen), 1, "once: {:?}", seen.lock().unwrap().plain);
    a.ui.dialog = Some(crate::Dialog::Categories);
    pass(&mut a);
    a.ui.dialog = Some(crate::Dialog::AutoArchiveDue);
    pass(&mut a);
    assert_eq!(needs(&seen), 2, "another kind, once");
    seen.lock().unwrap().clicked = Some(None);
    pass(&mut a);
    assert_eq!(seen.lock().unwrap().opened, [Opens::Window]);
    // The window here comes forward itself, and tells of nothing.
    let (mut a, _, seen) = notified("notified-needs-you-window", false);
    a.ui.dialog = Some(crate::Dialog::AutoArchiveDue);
    let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| a.logic(ctx));
    assert_eq!(needs(&seen), 0);
}

/// With no window here, a new-mail notification's Reply starts the window to write the answer
/// (`--cmd ui.reply`), not only to show the message; nothing is written here.
#[test]
fn with_no_window_reply_starts_the_window_to_answer() {
    let (mut a, ctx, seen) = notified("notified-reply-windowless", true);
    let m = a.session.list.first().map(|m| (**m).clone()).expect("the sample's mail");
    a.session.new_mail = vec![m.clone()];
    frame(&ctx, &mut a, vec![]);
    let (id, buttons, _) = seen.lock().unwrap().shown.last().cloned().expect("its notification");
    assert!(buttons.iter().any(|b| b == "reply"), "{buttons:?}");
    seen.lock().unwrap().pressed.push((id, "reply".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(seen.lock().unwrap().opened, [Opens::Reply(m.key)]);
    assert!(a.session.compose.is_none());
}

/// An open loop that comes to need the person is told of with Open alone (its message is never
/// approved from a notification, decision 7); Open, and a click, show it in Open loops, its card
/// brought into view. With no window here, they start the window at the loop.
#[test]
fn an_open_loops_notification_opens_it_in_open_loops() {
    use mailcraft_engine::loops::{Asked, CreatedBy, LoopItem, LoopState};
    let waiting = |n: u32| {
        let new = LoopItem::new(format!("l{n:010x}"), "Get the storyboard signed off", "sample", "me@sample.example", CreatedBy::Person, 1);
        let asked = Asked { to: vec!["dana@client.example".into()], subject: "Storyboard".into(), ..Asked::default() };
        LoopItem { state: LoopState::AwaitingApproval { chat: "c1".into(), call: "k1".into() }, asked: Some(asked), ..new }
    };
    for windowless in [false, true] {
        let (mut a, ctx, seen) = notified(&format!("notified-loop-{windowless}"), windowless);
        a.session.loop_keep_for_tests(waiting(1)).unwrap();
        frame(&ctx, &mut a, vec![]);
        let (id, buttons, body) = seen.lock().unwrap().shown.last().cloned().expect("told of");
        assert_eq!((buttons, body.as_str()), (vec!["open".to_string()], "Get the storyboard signed off"));
        seen.lock().unwrap().pressed.push((id, "open".into()));
        frame(&ctx, &mut a, vec![]);
        if windowless {
            assert_eq!(seen.lock().unwrap().opened, [Opens::Loop("l0000000001".into())]);
        } else {
            assert_eq!(a.session.view, mailcraft_engine::View::Loops);
            assert_eq!(a.ui.loop_shown, None, "brought into view once");
        }
    }
}

/// Open, on a notification of what a run proposed, lands on the very change that still waits:
/// its card, in its chat. One of the two decided since, it's the other's card; both decided, the
/// chat is shown and it's said that it was decided already (fork issue 187).
#[test]
fn open_lands_on_the_change_that_still_waits_or_says_it_was_decided() {
    let (mut a, ctx, seen) = notified("notified-exact", false);
    let m = a.session.list.first().cloned().expect("the sample's mail");
    let tools = [("mark_messages", json!({"ids": [m.key.to_id()], "flagged": true})), ("delete_messages", json!({"ids": [m.key.to_id()]}))];
    let (chat, (id, _, _)) = proposes(&mut a, &ctx, &seen, "Tidy", &tools);
    let calls = ["call_0".to_string(), "call_1".to_string()];
    a.ui.assistant.show_chat(None);
    a.show_proposed(&chat, &calls);
    assert_eq!(a.ui.assistant.card_shown, Some((chat.clone(), "call_0".to_string())), "the first that waits");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()));
    // The first declined from the window meanwhile: the other's card.
    a.run("assistant.decide", json!({"chat": chat, "call": "call_0", "approve": false}));
    a.show_proposed(&chat, &calls);
    assert_eq!(a.ui.assistant.card_shown, Some((chat.clone(), "call_1".to_string())), "what still waits");
    // Both decided: the notification's Open shows the chat, and says so.
    a.run("assistant.decide", json!({"chat": chat, "call": "call_1", "approve": false}));
    a.ui.assistant.show_chat(None);
    a.ui.assistant.card_shown = None;
    seen.lock().unwrap().pressed.push((id, "open".into()));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "its chat");
    assert_eq!(a.ui.assistant.card_shown, None);
    assert!(a.session.notices.iter().any(|n| n.text == "That was already decided"), "{:?}", a.session.notices.last().map(|n| n.text.clone()));
}

/// Runs that only answered, ended together, are told of in one notification that names them;
/// one that proposes a change beside them keeps its own, with its buttons.
#[test]
fn runs_that_only_answered_are_told_of_together() {
    let (mut a, ctx, seen) = notified("notified-grouped", false);
    let m = a.session.list.first().cloned().expect("the sample's mail");
    let mut chats = Vec::new();
    for name in ["Morning sort", "Evening sort", "Tidy"] {
        a.run("automation.save", json!({"name": name, "job": "Look at the Inbox", "when": {"kind": "daily", "at": "08:00"}}));
        a.run("automation.run", json!({"name": name}));
        let list = a.session.run("automation.list", &json!({})).unwrap();
        let chat = list["automations"].as_array().unwrap().iter().find(|x| x["name"] == name).unwrap()["last"]["chat"].as_str().unwrap().to_string();
        chats.push(chat);
    }
    answers(&mut a, &chats[0], "Nothing new this morning.", &[]);
    answers(&mut a, &chats[1], "Nothing new this evening.", &[]);
    answers(&mut a, &chats[2], "", &[("move_messages", json!({"ids": [m.key.to_id()], "folder": "archive"}))]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let shown = seen.lock().unwrap().shown.clone();
    let plain: Vec<&str> = shown.iter().filter(|(_, buttons, _)| buttons.is_empty()).map(|(_, _, body)| body.as_str()).collect();
    assert_eq!(plain, ["Morning sort, Evening sort"], "one for the two that answered: {shown:?}");
    assert_eq!(
        shown.iter().filter(|(_, buttons, _)| buttons.contains(&"approve".to_string())).count(),
        1,
        "the change proposed, on its own: {shown:?}"
    );
}
