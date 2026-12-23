//! UI tests: Open loops, in Mail in place of the message list. Its row in the folder pane counts
//! what waits for the person; the pane lists every loop by what it waits for, with where it
//! stands, its next step, whom it writes to and the last report, and a message waiting for
//! approval as a card with whom it goes to, how many follow-ups may go after it, for how long,
//! and read receipts (off); declined there, the loop drafts again. A loop that comes to need the
//! person is told of once in a notification, and in the Activity panel. The commitments found in
//! mail are listed under them, each acted on from its row. Light, dark and German, with nothing
//! cut or drawn over.

use super::*;
use mailcraft_engine::loops::{Asked, CreatedBy, Delivery, EventKind, LoopEvent, LoopItem, LoopSend, LoopState, RcptState, Wake, WakeWhy};

mod cards;
mod on_thread;
mod settings;

const TALL: egui::Vec2 = egui::vec2(1400.0, 2400.0);
const DANA: &str = "dana@client.example";

/// Services that keep the notifications shown: each one's title and text.
#[derive(Default, Clone)]
struct Shown(std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>);

impl crate::Services for Shown {
    stub_services!();
    fn notify_about(&mut self, title: &str, body: &str, _opens: Option<mailcraft_engine::model::MessageKey>, _sound: bool) {
        self.0.lock().unwrap().push((title.to_string(), body.to_string()));
    }
}

/// A loop of the sample account's, made by the assistant in chat `c1`, in `state`.
fn a_loop(n: u32, goal: &str, state: LoopState) -> LoopItem {
    let new = LoopItem::new(format!("l{n:010x}"), goal, "sample", "me@sample.example", CreatedBy::Chat { id: "c1".into() }, NOW - 3_600);
    LoopItem { state, people: vec![DANA.into()], chats: vec!["c1".into()], ..new }
}

/// Four loops: a first message to Dana waiting for approval, a chaser held in the Outbox, one
/// waiting for a reply whose message was delivered and read, and one done.
fn four_loops(a: &mut MailApp) -> String {
    let asked = Asked {
        to: vec![DANA.into()],
        cc: Vec::new(),
        subject: "Storyboard sign-off".into(),
        // Long, its last words far past what a line or two holds: the card shows all of it.
        body: format!("Could you sign off the storyboard by Friday? {}Thanks, and see you then.", "The frames are attached. ".repeat(40)),
        why: "the first message of a conversation is always approved by the person".into(),
        // The files it carries, named: what's approved is what was seen.
        files: vec!["frames.pdf".into(), "budget.xlsx".into()],
        checks: Vec::new(),
        bcc: Vec::new(),
        signature: String::new(),
    };
    let first = LoopItem {
        asked: Some(asked),
        ..a_loop(1, "Get the storyboard signed off", LoopState::AwaitingApproval { chat: "c1".into(), call: "k1".into() })
    };
    let held = a_loop(2, "Chase the invoice", LoopState::Sending { outbox: Some(9), until: NOW + 300 });
    let report = LoopEvent { at: NOW - 600, kind: EventKind::Delivered, message: Some("<dsn1@mx.client.example>".into()), ..LoopEvent::default() };
    let rcpt = RcptState { addr: DANA.into(), delivery: Delivery::Delivered, read_at: Some(NOW - 300), replied_at: None };
    let send = LoopSend { message_id: "<s1@sample.example>".into(), at: NOW - 900, recipients: vec![rcpt], ..LoopSend::default() };
    let waiting = LoopItem {
        wake: Some(Wake { at: NOW + 3 * 86_400, why: WakeWhy::NoReplyBy, by_mail: false }),
        sends: vec![send],
        timeline: vec![report],
        ..a_loop(3, "Hear back about the venue", LoopState::Waiting)
    };
    let done = LoopItem { updated: NOW - 60, ..a_loop(4, "Book the studio", LoopState::Done { summary: "Booked for March".into() }) };
    for l in [first.clone(), held, waiting, done] {
        a.session.loop_keep_for_tests(l).unwrap();
    }
    first.id
}

