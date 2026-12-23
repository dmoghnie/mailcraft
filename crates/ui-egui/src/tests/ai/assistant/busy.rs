//! A reply under way, as the chat pane says it: one status over the box (what it's doing, its
//! steps against its chat's limit, how long, what's queued) with Stop, never a second one in
//! the chat; Steer and Queue in Send's place while it answers; the context line compact, its
//! figures in its details; and a proposal's buttons in one order, red and saying Delete where
//! it deletes, on a card as neutral as any other.

use super::*;
use egui::accesskit::Role;

/// What a screen reader is told is a status, by its label.
fn statuses(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    named(ctx, a, size).into_iter().filter(|n| n.role == Role::Status).filter_map(|n| n.label).collect()
}

/// How many of the strings drawn say `what`.
fn times(t: &[String], what: &str) -> usize {
    t.iter().filter(|x| x.contains(what)).count()
}

/// A few frames, for what changed to show; what's drawn then.
fn settle(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    texts(ctx, a)
}

/// While a reply runs, one status says what it's doing (thinking, then answering once text
/// comes, then its next question after a step), its steps of its chat's limit, with Stop; the
/// chat itself says it no more ("Answering…" was there too, a second spinner). Done, it goes.
#[test]
fn one_status_says_what_a_reply_does_with_its_steps_and_stop() {
    let (mut a, ctx) = ready("assistant-busy-one");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What did Zoe send?"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let t = settle(&ctx, &mut a);
    assert_eq!(statuses(&ctx, &mut a), ["Thinking…"], "one status: {t:?}");
    assert_eq!(times(&t, "Thinking…") + times(&t, "Answering…") + times(&t, "Working on it"), 1, "said once: {t:?}");
    assert!(has(&t, &format!("0 of {} steps", mailcraft_engine::STEPS_MOST)) && has(&t, "Stop"), "{t:?}");
    // Text comes: the status says it's answering; the text is in the chat, said once.
    let id = a.session.ai.assistant.asking(&chat).expect("asked");
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id, text: "The revised".into(), thinking: String::new() } });
    let t = settle(&ctx, &mut a);
    assert_eq!(statuses(&ctx, &mut a), ["Answering…"]);
    assert_eq!((times(&t, "Answering…"), times(&t, "The revised")), (1, 1), "{t:?}");
    // A step: its tools ran, and it's asked again, its step counted.
    answers(&mut a, &chat, "", &[("list_folders", json!({}))]);
    let t = settle(&ctx, &mut a);
    assert_eq!(statuses(&ctx, &mut a), ["Thinking…"], "{t:?}");
    assert!(has(&t, &format!("1 of {} steps", mailcraft_engine::STEPS_MOST)), "{t:?}");
    assert!(!t.iter().any(|x| x.starts_with("Working for")), "the trail doesn't say it again: {t:?}");
    answers(&mut a, &chat, "The revised frames are in.", &[]);
    let t = settle(&ctx, &mut a);
    // Its line is gone; what it came to is said to a screen reader, once.
    assert_eq!(statuses(&ctx, &mut a), ["Answered"], "{t:?}");
    assert!(!has(&t, "Stop") && !has(&t, "Thinking…"), "{t:?}");
}

/// What Steer and Queue say on hover and to a screen reader: what each does and its key. Enter
/// queues while a reply runs and Alt+Enter steers (owner decision, 2026-12-21: kept as it is).
fn keys_said(nodes: &[Named]) -> (String, String) {
    let said = |name: &str| nodes.iter().find(|n| n.name() == Some(name)).and_then(|n| n.description.clone()).unwrap_or_default();
    (said("Steer"), said("Queue"))
}

