//! UI tests (fork issue 189): where the work on a conversation stands, over its mail in the
//! reading pane. The loop that follows it says its goal, where it stands, who acts next, its
//! deadline, and whether the work goes on with MailCraft closed (as this copy has work in the
//! background, or hasn't); it's paused, resumed, marked done and reopened from there, its held
//! message cancelled, and shown in Open loops. A commitment found in the conversation is turned
//! into a loop from there. The plan its chat's model wrote is listed with each step proposed
//! until what happened bears it out. Light, dark and German.

use super::*;
use mailcraft_engine::loops::{Commitment, Owes, ThreadRef};
use mailcraft_engine::model::MessageKey;
use mailcraft_engine::model::{AiAnswer, AiDone, AiToolCall};

const SIZE: egui::Vec2 = egui::vec2(1400.0, 1200.0);
const GOAL: &str = "Get the storyboard signed off";

/// The sample app, its Inbox's first message open in the reading pane: the app, the context,
/// and that message's key and Message-ID.
fn reading(name: &str) -> (MailApp, egui::Context, MessageKey, String) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let m = a.session.list.iter().find(|m| !m.message_id.trim().is_empty()).cloned().expect("a sample message with a Message-ID");
    a.run("list.open", json!({"key": m.key.to_id()}));
    (a, ctx, m.key.clone(), m.message_id.clone())
}

/// A loop of the assistant's following the conversation of Message-ID `id`, waiting for Dana's
/// reply until three days from now, in `state`.
fn following(id: &str, state: LoopState) -> LoopItem {
    let thread = ThreadRef { root_id: id.into(), subject_key: String::new(), ids: vec![id.into()] };
    let wake = Wake { at: NOW + 3 * 86_400, why: WakeWhy::NoReplyBy, by_mail: false };
    LoopItem { threads: vec![thread], wake: Some(wake), ..a_loop(1, GOAL, state) }
}

fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..2 {
        frame(ctx, a, vec![]);
    }
    drawn_strings(ctx, a, SIZE)
}

fn labels(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    named(ctx, a, SIZE).into_iter().filter_map(|n| n.label).collect()
}

fn the_loop(a: &mut MailApp) -> LoopItem {
    a.session.loop_items().iter().find(|l| l.goal == GOAL).cloned().expect("the loop")
}

/// Over a message whose conversation a loop follows: the loop's goal, where it stands, who acts
/// next and until when it waits, with its controls. Paused and resumed, shown in Open loops,
/// marked done and reopened from there. A message no loop follows has none of it.
#[test]
fn a_threads_loop_is_said_over_its_mail_with_its_controls() {
    let _sized = crate::tests::windows::layout::Dressed::new(SIZE, "");
    let (mut a, ctx, key, id) = reading("loop-on-thread");
    let t = texts(&ctx, &mut a);
    assert!(!t.iter().any(|x| x == "Open loop") && !has(&t, "Show the open loop"), "nothing follows it yet: {t:?}");
    a.session.loop_keep_for_tests(following(&id, LoopState::Waiting)).unwrap();
    let when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(NOW + 3 * 86_400, &a.session.clock));
    let t = texts(&ctx, &mut a);
    for said in ["Open loop", GOAL, "Waiting", "Waiting on dana@client.example", &format!("Waits for a reply until {when}")] {
        assert!(t.iter().any(|x| x == said), "{said}: {t:?}");
    }
    let buttons = labels(&ctx, &mut a);
    for b in ["Show the open loop", "Open the chat", "Pause", "Mark done"] {
        assert!(buttons.iter().any(|l| l == b), "{b}: {buttons:?}");
    }
    assert!(!buttons.iter().any(|l| l == "Cancel send" || l == "Reopen"), "nothing held, nothing closed: {buttons:?}");

    click_named(&ctx, &mut a, "Pause");
    assert!(the_loop(&mut a).paused);
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|x| x == "Waiting on you") && has(&t, "Paused: nothing is sent"), "paused, it's theirs: {t:?}");
    click_named(&ctx, &mut a, "Resume");
    assert!(!the_loop(&mut a).paused);

    click_named(&ctx, &mut a, "Show the open loop");
    assert_eq!(a.session.view, mailcraft_engine::View::Loops);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting (1)") && has(&t, GOAL), "its card in Open loops: {t:?}");
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("list.open", json!({"key": key.to_id()}));
    let _ = texts(&ctx, &mut a);

    click_named(&ctx, &mut a, "Mark done");
    assert!(the_loop(&mut a).state.closed());
    let t = texts(&ctx, &mut a);
    let buttons = labels(&ctx, &mut a);
    assert!(t.iter().any(|x| x == "Done") && !has(&t, "Waiting on"), "{t:?}");
    assert!(buttons.iter().any(|l| l == "Reopen") && !buttons.iter().any(|l| l == "Pause" || l == "Mark done"), "{buttons:?}");
    click_named(&ctx, &mut a, "Reopen");
    assert!(!the_loop(&mut a).state.closed());
}