#[test]
fn open_loops_shows_each_loop_and_a_message_to_approve() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, _) = app("open-loops");
    let shown = Shown::default();
    a.services = Box::new(shown.clone());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    assert!(!has(&drawn_strings(&ctx, &mut a, TALL), "Open loops"), "no loops, no model: no row");

    let first = four_loops(&mut a);
    frame(&ctx, &mut a, vec![]);
    let told = [("A message waits for your approval".to_string(), "Get the storyboard signed off".to_string())];
    assert_eq!(*shown.0.lock().unwrap(), told, "told of once");
    let row = named(&ctx, &mut a, TALL).into_iter().filter_map(|n| n.label).find(|l| l.starts_with("Open loops"));
    assert_eq!(row.as_deref(), Some("Open loops, Waiting for you: 1"), "the folder pane's row counts what waits");
    click_named(&ctx, &mut a, "Open loops, Waiting for you: 1");
    assert_eq!(a.session.view, mailcraft_engine::View::Loops);
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    for said in [
        "Needs you (1)",
        "Get the storyboard signed off",
        "Approve the first message",
        "Asked because the first message of a conversation is always approved by the person",
        // Its subject and its text, each in a box to read and revise, all of it.
        "Storyboard sign-off",
        "Thanks, and see you then.",
        "Files added: frames.pdf, budget.xlsx",
        "Then up to 3 follow-ups to dana@client.example in this conversation go without asking, for 30 days",
        "30 days",
        "Ask for read receipts",
        "Working (1)",
        "Chase the invoice",
        "Cancel send",
        "Waiting (1)",
        "Waits for a reply until",
        "Last report: Delivered",
        "Show in Inbox",
        "Recently done (1)",
        "Booked for March",
        "With dana@client.example",
    ] {
        assert!(has(&texts, said), "{said}: {texts:?}");
    }
    assert!(!a.session.loop_awaiting("c1", "k1").is_some_and(|l| l.approval.is_some()), "nothing approved yet");
    let receipts = named(&ctx, &mut a, TALL).into_iter().find(|n| n.label.as_deref() == Some("Ask for read receipts")).expect("its box");
    assert!(!receipts.disabled, "read receipts can be asked for");

    // The Activity panel says it too: one decision waits, the loop's message, counted once
    // (not once for the loop and once for its chat).
    let waits = a.ui.activity.current.needs.iter().find(|p| p.key == "review").map(|p| p.title.clone());
    assert_eq!(waits.as_deref(), Some("Waiting for you: 1"), "{:?}", a.ui.activity.current.needs);

    // Declined, the loop drafts again and the agent is woken to: no message waits for approval.
    // With no model set up here, the wake can't run, so the loop asks the person, saying why.
    click_named(&ctx, &mut a, "Decline");
    let l = a.session.loop_items().iter().find(|l| l.id == first).cloned().unwrap();
    assert_eq!((l.state, l.asked), (LoopState::Drafting, None));
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(!has(&texts, "Approve the first message"), "{texts:?}");
    assert!(!has(&texts, "Needs you (1)") || has(&texts, "no model is set up"), "{texts:?}");
    assert_eq!(shown.0.lock().unwrap().len(), 2, "the loop asking the person again is told once");
}

/// Light, dark and German: every part of the pane is drawn, nothing cut or over other text, and
/// German says it in German.
#[test]
fn open_loops_reads_in_dark_and_in_german() {
    for (dark, lang) in [(false, ""), (true, ""), (false, "de")] {
        let _tall = crate::tests::windows::layout::Dressed::new(TALL, lang);
        let (mut a, _) = app(&format!("open-loops-{dark}-{lang}"));
        a.ui.dark = Some(dark);
        let ctx = egui::Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        four_loops(&mut a);
        a.run("folder.loops", json!({}));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let out = sized_frame(&ctx, &mut a, TALL, vec![]);
        let texts: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
        let (title, approve) =
            if lang == "de" { ("Offene Vorgänge", "Erste Nachricht genehmigen") } else { ("Open loops", "Approve the first message") };
        assert!(has(&texts, title) && has(&texts, approve), "{dark} {lang}: {texts:?}");
        if lang == "de" {
            assert!(!has(&texts, "Approve the first message") && !has(&texts, "Follow-ups without asking"), "{texts:?}");
            // Why it's asked, the engine's words, in German too.
            assert!(has(&texts, "Gefragt, denn die erste Nachricht einer Unterhaltung wird immer von Ihnen genehmigt"), "{texts:?}");
        }
        let ours =
            ["Get the storyboard", "Chase the invoice", "Hear back", "Book the studio", "Then up to", "Danach gehen", "Follow-ups", "Nachfassungen"];
        let bad: Vec<String> = windows::layout::findings(&out.shapes).into_iter().filter(|f| ours.iter().any(|t| f.contains(t))).collect();
        assert!(bad.is_empty(), "{dark} {lang}: {bad:?}");
    }
}

