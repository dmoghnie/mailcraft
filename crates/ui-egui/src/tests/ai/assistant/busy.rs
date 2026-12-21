//! A reply under way, as the chat pane says it: one status over the box (what it's doing, its
//! steps against its chat's limit, how long, what's queued) with Stop, never a second one in
//! the chat; Steer and Queue in Send's place while it answers; the context line compact, its
//! figures in its details; and a proposal's buttons in one order, red where it deletes.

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
    assert!(statuses(&ctx, &mut a).is_empty() && !has(&t, "Stop") && !has(&t, "Thinking…"), "{t:?}");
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

/// A proposal's card has Approve then Decline, each as tall as the pane's other controls;
/// Approve is red where the change deletes, the accent otherwise.
#[test]
fn a_proposals_buttons_are_in_one_order_and_red_where_it_deletes() {
    let (mut a, ctx) = ready("assistant-card-buttons");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let m = a.session.list.first().cloned().unwrap();
    let red = egui::Color32::from_rgb(0xC4, 0x2B, 0x1C);
    for (tool, input, danger) in
        [("move_messages", json!({"ids": [m.key.to_id()], "folder": "archive"}), false), ("delete_messages", json!({"ids": [m.key.to_id()]}), true)]
    {
        answers(&mut a, &chat, "", &[(tool, input)]);
        settle(&ctx, &mut a);
        let size = windows::layout::SIZE.with(std::cell::Cell::get);
        let nodes = named(&ctx, &mut a, size);
        let rect = |name: &str| nodes.iter().find(|n| n.name() == Some(name)).and_then(|n| n.rect).unwrap_or_else(|| panic!("{name}"));
        let (approve, decline) = (rect("Approve"), rect("Decline"));
        assert!(approve.right() <= decline.left() && (approve.center().y - decline.center().y).abs() < 1.0, "{tool}: Approve first");
        assert!((approve.height() - crate::sizes::PANE_CONTROL_H).abs() < 0.5, "{tool}: a pane's control: {approve:?}");
        let out = sized_frame(&ctx, &mut a, size, vec![]);
        let filled_red = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == red && r.rect.contains(approve.center())));
        assert_eq!(filled_red, danger, "{tool}");
        click_named(&ctx, &mut a, "Decline");
        settle(&ctx, &mut a);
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
