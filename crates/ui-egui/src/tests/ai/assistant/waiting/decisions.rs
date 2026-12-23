//! Decisions taken together and counted once (fork issues 184 and 185): a chat's Approve all and
//! Decline all each say how many they take and send exactly that set; what changed since a set
//! was shown is skipped and said; and what waits is one number, the chat shown's cards in it,
//! in the banner, the rail and Activity.
use mailcraft_engine::RunState::{Declined, Done, Proposed};

use super::*;

/// A chat, shown, proposing two moves, a delete and an open loop: its id.
fn two_moves_a_delete_and_a_loop(a: &mut MailApp) -> String {
    let ids: Vec<String> = a.session.list.iter().take(3).map(|m| m.key.to_id()).collect();
    a.run("assistant.send", json!({"text": "Tidy up and chase Dana"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let start = json!({"goal": "Get the storyboard signed off", "account": "sample", "to": ["dana@client.example"], "subject": "Storyboard",
        "body": "Could you sign it off by Friday?"});
    answers(
        a,
        &chat,
        "",
        &[
            ("move_messages", json!({"ids": [ids[0]], "folder": "archive"})),
            ("move_messages", json!({"ids": [ids[1]], "folder": "archive"})),
            ("delete_messages", json!({"ids": [ids[2]]})),
            ("start_loop", start),
        ],
    );
    chat
}

/// One chat with two moves, a delete and a loop: Approve all says 2 and Decline all 3 (the loop
/// is declined with the rest, never approved with it), each sends exactly the set the engine
/// lists for it, by call, and what came of it is said under them, with Undo for what was made.
/// Approve all counted the delete and sent no set at all: whatever waited by then was decided.
#[test]
fn approve_all_and_decline_all_send_the_set_they_count() {
    for approve in [true, false] {
        let (mut a, ctx) = ready("decisions-184-chat-set");
        a.run("assistant.pane", json!({"on": true}));
        let chat = two_moves_a_delete_and_a_loop(&mut a);
        a.ui.assistant.expanded = true;
        settle(&ctx, &mut a);
        let shown: Vec<(String, String)> =
            a.ui.assistant.review.items.iter().filter(|i| i.chat == chat && i.together(approve)).map(|i| (i.chat.clone(), i.call.clone())).collect();
        let t = texts(&ctx, &mut a);
        assert!(has(&t, "Approve all 2") && has(&t, "Decline all 3"), "each says how many it takes: {t:?}");
        for why in ["Deletes: decided on its own", "Starts an open loop: approved on its own"] {
            assert!(has(&t, why), "{why}: {t:?}");
        }
        click_named(&ctx, &mut a, if approve { "Approve all 2" } else { "Decline all 3" });
        settle(&ctx, &mut a);
        let batch = a.ui.assistant.picked.batch.clone().expect("what came of it");
        assert_eq!((&batch.sent, &batch.applied), (&shown, &shown), "approve={approve}: the set shown is the set sent, and decided");
        let state = |a: &MailApp, call: &str| a.session.ai.assistant.chat(&chat).and_then(|c| c.run(call)).map(|r| r.state);
        let (moved, started) = if approve { (Done, Proposed) } else { (Declined, Declined) };
        let now = [state(&a, "call_0"), state(&a, "call_1"), state(&a, "call_2"), state(&a, "call_3")];
        assert_eq!(now, [Some(moved), Some(moved), Some(Proposed), Some(started)], "approve={approve}");
        let said = if approve { "Approved: 2 · Still waiting: 2" } else { "Declined: 3 · Still waiting: 1" };
        let t = texts(&ctx, &mut a);
        assert!(has(&t, said), "{said}: {t:?}");
        if approve {
            click_named(&ctx, &mut a, &format!("Undo: {said}"));
            settle(&ctx, &mut a);
            let undone = |call: &str| a.session.ai.assistant.chat(&chat).and_then(|c| c.run(call)).is_some_and(|r| r.undone);
            assert!(undone("call_0") && undone("call_1"), "undone from where it was decided");
        }
    }
}

/// A set shown in the review inbox, one of it declined elsewhere before the set is sent: the
/// rest is approved, and the one that no longer waits is said skipped, with why.
#[test]
fn what_was_decided_since_a_set_was_shown_is_said_skipped() {
    let (mut a, ctx) = ready("decisions-184-skipped");
    a.run("assistant.pane", json!({"on": true}));
    let ids: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    let mut chats = Vec::new();
    for (asked, id) in ["Flag Zoe's mail", "Flag Sam's mail"].iter().zip(&ids) {
        a.run("assistant.send", json!({"text": asked}));
        let chat = a.ui.assistant.chat.clone().unwrap();
        answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
        chats.push(chat);
    }
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let gone = listed_as(&a, &chats[0], "call_0");
    let set: Vec<(String, String)> = chats.iter().map(|c| (c.clone(), "call_0".to_string())).collect();
    a.run("assistant.decide", json!({"chat": chats[0], "call": "call_0", "approve": false}));
    a.act(crate::Action::Decision(crate::panes::assistant::ToDecision::Together { chat: None, items: set.clone(), approve: true }));
    settle(&ctx, &mut a);
    let batch = a.ui.assistant.picked.batch.clone().expect("what came of it");
    assert_eq!(batch.sent, set);
    assert_eq!(batch.applied, [(chats[1].clone(), "call_0".to_string())]);
    assert_eq!(batch.skipped, [(gone.clone(), "No longer waiting")]);
    let state = |chat: &str| a.session.ai.assistant.chat(chat).and_then(|c| c.run("call_0")).map(|r| r.state);
    assert_eq!((state(&chats[0]), state(&chats[1])), (Some(Declined), Some(Done)));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Approved: 1 · Skipped: 1 · Still waiting: 0") && has(&t, &format!("{gone} · No longer waiting")), "{t:?}");
}

/// How many decisions Activity says wait.
fn in_activity(a: &MailApp) -> Option<String> {
    a.ui.activity.current.needs.iter().find(|p| p.key == "review").map(|p| p.title.clone())
}

/// What the assistant draws and names, docked (its banner) and expanded (its rail).
fn both(ctx: &egui::Context, a: &mut MailApp) -> [(Vec<String>, Vec<Named>); 2] {
    [false, true].map(|expanded| {
        a.ui.assistant.expanded = expanded;
        settle(ctx, a);
        (texts(ctx, a), nodes(ctx, a))
    })
}

/// What waits is one number, wherever it's said: nothing; one change in the chat shown (its
/// card's Approve and Decline the only buttons for it, its row leading there: no longer
/// "Nothing waits for you" beside a card that waits); that and another chat's; then one
/// declined from elsewhere while the list is open, and the last approved on its card.
#[test]
fn what_waits_is_one_count_with_the_chat_showns_in_the_banner_the_rail_and_activity() {
    let (mut a, ctx) = ready("decisions-185-count");
    a.run("assistant.pane", json!({"on": true}));
    let id = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    let count = |nodes: &[Named], name: &str| nodes.iter().filter(|n| n.name() == Some(name)).count();
    // Nothing waits.
    let [(docked, _), (expanded, _)] = both(&ctx, &mut a);
    assert!(!has(&docked, "Waiting for you") && has(&expanded, "Nothing waits for you"), "{docked:?} {expanded:?}");
    assert_eq!(in_activity(&a), None);
    // One, in the chat shown.
    a.run("assistant.send", json!({"text": "Flag Zoe's mail"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &first, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    for (expanded, (t, named)) in [false, true].into_iter().zip(both(&ctx, &mut a)) {
        for line in ["Waiting for you: 1", "In this chat", "No other requests"] {
            assert_eq!(has(&t, line), expanded, "expanded={expanded}: {line}: {t:?}");
        }
        assert!(!has(&t, "Nothing waits for you"), "expanded={expanded}: {t:?}");
        let controls =
            [count(&named, "Approve"), count(&named, "Decline"), count(&named, "Allow"), count(&named, "Deny"), count(&named, "Show in chat")];
        assert_eq!(controls, [1, 1, 0, 0, usize::from(expanded)], "expanded={expanded}: decided on its card alone, which the rail's row leads to");
    }
    assert_eq!(in_activity(&a).as_deref(), Some("Waiting for you: 1"));
    // And one in another chat.
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let second = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &second, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    for (said, (t, named)) in ["docked", "expanded"].iter().zip(both(&ctx, &mut a)) {
        assert!(has(&t, "Waiting for you: 2") && has(&t, "In this chat") && !has(&t, "No other requests"), "{said}: {t:?}");
        let task = |n: &&Named| n.role == egui::accesskit::Role::Button && n.label.as_deref() == Some("Add the task “Review the agenda”");
        assert_eq!(named.iter().filter(task).count(), usize::from(*said == "expanded"), "{said}: a row in the rail, one line in the banner");
        let controls = [count(&named, "Approve"), count(&named, "Allow"), count(&named, "Deny"), count(&named, "Show in chat")];
        assert_eq!(controls, [1, 1, 1, 1], "{said}: each decided in one place");
    }
    assert_eq!(in_activity(&a).as_deref(), Some("Waiting for you: 2"));
    // The other chat's declined from elsewhere, the list open.
    a.run("assistant.decide", json!({"chat": first, "call": "call_0", "approve": false}));
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting for you: 1") && has(&t, "No other requests"), "{t:?}");
    assert_eq!(in_activity(&a).as_deref(), Some("Waiting for you: 1"));
    // The last, approved on its card.
    click_named(&ctx, &mut a, "Approve");
    settle(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), "Nothing waits for you"));
    assert_eq!(in_activity(&a), None);
}

/// Show in chat, on the row of the chat shown's change, brings its card into view; another
/// chat's row, pressed, opens that chat at its card.
#[test]
fn a_row_leads_to_its_card() {
    let (mut a, ctx) = ready("decisions-185-card");
    a.run("assistant.pane", json!({"on": true}));
    let id = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("assistant.send", json!({"text": "Flag Zoe's mail"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &first, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Show in chat");
    assert_eq!(a.ui.assistant.card_shown, Some((first.clone(), "call_0".to_string())), "asked for");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.card_shown, None, "brought into view, once");
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(first.as_str()));
    // From another chat: its row opens the first at its card.
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    settle(&ctx, &mut a);
    let what = listed_as(&a, &first, "call_0");
    let row = nodes(&ctx, &mut a).into_iter().find(|n| n.role == egui::accesskit::Role::Button && n.label.as_deref() == Some(what.as_str()));
    click(&ctx, &mut a, row.and_then(|n| n.centre()).expect("its row"));
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(first.as_str()), "opened");
    assert!(has(&texts(&ctx, &mut a), "Approve"), "its card, to decide on");
}

/// A new chat says how its changes are asked as things are set, not that nothing changes
/// unasked whatever the rules (fork issue 188); and where a reply may reach is named, in the
/// rail and, folded, in the narrow pane: its model, the web, its browser, the model its
/// helpers ask and the MCP servers turned on.
#[test]
fn a_new_chat_says_how_its_changes_are_asked_and_where_a_reply_may_reach() {
    let (mut a, ctx) = ready("decisions-188-destinations");
    a.run("assistant.pane", json!({"on": true}));
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Each change waits for your approval") && !has(&t, "Nothing changes until you approve it"), "{t:?}");
    assert!(has(&t, "This chat"), "where it may reach, folded: {t:?}");
    a.session.run("assistant.allow", &json!({"action": "flag", "accounts": "all"})).unwrap();
    a.session.prefs.ai.web_search = Some(mailcraft_engine::model::WebProvider::Brave);
    settle(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), "What you always allow is done at once, with Undo; the rest waits for your approval"));
    a.ui.assistant.expanded = true;
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    for line in ["Web", "Search through Brave Search", "Helpers", "MCP servers", "None", "Local · small at localhost:11434"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
}
