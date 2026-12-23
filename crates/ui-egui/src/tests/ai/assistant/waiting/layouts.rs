//! Review across the assistant's layouts (fork issue 192): the rail comes at 900 points of room
//! and goes at 899, and what was selected, written and shown is the same either side, each
//! decision with its buttons once; the narrow pane's banner says how many wait, the most
//! pressing first, with nothing cut in long German and mixed-direction text, and leads into the
//! whole list and back from the keyboard.
use egui::accesskit::Role;

use super::super::chat::layout_findings;
use super::*;

/// Frames in a window `width` wide from now on.
fn wide(ctx: &egui::Context, a: &mut MailApp, width: f32) {
    windows::layout::SIZE.with(|s| s.set(egui::vec2(width, 800.0)));
    settle(ctx, a);
}

/// Where the assistant's chat is drawn.
fn pane(a: &MailApp) -> egui::Rect {
    a.ui.panes.iter().find(|(p, _)| *p == crate::Pane::Assistant).map(|(_, r)| *r).expect("the assistant shown")
}

/// How many controls a screen reader is told of as `name`.
fn named_so(ctx: &egui::Context, a: &mut MailApp, name: &str) -> usize {
    nodes(ctx, a).iter().filter(|n| n.name() == Some(name)).count()
}

/// The expanded assistant has its rail once it has 900 points, and its banner at 899. Either
/// side, going both ways: the decision selected stays selected (the chat shown's own has a row
/// in the rail alone; its row takes the keyboard again when the rail returns), the chat shown
/// and what's being written stay, and each decision has its buttons once.
#[test]
fn the_rail_comes_at_900_points_and_the_review_is_as_it_was_either_side() {
    let _dressed = windows::layout::Dressed::new(egui::vec2(1280.0, 800.0), "");
    let rail = f32::from(*mailcraft_engine::ASSISTANT_WIDTH.start());
    assert_eq!(3.0 * rail, 900.0, "the room the rail asks for");
    let (mut a, ctx) = ready("decisions-192-threshold");
    a.run("assistant.pane", json!({"on": true}));
    let id = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("assistant.send", json!({"text": "Flag Zoe's mail"}));
    let other = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &other, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let shown = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &shown, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    a.ui.assistant.expanded = true;
    a.ui.assistant.draft = "And tell Sam".into();
    settle(&ctx, &mut a);
    // What the window has beside the assistant, measured with the rail there.
    assert!(has(&texts(&ctx, &mut a), "This chat"), "the rail, with room to spare");
    let beside = 1280.0 - (pane(&a).width() + rail);
    // The chat shown's own decision selected, its row (the rail's first) with the keyboard.
    next_decision(&ctx, &mut a);
    let own = listed_as(&a, &shown, "call_0");
    let selected = a.ui.assistant.route.selected.clone();
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some(own.as_str()), "the chat's own, listed first");
    for room in [899.0, 900.0, 899.0, 900.0] {
        wide(&ctx, &mut a, room + beside);
        let railed = room >= 900.0;
        assert_eq!(has(&texts(&ctx, &mut a), "This chat"), railed, "{room}: the rail");
        let own_room = if railed { room - rail } else { room };
        assert!((pane(&a).width() - own_room).abs() < 0.5, "{room}: the chat's own room is {own_room}: {:?}", pane(&a));
        assert_eq!(a.ui.assistant.route.selected, selected, "{room}: still selected");
        assert_eq!(a.ui.assistant.chat.as_deref(), Some(shown.as_str()), "{room}: the chat shown");
        assert_eq!(a.ui.assistant.draft, "And tell Sam", "{room}: what's being written");
        let once = [named_so(&ctx, &mut a, "Approve"), named_so(&ctx, &mut a, "Allow"), named_so(&ctx, &mut a, "Show in chat")];
        assert_eq!(once, [1, 1, 1], "{room}: the chat's own on its card, the other's in the list, each once");
        let rows = nodes(&ctx, &mut a).into_iter().filter(|n| n.role == Role::Button && n.label.as_deref() == Some(own.as_str())).count();
        assert_eq!(rows, usize::from(railed), "{room}: its row, in the rail alone");
        let keyboard = focused(&ctx, &mut a);
        assert_eq!(keyboard.as_deref() == Some(own.as_str()), railed, "{room}: the keyboard on its row where it has one: {keyboard:?}");
    }
}

/// The narrow pane, in German: the banner says how many wait, what an agent waits on first,
/// then a message to write whose line holds text from right to left, a file's name and an
/// amount, and an open loop with whom it writes to and for how long. Nothing is cut, each
/// button is whole within the pane, and Review all leads to the whole list with the keyboard
/// on the way back.
#[test]
fn the_narrow_banner_counts_what_waits_and_leads_to_the_whole_list_and_back() {
    let narrow = egui::vec2(800.0, 720.0);
    let _dressed = windows::layout::Dressed::new(narrow, "de");
    let (mut a, ctx) = ready("decisions-192-narrow");
    a.run("assistant.pane", json!({"on": true}));
    agents_ask(&mut a);
    a.run("assistant.send", json!({"text": "Write to Dana and chase her"}));
    let other = a.ui.assistant.chat.clone().unwrap();
    let write = json!({"to": "dana@client.example", "subject": "Rechnung فاتورة-٤٢.pdf über 1.250,00 € bis 31.12.", "body": "Anbei."});
    let start = json!({"goal": "Get the storyboard signed off", "account": "sample", "to": ["dana@client.example"], "subject": "Storyboard",
        "body": "Could you sign it off by Friday?", "follow_ups": 2, "days": 14});
    answers(&mut a, &other, "", &[("write_message", write), ("start_loop", start)]);
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.calendar"})), AgentAnswer::Asking(_)));
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Wartet auf Sie: 3"), "how many wait: {t:?}");
    // The rows, by what each needs next: the agent's ask over the chat's two.
    let row = |all: &[Named], next: &str| all.iter().find(|n| n.role == Role::Button && n.description.as_deref() == Some(next)).and_then(|n| n.rect);
    let all = nodes(&ctx, &mut a);
    let asked = row(&all, "Im Fenster der Anfrage beantworten").expect("the agent's ask");
    let written = row(&all, "Hier zulassen oder ablehnen").expect("the message");
    assert!(asked.top() < written.top(), "what an agent waits on comes first: {asked:?} {written:?}");
    assert!(row(&all, "Chat öffnen, um zu entscheiden").is_some(), "the loop, opened on its card");
    let cut = layout_findings(&ctx, &mut a);
    assert!(cut.is_empty(), "nothing cut or drawn over: {cut:?}");
    let room = pane(&a);
    // (The rows' buttons say what they answer; the asking window's, over the window's corner, don't.)
    let in_banner = |n: &&Named| match n.name() {
        Some("Zulassen" | "Ablehnen" | "Chat öffnen") => n.description.is_some(),
        Some("Alle prüfen") => true,
        _ => false,
    };
    assert!(all.iter().filter(in_banner).count() >= 4, "the banner's buttons");
    for button in all.iter().filter(in_banner) {
        let at = button.rect.expect("drawn");
        assert!(at.left() >= room.left() && at.right() <= room.right(), "{:?} whole within the pane: {at:?} in {room:?}", button.name());
    }
    // Into the whole list, and back with one key.
    click_named(&ctx, &mut a, "Alle prüfen");
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.expanded, "the whole list");
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some("Assistenten andocken"), "the keyboard on the way back");
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    settle(&ctx, &mut a);
    assert!(!a.ui.assistant.expanded, "back");
    assert!(has(&texts(&ctx, &mut a), "Wartet auf Sie: 3"));
}