/// While it answers, Send gives way to Steer (the main button) and Queue, each saying its key;
/// Steer puts what's typed in at the next step, Queue keeps it for after the answer and the
/// status counts it; Enter queues and Alt+Enter steers, as before. Answered, Send is back.
#[test]
fn steer_and_queue_take_sends_place_while_it_answers() {
    let (mut a, ctx) = ready("assistant-busy-steer");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    frame(&ctx, &mut a, vec![]);
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let buttons = named(&ctx, &mut a, size);
    let called = |name: &str| buttons.iter().any(|n| n.name() == Some(name));
    assert!(called("Steer") && called("Queue") && !called("Send") && !called("Steer now"), "Steer and Queue, no Send");
    let (steer, queue) = keys_said(&buttons);
    assert!(steer.ends_with("· Alt+Enter"), "Steer says its key: {steer}");
    assert!(queue.ends_with("· Enter") && !queue.contains("Alt"), "Queue says its key: {queue}");
    let pending = |a: &MailApp| a.session.ai.assistant.chat(&chat).map(|c| c.pending.iter().map(|p| (p.text.clone(), p.queued)).collect::<Vec<_>>());
    a.ui.assistant.draft = "Only from Zoe".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Steer");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(pending(&a), Some(vec![("Only from Zoe".into(), false)]), "steered: at its next step");
    a.ui.assistant.draft = "Then archive them".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Queue");
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Queued: 1") && has(&t, "After its answer") && has(&t, "At its next step"), "{t:?}");
    // The keys, as before: Enter queues, Alt+Enter steers.
    for (text, keys, queued) in [("And Ana's", egui::Modifiers::NONE, true), ("Skip the newsletters", egui::Modifiers::ALT, false)] {
        a.ui.assistant.draft = text.into();
        a.ui.assistant.focus = true;
        frame(&ctx, &mut a, vec![]);
        frame(&ctx, &mut a, vec![key(egui::Key::Enter, keys)]);
        frame(&ctx, &mut a, vec![]);
        assert!(pending(&a).unwrap_or_default().contains(&(text.into(), queued)), "{text}: {:?}", pending(&a));
    }
    click_named(&ctx, &mut a, "Stop");
    frame(&ctx, &mut a, vec![]);
    let buttons = named(&ctx, &mut a, size);
    assert!(buttons.iter().any(|n| n.name() == Some("Send")) && !buttons.iter().any(|n| n.name() == Some("Steer")), "stopped: Send again");
}

/// What the chat takes of its model's window is a compact line beside Send ("≈1k of 29k ·
/// localhost:11434"), whole in the narrowest pane; its exact figures, the model and its address
/// are its description and, clicked, in a panel under it.
#[test]
fn the_context_line_is_compact_and_its_details_are_a_click_away() {
    let (mut a, ctx) = ready("assistant-context-line");
    a.run("assistant.pane", json!({"on": true, "width": f32::from(*mailcraft_engine::ASSISTANT_WIDTH.start())}));
    a.run("assistant.send", json!({"text": "What did Zoe send?"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    answers(&mut a, &chat, "The revised frames.", &[]);
    let t = settle(&ctx, &mut a);
    let line = t.iter().find(|x| x.ends_with(" of 29k · localhost:11434")).unwrap_or_else(|| panic!("the compact line: {t:?}"));
    assert!(line.starts_with('≈') && !line.contains('…'), "an estimate, whole: {line}");
    assert!(!has(&t, "Latest input"), "the sentence isn't drawn: {t:?}");
    click_named(&ctx, &mut a, line);
    let t = settle(&ctx, &mut a);
    for detail in ["Latest input: ≈", "/ 28,672 tokens", "Local · small", "small at localhost:11434", "http://localhost:11434/v1"] {
        assert!(has(&t, detail), "{detail}: {t:?}");
    }
}

/// The context line's panel opens from the keyboard (fork issue 193): the line is a button, and
/// Space on it shows the figures, the model and what the latest reply used.
#[test]
fn the_usage_detail_opens_from_the_keyboard() {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    let (mut a, ctx) = ready("assistant-usage-keys");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What did Zoe send?"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    answers(&mut a, &chat, "The revised frames.", &[]);
    let t = settle(&ctx, &mut a);
    let line = t.iter().find(|x| x.ends_with("· localhost:11434")).cloned().unwrap_or_else(|| panic!("the compact line: {t:?}"));
    assert!(!has(&t, "Latest input") && !has(&t, "Tokens read"), "closed: {t:?}");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let tree = sized_frame(&ctx, &mut a, size, vec![]).platform_output.accesskit_update.expect("AccessKit is on");
    let (id, _) = tree.nodes.iter().find(|(_, n)| n.label() == Some(line.as_str())).expect("the line is a button");
    let focus = egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Focus, target_node: *id, target_tree: TreeId::ROOT, data: None });
    frame(&ctx, &mut a, vec![focus]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Space, Modifiers::NONE)]);
    let t = settle(&ctx, &mut a);
    for detail in [
        "Latest input: ",
        "Local · small",
        "Usage",
        "Tokens read: ",
        "Cost not known: no prices are set for this model",
        "No cost limit for one reply",
    ] {
        assert!(has(&t, detail), "{detail}: {t:?}");
    }
}

