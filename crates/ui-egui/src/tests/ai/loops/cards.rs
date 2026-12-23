//! UI tests (fork issue 186): what a loop's cards say before and after the click. A message
//! waiting for approval says who's new to the conversation and which files were added, so they
//! stand out, what's left of the last approval and when a new one would end, and when it would
//! leave the Outbox; its subject and text are boxes to revise. A held message has Cancel send
//! beside the line that says when it goes. A message that went with no report since says its
//! delivery is unknown. Light, dark and German.

use super::*;
use mailcraft_engine::loops::{ThreadApproval, Why};

const BOSS: &str = "boss@client.example";

/// The colour the first text holding `part` is drawn in, in a frame of [`TALL`].
fn ink(ctx: &egui::Context, a: &mut MailApp, part: &str) -> Option<egui::Color32> {
    let out = sized_frame(ctx, a, TALL, vec![]);
    out.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.job.text.contains(part) => {
            let own = t.galley.job.sections.first().map(|x| x.format.color).filter(|c| *c != egui::Color32::PLACEHOLDER);
            Some(t.override_text_color.or(own).unwrap_or(t.fallback_color))
        }
        _ => None,
    })
}

/// A loop approved for two more follow-ups to Dana, whose next message adds the boss and a
/// file: asked for that reason.
fn widened() -> LoopItem {
    let approval = ThreadApproval {
        account: "sample".into(),
        from: "me@sample.example".into(),
        recipients: [DANA.to_string()].into(),
        sends_left: 2,
        approved_at: NOW - 3_600,
        expires_at: NOW + 20 * 86_400,
        ..ThreadApproval::default()
    };
    let asked = Asked {
        to: vec![DANA.into(), BOSS.into()],
        cc: Vec::new(),
        subject: "Storyboard sign-off".into(),
        body: "Adding the boss, with the frames.".into(),
        why: Why::NewRecipients(vec![BOSS.into()]).said(),
        files: vec!["frames.pdf".into()],
        checks: Vec::new(),
        // What the account adds: a blind copy, and its signature under the text.
        bcc: vec!["audit@sample.example".into()],
        signature: "Riley of the studio".into(),
    };
    let state = LoopState::AwaitingApproval { chat: "c1".into(), call: "k1".into() };
    LoopItem { approval: Some(approval), asked: Some(asked), ..a_loop(1, "Get the storyboard signed off", state) }
}

/// A loop whose message left the Outbox a quarter of an hour ago, with no report since.
fn gone(n: u32) -> LoopItem {
    let rcpt = RcptState { addr: DANA.into(), ..RcptState::default() };
    let send = LoopSend { message_id: format!("<s{n}@sample.example>"), at: NOW - 900, recipients: vec![rcpt], ..LoopSend::default() };
    LoopItem { sends: vec![send], ..a_loop(n, "Chase the venue", LoopState::Sent) }
}

fn shown(name: &str, loops: Vec<LoopItem>) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    for l in loops {
        a.session.loop_keep_for_tests(l).unwrap();
    }
    a.run("folder.loops", json!({}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, ctx)
}