/// A message of the loop's held in the Outbox: said over the conversation's mail, with Cancel
/// send on the line that says when it goes.
#[test]
fn a_held_message_is_cancelled_from_its_thread() {
    let _sized = crate::tests::windows::layout::Dressed::new(SIZE, "");
    let (mut a, ctx, _, id) = reading("loop-on-thread-held");
    a.session.loop_keep_for_tests(following(&id, LoopState::Sending { outbox: Some(9), until: NOW + 300 })).unwrap();
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|x| x == "Waiting for its held message to go") && has(&t, "Held in the Outbox"), "{t:?}");
    let out = sized_frame(&ctx, &mut a, SIZE, vec![]);
    let line =
        texts_in(&out.shapes).into_iter().find(|d| d.text.starts_with("Goes ") && d.text.contains("unless you cancel it")).expect("when it goes");
    let cancel: Vec<Named> = named_in(&out).into_iter().filter(|n| n.label.as_deref() == Some("Cancel send")).collect();
    assert_eq!(cancel.len(), 1);
    let at = cancel[0].centre().expect("on screen");
    assert!((at.y - line.rect.center().y).abs() < line.rect.height() && at.x > line.rect.right(), "beside it: {at:?}, {:?}", line.rect);
    // Its click runs `loop.cancelSend`, which the engine's tests follow to the Outbox: this
    // made-up loop has nothing there, so the command is refused and the loop is as it was.
    click_named(&ctx, &mut a, "Cancel send");
    assert!(a.ui.step_failed, "the command ran, and found nothing of the loop's in the Outbox");
    let said: Vec<String> = a.session.notices.iter().map(|n| n.text.clone()).collect();
    assert!(said.iter().any(|n| n.starts_with("The message wasn't cancelled: ")), "said, never left to look cancelled: {said:?}");
    assert!(matches!(the_loop(&mut a).state, LoopState::Sending { .. }));
}

/// Whether the work goes on with the window closed is said on the thread, as this copy is:
/// work in the background on (an eligible install), off, or not offered here at all. A closed
/// loop says nothing of it.
#[test]
fn the_thread_says_whether_the_work_goes_on_with_mailcraft_closed() {
    let _sized = crate::tests::windows::layout::Dressed::new(SIZE, "");
    let (mut a, ctx, _, id) = reading("loop-on-thread-background");
    a.session.loop_keep_for_tests(following(&id, LoopState::Waiting)).unwrap();
    let goes_on = "Goes on with MailCraft closed: it checks mail and works on this in the background";
    let turned_off = "Needs MailCraft open: work in the background is turned off, under File › Options › General";
    let not_here = "Needs MailCraft open: nothing is checked or sent while it's closed";
    for (at, said) in [
        (None, not_here),
        (Some(crate::AtSignIn::On), goes_on),
        (Some(crate::AtSignIn::Off), turned_off),
        (Some(crate::AtSignIn::NotAllowed), turned_off),
    ] {
        a.ui.background_work = at;
        let t = texts(&ctx, &mut a);
        assert!(t.iter().any(|x| x == said), "{at:?}: {said}: {t:?}");
        assert_eq!(
            t.iter().filter(|x| x.starts_with("Needs MailCraft open") || x.starts_with("Goes on with MailCraft closed")).count(),
            1,
            "{at:?}: {t:?}"
        );
    }
    a.ui.background_work = None;
    let id = the_loop(&mut a).id;
    a.run("loop.done", json!({"loop": id}));
    let t = texts(&ctx, &mut a);
    assert!(!has(&t, "Needs MailCraft open") && !has(&t, "Goes on with MailCraft closed"), "done: nothing goes on: {t:?}");
}

/// A commitment found in the conversation is over its mail too, and what someone else owes is
/// turned into a loop from there: then the loop is what's said.
#[test]
fn a_commitment_is_turned_into_a_loop_from_its_thread() {
    let _sized = crate::tests::windows::layout::Dressed::new(SIZE, "");
    let (mut a, ctx, key, id) = reading("loop-on-thread-commitment");
    let owed = Commitment {
        id: "k0000000001".into(),
        account: "sample".into(),
        who: Owes::Them,
        what: "Return the signed contract".into(),
        person: Some("Dana".into()),
        people: vec![DANA.into()],
        message_id: id.clone(),
        root_id: id,
        key: key.to_id(),
        subject: "Contract".into(),
        found: NOW - 600,
        changed: NOW - 600,
        ..Commitment::default()
    };
    a.session.commitment_keep_for_tests(owed).unwrap();
    let t = texts(&ctx, &mut a);
    for said in ["Owed to you", "Return the signed contract", "With Dana"] {
        assert!(t.iter().any(|x| x == said), "{said}: {t:?}");
    }
    assert!(!t.iter().any(|x| x == "Open loop"), "no loop yet: {t:?}");
    click_named(&ctx, &mut a, "Chase with an open loop");
    let made = a.session.loop_items().iter().find(|l| l.goal == "Return the signed contract").cloned().expect("a loop made of it");
    assert!(!made.state.closed());
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|x| x == "Open loop") && !t.iter().any(|x| x == "Owed to you"), "the loop's now: {t:?}");
    assert!(labels(&ctx, &mut a).iter().any(|l| l == "Mark done"));
}