/// What a reply used is folded under its steps: Usage, opened as any fold, says its model and
/// where that is, its tokens, its cost where priced, its limit and how long it waited on the
/// person apart from the time it worked (fork issue 193).
#[test]
fn a_replys_usage_is_folded_under_its_steps() {
    let (mut a, ctx) = ready("assistant-usage-fold");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Flag the first"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let id = a.session.list.first().map(|m| m.key.to_id()).expect("the sample's mail");
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    // The person decides a minute later: the reply waited on them that long.
    a.session.set_clock(a.session.clock.now + 60, 0);
    a.run("assistant.decide", json!({"chat": chat, "call": "call_0", "approve": true}));
    answers(&mut a, &chat, "Flagged.", &[]);
    let t = settle(&ctx, &mut a);
    let head = t.iter().find(|x| x.contains("1 step")).cloned().unwrap_or_else(|| panic!("the trail's line: {t:?}"));
    assert!(!has(&t, "Tokens written"), "folded: {t:?}");
    click_named(&ctx, &mut a, &head);
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Usage");
    // The fold opens over a few frames: its last line shows once it's open.
    settle(&ctx, &mut a);
    settle(&ctx, &mut a);
    let t = settle(&ctx, &mut a);
    for line in [
        "small at localhost:11434",
        "Tokens written: ",
        "Cost not known: no prices are set for this model",
        "No cost limit for one reply",
        "Waited for you for 1 min",
    ] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
}

/// A change's card says, folded, who is behind it: who asks, whom that one works for, and who
/// decides; then its reply's model and what it used (fork issue 193).
#[test]
fn a_changes_card_says_who_is_behind_it() {
    let (mut a, ctx) = ready("assistant-card-who");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Flag the first"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let id = a.session.list.first().map(|m| m.key.to_id()).expect("the sample's mail");
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Who and usage") && !has(&t, "Requested by"), "folded: {t:?}");
    click_named(&ctx, &mut a, "Who and usage");
    let t = settle(&ctx, &mut a);
    for line in ["Requested by: Assistant", "Working for: You", "Decision owner: You", "Local · small", "Tokens read: "] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
}

/// A token count in a few figures, the decimal sign the language's.
#[test]
fn token_counts_are_short() {
    use crate::panes::assistant::short_tokens as short;
    assert_eq!([short(999), short(29_819), short(114_688), short(1_048_576)], ["999", "30k", "115k", "1.0M"]);
    crate::i18n::set_current(crate::i18n::Lang::from_code("de").expect("German"));
    let german = short(1_250_000);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    assert_eq!(german, "1,3M");
}