/// Who a message adds to its conversation, and the files it adds, are said in the colour that
/// stands out, before the click; with what's left of the last approval (once on the card), when
/// a new one would end, and when the message would leave the Outbox. A first message has nobody
/// to compare with.
#[test]
fn changed_recipients_and_files_are_highlighted_on_the_approval_card() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = shown("open-loops-new-people", vec![widened()]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    let when = |a: &MailApp, at: i64| crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &a.session.clock));
    let now = a.session.clock.now;
    for said in [
        format!("New to this conversation: {BOSS}"),
        "Files added: frames.pdf".to_string(),
        format!("Asked because it goes to people not approved: {BOSS}"),
        format!("Follow-ups left without asking: 2, until {}", when(&a, NOW + 20 * 86_400)),
        // What goes now told from what's allowed later, its end in its zone.
        format!("Queue 1 now · Allow up to 3 more through {} (UTC)", when(&a, now + 30 * 86_400)),
        // All of what goes: the blind copy and the signature the account adds.
        "Bcc: audit@sample.example".to_string(),
        "Your signature, added under it as it's sent".to_string(),
        "Riley of the studio".to_string(),
        format!("Held in the Outbox until {}, then sent unless you cancel it", when(&a, now + 5 * 60)),
    ] {
        assert!(has(&texts, &said), "{said}: {texts:?}");
    }
    assert_eq!(texts.iter().filter(|t| t.contains("Follow-ups left without asking")).count(), 1, "said once: {texts:?}");
    let warn = a.ui.tokens.warn;
    assert_eq!(ink(&ctx, &mut a, "New to this conversation"), Some(warn), "who's new stands out");
    assert_eq!(ink(&ctx, &mut a, "Files added"), Some(warn), "and the files added");
    assert_ne!(ink(&ctx, &mut a, "Queue 1 now"), Some(warn));
    // With every message asked, that's what the line says, in the colour that stands out.
    a.run("options.agentSendingPaused", json!({"on": true}));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Queue 1 now · Each later message is asked, as Ask before every message is on"), "{texts:?}");
    assert_eq!(ink(&ctx, &mut a, "Queue 1 now"), Some(warn));
    // A first message: nobody was approved before, so nobody is new.
    let (mut a, ctx) = shown("open-loops-first-people", Vec::new());
    four_loops(&mut a);
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Approve the first message") && !has(&texts, "New to this conversation"), "{texts:?}");
}

/// The message's subject and text are boxes on its card, all of it there to read; changed, the
/// card says the revision is checked again before it's queued.
#[test]
fn a_loops_draft_is_read_and_revised_on_its_card() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = shown("open-loops-revise", vec![widened()]);
    // Each is a text box holding the message's own words (named by the label over it).
    use egui::accesskit::Role;
    let held =
        |ctx: &egui::Context, a: &mut MailApp, role: Role| -> Vec<Named> { named(ctx, a, TALL).into_iter().filter(|n| n.role == role).collect() };
    let subject = held(&ctx, &mut a, Role::TextInput).into_iter().find(|n| n.value.as_deref() == Some("Storyboard sign-off"));
    assert!(subject.is_some(), "its subject, in a box");
    let text = held(&ctx, &mut a, Role::MultilineTextInput).into_iter().find(|n| n.value.as_deref() == Some("Adding the boss, with the frames."));
    let text = text.expect("its text, in a box");
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "You changed it"));
    click(&ctx, &mut a, text.centre().expect("on screen"));
    frame(&ctx, &mut a, vec![egui::Event::Text(" And the budget.".into())]);
    frame(&ctx, &mut a, vec![]);
    let now: Vec<String> = held(&ctx, &mut a, Role::MultilineTextInput).into_iter().filter_map(|n| n.value).collect();
    assert!(now.iter().any(|v| v.contains("And the budget.") && v.contains("with the frames")), "typed into: {now:?}");
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "You changed it: it's checked again before it's queued"), "{texts:?}");
    // Typing changes the card alone: the loop still waits for the person's click.
    let item = a.session.loop_items().first().cloned().unwrap();
    assert!(matches!(item.state, LoopState::AwaitingApproval { .. }), "typing approves nothing");
}

/// Cancel send is on the held message's own line, after the time it goes, and nowhere else on
/// the card.
#[test]
fn cancel_send_is_beside_the_queued_message_on_its_card() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = shown("open-loops-cancel-beside", Vec::new());
    four_loops(&mut a);
    frame(&ctx, &mut a, vec![]);
    let out = sized_frame(&ctx, &mut a, TALL, vec![]);
    let line =
        texts_in(&out.shapes).into_iter().find(|d| d.text.starts_with("Goes ") && d.text.contains("unless you cancel it")).expect("when it goes");
    let buttons: Vec<Named> = named_in(&out).into_iter().filter(|n| n.label.as_deref() == Some("Cancel send")).collect();
    assert_eq!(buttons.len(), 1, "once on the card");
    let at = buttons[0].centre().expect("on screen");
    assert!((at.y - line.rect.center().y).abs() < line.rect.height(), "on its line: {at:?} beside {:?}", line.rect);
    assert!(at.x > line.rect.right(), "after the time it goes: {at:?} beside {:?}", line.rect);
}