/// The plan the loop's chat wrote is under its status, each step proposed but those the model
/// marked done that something seen to happen bears out; a screen reader is told which.
#[test]
fn a_models_plan_steps_are_proposed_until_events_confirm_them() {
    let _sized = crate::tests::windows::layout::Dressed::new(SIZE, "");
    let (mut a, ctx, _, id) = reading("loop-on-thread-plan");
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    let chat = a.session.run("assistant.send", &json!({"text": "Get the storyboard signed off"})).unwrap()["chat"].as_str().unwrap().to_string();
    let steps = [("Find the storyboard mail", "done"), ("Ask Dana to sign", "done"), ("Wait for her answer", "in_progress")];
    let items: Vec<serde_json::Value> = steps.iter().map(|(text, state)| json!({"text": text, "state": state})).collect();
    let calls = |tools: &[(&str, serde_json::Value)]| -> Vec<AiToolCall> {
        tools
            .iter()
            .enumerate()
            .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
            .collect()
    };
    // The model says two steps are done, and nothing has been seen to happen.
    let asking = a.session.ai.assistant.asking(&chat).expect("the chat waits on its model");
    let answer = AiAnswer { calls: calls(&[("update_plan", json!({"items": items}))]), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: asking, answer: Some(answer), error: None } });
    a.session.loop_keep_for_tests(LoopItem { chats: vec![chat.clone()], ..following(&id, LoopState::Waiting) }).unwrap();
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Plan · 0 of 3 steps confirmed by what happened"), "{t:?}");
    assert_eq!(t.iter().filter(|x| *x == "Proposed").count(), 3, "all its own writing: {t:?}");
    // One thing happened (a search ran): one step is borne out, the rest still proposed.
    let asking = a.session.ai.assistant.asking(&chat).expect("it asks on");
    let answer = AiAnswer { calls: calls(&[("find_messages", json!({"query": "storyboard"}))]), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: asking, answer: Some(answer), error: None } });
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Plan · 1 of 3 steps confirmed by what happened"), "{t:?}");
    assert_eq!(t.iter().filter(|x| *x == "Proposed").count(), 2, "{t:?}");
    // A step is a label: a screen reader is told it as the label's words.
    let told: Vec<String> = named(&ctx, &mut a, SIZE).iter().filter_map(|n| n.name().map(str::to_string)).collect();
    for said in ["Done: Find the storyboard mail", "Proposed: Ask Dana to sign", "Proposed: Wait for her answer"] {
        assert!(told.iter().any(|l| l == said), "{said}: {told:?}");
    }
}

/// Light, dark and German: the loop and a commitment over the mail are drawn, in German in
/// German, nothing cut or over other text.
#[test]
fn the_thread_status_reads_in_dark_and_in_german() {
    for (dark, lang) in [(false, ""), (true, ""), (false, "de")] {
        let _sized = crate::tests::windows::layout::Dressed::new(SIZE, lang);
        let (mut a, ctx, key, id) = reading(&format!("loop-on-thread-{dark}-{lang}"));
        a.ui.dark = Some(dark);
        a.ui.background_work = None;
        a.session.loop_keep_for_tests(following(&id, LoopState::Waiting)).unwrap();
        let mine = Commitment {
            id: "k0000000002".into(),
            account: "sample".into(),
            who: Owes::Me,
            what: "Send the final cut".into(),
            message_id: id.clone(),
            root_id: id,
            key: key.to_id(),
            found: NOW - 600,
            changed: NOW - 600,
            ..Commitment::default()
        };
        a.session.commitment_keep_for_tests(mine).unwrap();
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let out = sized_frame(&ctx, &mut a, SIZE, vec![]);
        let t: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
        let said = if lang == "de" {
            ["Offener Vorgang", "Wartet auf dana@client.example", "MailCraft muss geöffnet sein", "Offenen Vorgang anzeigen", "Ihre Zusagen"]
        } else {
            ["Open loop", "Waiting on dana@client.example", "Needs MailCraft open", "Show the open loop", "Your commitments"]
        };
        for line in said {
            assert!(has(&t, line), "{dark} {lang}: {line}: {t:?}");
        }
        if lang == "de" {
            assert!(!has(&t, "Waiting on") && !has(&t, "Needs MailCraft open") && !has(&t, "Show the open loop"), "{t:?}");
        }
        let ours = [said.as_slice(), &[GOAL, "Send the final cut"]].concat();
        let bad: Vec<String> = windows::layout::findings(&out.shapes).into_iter().filter(|f| ours.iter().any(|o| f.contains(o))).collect();
        assert!(bad.is_empty(), "{dark} {lang}: {bad:?}");
    }
}