/// A proposal's card has its main button then Decline, each as tall as the pane's other
/// controls. The main button is Approve, in the accent; where the change deletes it's red and
/// says what it does: Delete, with how many when several (owner decision, 2026-12-21).
#[test]
fn a_proposals_buttons_are_in_one_order_and_red_where_it_deletes() {
    let (mut a, ctx) = ready("assistant-card-buttons");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let ids: Vec<String> = a.session.list.iter().take(3).map(|m| m.key.to_id()).collect();
    assert_eq!(ids.len(), 3, "the sample's mail");
    let red = egui::Color32::from_rgb(0xC4, 0x2B, 0x1C);
    for (tool, input, main, danger) in [
        ("move_messages", json!({"ids": [ids[0]], "folder": "archive"}), "Approve", false),
        ("delete_messages", json!({"ids": [ids[0]]}), "Delete", true),
        ("delete_messages", json!({"ids": ids}), "Delete 3", true),
    ] {
        answers(&mut a, &chat, "", &[(tool, input)]);
        settle(&ctx, &mut a);
        let size = windows::layout::SIZE.with(std::cell::Cell::get);
        let nodes = named(&ctx, &mut a, size);
        let rect = |name: &str| nodes.iter().find(|n| n.name() == Some(name)).and_then(|n| n.rect).unwrap_or_else(|| panic!("{name}: {tool}"));
        let decline = rect("Decline");
        // The card's own button of that name: the ribbon has a Delete too, and the card's title says it.
        let beside =
            |n: &&Named| n.role == Role::Button && n.name() == Some(main) && n.rect.is_some_and(|r| (r.center().y - decline.center().y).abs() < 1.0);
        let approve = nodes.iter().find(beside).and_then(|n| n.rect).unwrap_or_else(|| panic!("{tool}: {main} beside Decline"));
        assert_eq!(nodes.iter().any(|n| n.name() == Some("Approve")), !danger, "{tool}: a deletion's button says Delete, not Approve");
        assert!(approve.right() <= decline.left(), "{tool}: {main} first");
        assert!((approve.height() - crate::sizes::PANE_CONTROL_H).abs() < 0.5, "{tool}: a pane's control: {approve:?}");
        let out = sized_frame(&ctx, &mut a, size, vec![]);
        let filled_red = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == red && r.rect.contains(approve.center())));
        assert_eq!(filled_red, danger, "{tool}");
        click_named(&ctx, &mut a, "Decline");
        settle(&ctx, &mut a);
    }
    // In German too, with the number where German puts it.
    answers(&mut a, &chat, "", &[("delete_messages", json!({"ids": ids}))]);
    a.ui.language = "de".into();
    let t = settle(&ctx, &mut a);
    crate::i18n::set_current(crate::i18n::Lang::EN);
    assert!(t.iter().any(|x| x == "3 löschen"), "{t:?}");
}

/// The colour a text shape is drawn in.
fn ink_of(t: &egui::epaint::TextShape) -> egui::Color32 {
    let own = t.galley.job.sections.first().map(|x| x.format.color).filter(|c| *c != egui::Color32::PLACEHOLDER);
    t.override_text_color.or(own).unwrap_or(t.fallback_color)
}