/// A message that went with no report since says its delivery is unknown, on its card and for
/// each recipient: sent isn't delivered. Held, or delivered by a report, it doesn't.
#[test]
fn a_sent_message_with_no_report_says_its_delivery_is_unknown() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, ctx) = shown("open-loops-delivery-unknown", Vec::new());
    four_loops(&mut a);
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(!has(&texts, "Delivery unknown"), "one held, one delivered: {texts:?}");
    a.session.loop_keep_for_tests(gone(5)).unwrap();
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(has(&texts, "Message sent") && texts.iter().any(|t| t == "Delivery unknown: no report yet"), "{texts:?}");
    // The server said it sends no reports: unknown for good.
    let silent = LoopEvent { at: NOW - 800, kind: EventKind::NoReports, ..LoopEvent::default() };
    a.session.loop_keep_for_tests(LoopItem { timeline: vec![silent], ..gone(6) }).unwrap();
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(texts.iter().any(|t| t == "Delivery unknown: the server sends no delivery reports"), "{texts:?}");
}

/// Light, dark and German: what the cards say before and after the click is drawn, in German
/// in German, nothing cut or over other text.
#[test]
fn the_loop_cards_read_in_dark_and_in_german() {
    for (dark, lang) in [(false, ""), (true, ""), (false, "de")] {
        let _tall = crate::tests::windows::layout::Dressed::new(TALL, lang);
        let (mut a, ctx) = shown(&format!("open-loops-cards-{dark}-{lang}"), vec![widened(), gone(5)]);
        a.ui.dark = Some(dark);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let out = sized_frame(&ctx, &mut a, TALL, vec![]);
        let texts: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
        let said = if lang == "de" {
            [
                "Neu in dieser Unterhaltung",
                "Hinzugefügte Dateien",
                "1 jetzt einreihen",
                "im Postausgang zurückgehalten",
                "Zustellung unbekannt: noch kein Bericht",
            ]
        } else {
            ["New to this conversation", "Files added", "Queue 1 now", "Held in the Outbox until", "Delivery unknown: no report yet"]
        };
        for line in said {
            assert!(has(&texts, line), "{dark} {lang}: {line}: {texts:?}");
        }
        if lang == "de" {
            assert!(!has(&texts, "New to this conversation") && !has(&texts, "Delivery unknown"), "{texts:?}");
        }
        let bad: Vec<String> = windows::layout::findings(&out.shapes).into_iter().filter(|f| said.iter().any(|t| f.contains(t))).collect();
        assert!(bad.is_empty(), "{dark} {lang}: {bad:?}");
    }
}

/// A loop whose message may or may not have gone says so on its card (fork issue 191), with
/// Check sending status and the person's word; nothing reopens it before. Said it didn't go,
/// the send is forgotten and the loop is at work again.
#[test]
fn an_unsettled_send_is_settled_on_the_loops_card() {
    use mailcraft_engine::loops::send_unsettled;
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let lost = LoopItem { state: LoopState::Escalated { why: "not known whether its message went: look in Sent".into() }, ..gone(7) };
    assert!(send_unsettled(&lost));
    let (mut a, ctx) = shown("open-loops-unsettled", vec![lost]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for said in ["Needs you (1)", "It isn't known whether its message went", "Check sending status", "It went", "It didn't go"] {
        assert!(has(&texts, said), "{said}: {texts:?}");
    }
    a.run("loop.reopen", json!({"loop": "l0000000007"}));
    assert!(a.session.loop_items().first().is_some_and(send_unsettled), "not reopened while it's unsettled");
    click_named(&ctx, &mut a, "It didn't go");
    let l = a.session.loop_items().first().cloned().expect("the loop");
    assert!(!send_unsettled(&l) && l.sends.is_empty(), "the send forgotten, the loop at work again: {:?}", l.state);
    frame(&ctx, &mut a, vec![]);
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "Check sending status"));
}