/// Searched from Open loops, what's found shows in its place, as a search from any view does;
/// the search cleared, the loops are back.
#[test]
fn a_search_from_open_loops_shows_what_it_found() {
    let _tall = crate::tests::windows::layout::Dressed::new(TALL, "");
    let (mut a, _) = app("open-loops-search");
    let ctx = egui::Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    four_loops(&mut a);
    a.run("folder.loops", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Needs you (1)"));
    a.run("search.run", json!({"query": "storyboard", "scope": "all", "background": false}));
    let found: Vec<String> = a.session.list.iter().map(|m| m.subject.clone()).collect();
    assert!(!found.is_empty(), "the sample has storyboard mail");
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, TALL);
    assert!(!has(&texts, "Needs you (1)") && has(&texts, &found[0]), "{found:?}: {texts:?}");
    a.run("search.clear", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Needs you (1)"));
}

/// The commitments found in mail are in Open loops: the person's and those owed them, each with
/// whom and when it's due; kept, marked done, said not to be one, or chased with an open loop
/// from its row. Light, dark and German, nothing cut or drawn over.
#[test]
fn open_loops_lists_the_commitments() {
    use mailcraft_engine::loops::{Commitment, Owes};
    let commitment = |id: &str, who: Owes, what: &str, due: Option<&str>| Commitment {
        id: id.into(),
        account: "sample".into(),
        who,
        what: what.into(),
        due: due.map(str::to_string),
        person: Some("Dana".into()),
        people: vec![DANA.into()],
        message_id: format!("<{id}@client.example>"),
        root_id: format!("<{id}@client.example>"),
        key: "sample:1:1:INBOX".into(),
        subject: "Storyboard".into(),
        found: NOW - 600,
        changed: NOW - 600,
        ..Commitment::default()
    };
    for (dark, lang) in [(false, ""), (true, ""), (false, "de")] {
        let _tall = crate::tests::windows::layout::Dressed::new(TALL, lang);
        let (mut a, _) = app(&format!("open-loops-commitments-{dark}-{lang}"));
        a.ui.dark = Some(dark);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        a.session.commitment_keep_for_tests(commitment("k0000000001", Owes::Me, "Send the final cut", Some("2027-01-15"))).unwrap();
        a.session.commitment_keep_for_tests(commitment("k0000000002", Owes::Them, "Return the signed contract", None)).unwrap();
        a.run("folder.loops", json!({}));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let out = sized_frame(&ctx, &mut a, TALL, vec![]);
        let texts: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
        let (mine, theirs, chase) = if lang == "de" {
            ("Ihre Zusagen (1)", "Ihnen zugesagt (1)", "Mit offenem Vorgang nachfassen")
        } else {
            ("Your commitments (1)", "Owed to you (1)", "Chase with an open loop")
        };
        for said in [mine, theirs, "Send the final cut", "Return the signed contract", chase] {
            assert!(has(&texts, said), "{dark} {lang}: {said}: {texts:?}");
        }
        let ours = ["Send the final cut", "Return the signed", "Dana"];
        let bad: Vec<String> = windows::layout::findings(&out.shapes).into_iter().filter(|f| ours.iter().any(|t| f.contains(t))).collect();
        assert!(bad.is_empty(), "{dark} {lang}: {bad:?}");
        if lang.is_empty() && !dark {
            click_named(&ctx, &mut a, "Keep");
            click_named(&ctx, &mut a, "Mark done");
            let mine = a.session.commitment_items().iter().find(|c| c.who == Owes::Me).cloned().unwrap();
            assert!(mine.confirmed && mine.state.closed(), "kept, then done: {mine:?}");
            click_named(&ctx, &mut a, "Chase with an open loop");
            assert!(a.session.loop_items().iter().any(|l| l.goal == "Return the signed contract"), "chased with a loop");
            frame(&ctx, &mut a, vec![]);
            assert!(has(&drawn_strings(&ctx, &mut a, TALL), "Chased in an open loop"));
        }
    }
}

/// Beside the assistant, at the window's usual size and in German, the buttons of a commitment
/// owed to the person took the row and cut its words to a letter or two ("Re…"): they go under
/// the words when they'd leave them too little room.
#[test]
fn a_commitments_words_stay_whole_beside_its_buttons_in_a_narrow_pane() {
    use mailcraft_engine::loops::{Commitment, Owes};
    const OWED: &str = "Return the signed contract";
    let size = egui::vec2(1280.0, 800.0);
    let _german = crate::tests::windows::layout::Dressed::new(size, "de");
    let (mut a, _) = app("open-loops-commitments-narrow");
    let ctx = egui::Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let owed = Commitment {
        id: "k0000000001".into(),
        account: "sample".into(),
        who: Owes::Them,
        what: OWED.into(),
        person: Some("Dana".into()),
        people: vec![DANA.into()],
        message_id: "<k1@client.example>".into(),
        root_id: "<k1@client.example>".into(),
        key: "sample:1:1:INBOX".into(),
        subject: "Contract".into(),
        found: NOW - 600,
        changed: NOW - 600,
        ..Commitment::default()
    };
    a.session.commitment_keep_for_tests(owed).unwrap();
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    a.run("assistant.pane", json!({"on": true}));
    a.run("folder.loops", json!({}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let out = sized_frame(&ctx, &mut a, size, vec![]);
    let texts: Vec<String> = texts_in(&out.shapes).into_iter().map(|d| d.text).collect();
    assert!(has(&texts, "Mit offenem Vorgang nachfassen"), "its buttons: {texts:?}");
    // A label cut short keeps its whole text but is laid out narrower than it: "Re…".
    let whole = ctx.fonts_mut(|f| f.layout_no_wrap(OWED.to_string(), crate::theme::regular(crate::sizes::BODY), egui::Color32::WHITE).size().x);
    let drawn = texts_in(&out.shapes).into_iter().find(|d| d.text == OWED).map(|d| d.rect.width()).expect("its words");
    assert!(drawn >= whole - 1.0, "its words cut to {drawn} of {whole}");
}