/// A card waiting for approval is neutral, light and dark: the fill and border every card has
/// (`Tokens::card`), never the selection's tint or an accent line, and "Needs your approval" in
/// the text's colour. The accent is on its one main button. Its words read on it at WCAG's
/// 4.5:1, its main button's on the accent too (owner decision, 2026-12-21).
#[test]
fn a_proposals_card_is_neutral_with_the_accent_on_its_main_button_alone() {
    let (mut a, ctx) = ready("assistant-card-neutral");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let m = a.session.list.first().cloned().unwrap();
    answers(&mut a, &chat, "", &[("move_messages", json!({"ids": [m.key.to_id()], "folder": "archive"}))]);
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    for dark in [false, true] {
        a.ui.dark = Some(dark);
        settle(&ctx, &mut a);
        let t = a.ui.tokens;
        assert_eq!(t.dark, dark);
        let size = windows::layout::SIZE.with(std::cell::Cell::get);
        let out = sized_frame(&ctx, &mut a, size, vec![]);
        let nodes = named_in(&out);
        let approve = nodes.iter().find(|n| n.name() == Some("Approve")).and_then(|n| n.rect).expect("Approve");
        let rects: Vec<&egui::epaint::RectShape> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.rect.contains(approve.center()) => Some(r),
                _ => None,
            })
            .collect();
        // The card: the smallest box round the button that isn't the button itself.
        let card = rects
            .iter()
            .filter(|r| r.rect.width() > approve.width() * 2.0 && r.stroke.width > 0.0)
            .min_by(|x, y| x.rect.area().total_cmp(&y.rect.area()))
            .unwrap_or_else(|| panic!("dark={dark}: the card's box"));
        assert_eq!((card.fill, card.stroke.color), (t.chrome, t.border), "dark={dark}: a card's fill and border, as `Tokens::card` gives them");
        assert_eq!((card.fill, card.stroke), t.card(), "dark={dark}");
        assert!(!rects.iter().any(|r| r.fill == t.accent_soft || r.stroke.color == t.accent), "dark={dark}: no accent tint or line round it");
        let accents: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == t.accent && card.rect.contains_rect(r.rect) => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(accents.len(), 1, "dark={dark}: the accent on one button: {accents:?}");
        assert!(accents[0].contains(approve.center()), "dark={dark}: the main button");
        let inks: Vec<(String, egui::Color32)> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(x) if card.rect.contains(x.pos) => Some((x.galley.job.text.clone(), ink_of(x))),
                _ => None,
            })
            .collect();
        let ink = |text: &str| inks.iter().find(|(said, _)| said == text).map(|(_, c)| *c).unwrap_or_else(|| panic!("{text}: {inks:?}"));
        assert_eq!(ink("Needs your approval"), t.text, "dark={dark}: said in the text's colour");
        assert_eq!(ink("Approve"), t.on_accent, "dark={dark}");
        for (said, colour) in &inks {
            let ground = if said == "Approve" { t.accent } else { card.fill };
            let ratio = crate::theme::contrast(rgb(*colour), rgb(ground));
            assert!(ratio >= 4.5, "dark={dark}: {said:?} reads at {ratio:.2}:1 on its ground");
        }
        assert!(inks.len() >= 4, "dark={dark}: its title, state, line and buttons: {inks:?}");
    }
}

/// Scrolled back to read while the answer comes, the chat stays where it is (what's read keeps
/// its place) and Jump to latest shows over its foot; pressed, the chat is at its end again and
/// the button goes.
#[test]
fn scrolled_back_the_chat_stays_put_and_jump_to_latest_returns() {
    let (mut a, ctx) = ready("assistant-scroll-anchor");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Question 0"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let long = "A line of the answer that goes on for a while. ".repeat(12);
    for n in 1..8 {
        answers(&mut a, &chat, &format!("Answer {n}. {long}"), &[]);
        a.run("assistant.send", json!({"chat": chat, "text": format!("Question {n}")}));
    }
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Question 7") && !has(&t, "Jump to latest"), "at its end: {t:?}");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let stop = named(&ctx, &mut a, size).into_iter().find(|n| n.name() == Some("Stop")).and_then(|n| n.rect).expect("Stop");
    let over = egui::pos2(stop.center().x - 100.0, stop.top() - 200.0);
    for _ in 0..3 {
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 400.0),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        frame(&ctx, &mut a, vec![Event::PointerMoved(over), wheel]);
    }
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Jump to latest"), "scrolled back: {t:?}");
    let place =
        |ctx: &egui::Context, a: &mut MailApp| drawn_text(ctx, a, size).into_iter().find(|d| d.text.starts_with("Question 3")).map(|d| d.rect.top());
    let read = place(&ctx, &mut a).expect("an earlier question in view");
    let id = a.session.ai.assistant.asking(&chat).expect("asked");
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id, text: format!("Answer 8. {long}{long}"), thinking: String::new() } });
    settle(&ctx, &mut a);
    assert_eq!(place(&ctx, &mut a), Some(read), "what's read keeps its place as the answer comes");
    click_named(&ctx, &mut a, "Jump to latest");
    let t = settle(&ctx, &mut a);
    assert!(!has(&t, "Jump to latest") && has(&t, "Answer 8."), "at its end again: {t:?}");
}
