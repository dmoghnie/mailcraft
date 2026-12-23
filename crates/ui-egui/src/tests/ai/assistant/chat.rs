//! The chat as fork issue 141 shapes it: conversations grouped by how they stand, each reply's
//! work trail, a message it wrote as a draft card, the box's status line and chips, and what
//! waits for the person in a banner (the pane) or a rail (the assistant expanded).
use super::*;
use crate::AgentAnswer;
use mailcraft_engine::loops::LoopState;

/// The nodes a screen reader is told of in this frame.
pub(super) fn nodes(ctx: &egui::Context, a: &mut MailApp) -> Vec<Named> {
    named(ctx, a, windows::layout::SIZE.with(std::cell::Cell::get))
}

/// The last reply's work trail unfolded (folded once it answered): its steps' cards in view.
pub(super) fn open_trail(ctx: &egui::Context, a: &mut MailApp) {
    let all = nodes(ctx, a);
    let trail = all.iter().filter(|n| n.name().is_some_and(|l| l.starts_with("Worked for "))).filter_map(Named::centre).next_back();
    let at = trail.unwrap_or_else(|| panic!("no trail: {:?}", all.iter().filter_map(Named::name).collect::<Vec<_>>()));
    click(ctx, a, at);
    // Unfolded once it's done opening.
    for _ in 0..20 {
        frame(ctx, a, vec![]);
    }
}

/// The topmost control named `label`, clicked (the rail's, above the agents' asking window).
pub(super) fn click_top(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let all = nodes(ctx, a);
    let at = all.iter().filter(|n| n.name() == Some(label) && !n.disabled).filter_map(Named::centre).min_by(|x, y| x.y.total_cmp(&y.y));
    let at = at.unwrap_or_else(|| panic!("no {label}: {:?}", all.iter().filter_map(Named::name).collect::<Vec<_>>()));
    click(ctx, a, at);
}

/// Conversations are grouped as they stand: one waiting on the person says what it asks, one
/// running what it did last, and a failed one says why, in red.
#[test]
fn conversations_are_grouped_by_how_they_stand() {
    let (mut a, ctx) = ready("assistant-141-groups");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let waiting = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &waiting, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    a.run("assistant.send", json!({"text": "Find Zoe's mail"}));
    let running = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &running, "", &[("find_messages", json!({"query": "from:zoe"}))]);
    a.run("assistant.send", json!({"text": "Sort the old mail"}));
    let failed = a.ui.assistant.chat.clone().unwrap();
    let id = a.session.ai.assistant.asking(&failed).unwrap();
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: None, error: Some("Model unavailable".into()) } });
    a.act(crate::Action::OpenChat(waiting.clone()));
    click_named(&ctx, &mut a, "Conversations");
    let t = texts(&ctx, &mut a);
    for line in ["Needs you", "Running", "Earlier", "Last step: Searched the mail", "Model unavailable"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    let asks = a.session.ai.assistant.chat(&waiting).unwrap().runs[0].what.clone();
    assert!(has(&t, &asks), "what it asks, {asks}: {t:?}");
    // In this order: what needs the person first.
    let at = |line: &str| t.iter().position(|x| x.contains(line)).unwrap_or_else(|| panic!("{line}: {t:?}"));
    let row = "Plan the review · Needs your approval";
    assert!(at("Needs you") < at(row) && at(row) < at("Running") && at("Running") < at("Earlier"), "{t:?}");
    assert_eq!(painted(&ctx, &mut a, "Model unavailable"), Some(a.ui.tokens.danger), "a failure is red");
    // Each row is a button, said with what it waits on.
    let rows = nodes(&ctx, &mut a);
    assert!(rows.iter().any(|n| n.role == egui::accesskit::Role::Heading && n.name() == Some("Needs you")));
    click_named(&ctx, &mut a, "Find Zoe's mail · Still going");
    assert_eq!(a.ui.assistant.chat.as_ref(), Some(&running));
}

/// A reply's steps are listed under its trail, open while it works and folded once it has
/// answered; the trail says how long it worked, its steps and its model, and unfolds on demand.
#[test]
fn a_replys_steps_fold_into_its_trail_once_it_answers() {
    let (mut a, ctx) = ready("assistant-141-trail");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What did Zoe send?"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("find_messages", json!({"query": "from:zoe"})), ("list_folders", json!({}))]);
    let t = texts(&ctx, &mut a);
    // While it works the status over the box says how long: the trail's line doesn't.
    assert!(t.iter().any(|x| x == "2 steps · Local"), "{t:?}");
    assert!(has(&t, "Searched the mail") && has(&t, "Looked at the folders"), "open while it works: {t:?}");
    answers(&mut a, &chat, "The revised frames.", &[]);
    frame(&ctx, &mut a, vec![]);
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|x| x.starts_with("Worked for ") && x.ends_with("2 steps · Local")), "{t:?}");
    assert!(has(&t, "The revised frames.") && !has(&t, "Searched the mail"), "folded once answered: {t:?}");
    // A screen reader reaches it as a control that unfolds.
    let trail = nodes(&ctx, &mut a).into_iter().find(|n| n.name().is_some_and(|l| l.starts_with("Worked for "))).expect("the trail");
    click(&ctx, &mut a, trail.centre().unwrap());
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&texts(&ctx, &mut a), "Searched the mail"), "unfolded");
}

/// The trail of a reply that searched, then stopped before it said anything: it worked, and
/// folds, though its last turn called a tool (Stop answers that call out of sight).
#[test]
fn a_trail_stopped_after_a_step_has_worked_and_folds() {
    let (mut a, ctx) = ready("assistant-141-trail-stopped");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What did Zoe send?"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("find_messages", json!({"query": "from:zoe"}))]);
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|x| x == "1 step · Local"), "{t:?}");
    a.run("assistant.stop", json!({"chat": chat}));
    assert!(!a.session.assistant_busy(&chat), "stopped");
    settled_trail(&ctx, &mut a, "1 step · Local");
}

/// The trail of a reply that searched, then proposed a change in its next turn: it waits on the
/// person, not working, so it says it worked and folds; the change stays out of the fold.
#[test]
fn a_trail_waiting_on_a_later_proposal_has_worked_and_folds() {
    let (mut a, ctx) = ready("assistant-141-trail-proposed");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("find_messages", json!({"query": "from:zoe"}))]);
    assert!(texts(&ctx, &mut a).iter().any(|x| x == "1 step · Local"), "open while it works");
    answers(&mut a, &chat, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    assert_waits(&a, &chat);
    let t = settled_trail(&ctx, &mut a, "1 step · Local");
    assert!(has(&t, "Approve"), "the change to decide, out of the fold: {t:?}");
}

/// The last trail, a while later: it says it worked (`ends`), not that it's working, and its
/// steps are folded away. What's drawn then.
fn settled_trail(ctx: &egui::Context, a: &mut MailApp, ends: &str) -> Vec<String> {
    for _ in 0..20 {
        frame(ctx, a, vec![]);
    }
    let t = texts(ctx, a);
    assert!(t.iter().any(|x| x.starts_with("Worked for ") && x.ends_with(ends)), "{t:?}");
    assert!(!has(&t, "Working for ") && !has(&t, "Searched the mail"), "folded: {t:?}");
    t
}

/// A message the model writes is a draft card: who it's to and copied to, its subject and
/// text. Change it… asks in the box, after what was typed there; Open draft opens it to be
/// checked (the assistant docked to show it), and once open brings it back.
#[test]
fn a_message_it_writes_is_a_draft_card_that_opens() {
    let (mut a, ctx) = ready("assistant-141-draft");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Thank Zoe"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let write = json!({"to": "zoe@sample.mailcraft", "cc": "ana@sample.mailcraft", "subject": "Frames", "body": "Hi Zoe, thanks for the frames."});
    answers(&mut a, &chat, "Here is a draft.", &[("write_message", write)]);
    let t = texts(&ctx, &mut a);
    for line in [
        "Draft",
        "To: zoe@sample.mailcraft",
        "Cc: ana@sample.mailcraft",
        "Frames",
        "Hi Zoe, thanks for the frames.",
        "Open draft",
        "Change it…",
        "Decline",
    ] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    // What the person had typed stays, after the ask.
    a.ui.assistant.draft = "Make it shorter".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Change it…");
    assert_eq!(a.ui.assistant.draft, "Change the draft: Make it shorter");
    click_named(&ctx, &mut a, "Change it…");
    assert_eq!(a.ui.assistant.draft, "Change the draft: Make it shorter", "asked once");
    a.ui.assistant.draft.clear();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Change it…");
    assert_eq!(a.ui.assistant.draft, "Change the draft: ");
    a.ui.assistant.draft.clear();
    a.ui.assistant.expanded = true;
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Open draft");
    let opened = a.session.compose.as_ref().map(|c| (c.id, c.subject.clone())).expect("opened to be checked");
    assert_eq!(opened.1, "Frames");
    assert!(!a.ui.assistant.expanded, "docked, the message in view");
    assert!(has(&texts(&ctx, &mut a), "Opened"));
    // Another written meanwhile: Open draft brings this one back.
    a.run("mail.new", json!({}));
    assert_ne!(a.session.compose.as_ref().map(|c| c.id), Some(opened.0));
    // The pane docked again and the card back in it: laid out in a frame of its own.
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Open draft");
    assert_eq!(a.session.compose.as_ref().map(|c| c.id), Some(opened.0));
}

/// While it works the box says so, with Stop; Steer and Queue take Send's place. Its chips
/// attach, pick the model and the skill a new chat goes by.
#[test]
fn the_box_says_its_working_and_queues_steers_and_stops() {
    let (mut a, ctx) = ready("assistant-141-box");
    a.run("assistant.pane", json!({"on": true}));
    frame(&ctx, &mut a, vec![]);
    let chips = nodes(&ctx, &mut a);
    for name in ["Add the selected messages", "Model", "Skill"] {
        assert!(chips.iter().any(|n| n.name() == Some(name)), "{name}");
    }
    click_named(&ctx, &mut a, "Skill");
    // The list's item, under the pane's own suggestion of the same skill.
    let all = nodes(&ctx, &mut a);
    let item = all.iter().filter(|n| n.name() == Some("Catch up")).filter_map(Named::centre).max_by(|x, y| x.y.total_cmp(&y.y));
    click(&ctx, &mut a, item.expect("the skill listed"));
    a.ui.assistant.draft = "What's new?".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Send");
    let chat = a.ui.assistant.chat.clone().unwrap();
    assert_eq!(a.session.ai.assistant.chat(&chat).unwrap().skill.as_deref(), Some("Catch up"), "begun with the skill picked");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Thinking…") && has(&t, "Stop"), "{t:?}");
    let buttons = nodes(&ctx, &mut a);
    assert!(buttons.iter().any(|n| n.name() == Some("Queue")) && !buttons.iter().any(|n| n.name() == Some("Send")), "Send gives way");
    assert!(buttons.iter().any(|n| n.name() == Some("Steer") && n.disabled), "nothing to steer with yet");
    a.ui.assistant.draft = "Only from Zoe".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Queue");
    assert!(has(&texts(&ctx, &mut a), "Queued: 1"));
    // Send now, while it answers: what's queued goes in at its next step.
    click_named(&ctx, &mut a, "Send now");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.ai.assistant.chat(&chat).unwrap().pending.iter().all(|p| !p.queued));
    assert!(has(&texts(&ctx, &mut a), "At its next step"));
    // Alt+Enter steers what's typed.
    a.ui.assistant.draft = "And from Ana".into();
    a.ui.assistant.focus = true;
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(egui::Key::Enter, egui::Modifiers::ALT)]);
    assert_eq!(a.session.ai.assistant.chat(&chat).unwrap().pending.len(), 2);
    // The box grew by a row: the pane's bottom settles to it in a frame.
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Stop");
    assert!(a.session.ai.assistant.asking(&chat).is_none(), "stopped");
}

/// Every chat's changes and every agent's command waiting are listed: in a banner over the
/// narrow pane, and in the expanded assistant's rail with the chat's model, mail, browser and
/// changes. Allow and Deny answer another chat's change as its card does; an agent's ask in
/// front is answered in the asking window. Light, dark and German; narrow and wide.
#[test]
fn what_waits_is_in_a_banner_and_in_the_expanded_rail() {
    let (mut a, ctx) = ready("assistant-141-waiting");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Plan the review"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &first, "", &[("add_task", json!({"title": "Review the agenda"}))]);
    assert_waits(&a, &first);
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    // The narrow pane: a banner.
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Waiting for you: 1") && has(&t, "Plan the review"), "{t:?}");
    assert!(!has(&t, "Approve"), "the other chat's card isn't shown: {t:?}");
    click_named(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.tasks("Review the agenda").len(), 1, "allowed: made");
    assert!(!has(&texts(&ctx, &mut a), "Waiting for you"), "nothing waits: no banner");
    // An agent asks: in the rail of the expanded assistant (switching to the calendar changes no
    // data, so Always allow puts it on the agents' list, the owner's rule as upstream merged).
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.calendar"})) else { panic!("asked") };
    a.ui.assistant.expanded = true;
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    for line in ["Waiting for you", "An AI agent asks", "This chat", "Model", "Local · small at localhost:11434", "Mail it may read", "Changes"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(has(&t, "Each change waits for your approval"), "{t:?}");
    // Two more accounts, each named by its address's first part as a new account is: the
    // rail tells them apart by their addresses, and the one whose name is its own keeps it.
    let before = a.session.accounts.iter().find(|x| x.config.id == "sample").map(|x| x.config.name.clone()).expect("the sample account");
    for email in ["danny@home.example", "danny@work.example"] {
        let id = a.session.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
        assert_eq!(a.session.account(&id).map(|x| x.config.name.as_str()), Some("danny"));
        a.run("ai.allow", json!({"account": id, "reach": "local"}));
    }
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    assert!(has(&t, &format!("{before}, danny@home.example, danny@work.example")), "each account told apart: {t:?}");
    assert!(!has(&t, "danny, danny"), "{t:?}");
    let rail = layout_findings(&ctx, &mut a);
    assert!(rail.is_empty(), "the rail reads well: {rail:?}");
    a.ui.dark = Some(true);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(painted(&ctx, &mut a, "Waiting for you: 1"), Some(a.ui.tokens.text), "dark: the heading, with its count, in the text's colour");
    assert!(nodes(&ctx, &mut a).iter().any(|n| n.name() == Some("Always allow")), "a view changes no data: always allowed if asked");
    // The ask in front is answered in its window alone (its row in the rail says so), where
    // Allow waits a moment as a question comes to the front (a frame is a 60th of a second).
    assert!(has(&texts(&ctx, &mut a), "Answer it in the window that asks"));
    for _ in 0..70 {
        frame(&ctx, &mut a, vec![]);
    }
    click_top(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.module, mailcraft_engine::Module::Calendar, "allowed: run");
    assert!(a.session.prefs.agents_always.is_empty() && a.session.prefs.ai.always.is_empty(), "allowed once");
    // German, wide and then narrow (a banner again).
    let _de = windows::layout::Dressed::new(egui::vec2(1280.0, 800.0), "de");
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "view.people"})) else { panic!("asked") };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Wartet auf Sie") && has(&t, "Dieser Chat"), "{t:?}");
    let rail = layout_findings(&ctx, &mut a);
    assert!(rail.is_empty(), "the rail reads well in German: {rail:?}");
    let narrow = egui::vec2(800.0, 720.0);
    let _narrow = windows::layout::Dressed::new(narrow, "de");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = drawn_strings(&ctx, &mut a, narrow);
    assert!(has(&t, "Wartet auf Sie: 1") && !has(&t, "Dieser Chat"), "narrow: a banner, no rail: {t:?}");
}

/// The chat `chat` waits on the person in the background: another chat is shown.
pub(super) fn assert_waits(a: &MailApp, chat: &str) {
    assert!(a.session.ai.assistant.chat(chat).is_some_and(mailcraft_engine::Chat::waits_on_person));
}

/// What reads badly in the assistant's part of the window (text cut mid-letter, or over other
/// text), in this frame.
pub(super) fn layout_findings(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let out = sized_frame(ctx, a, size, vec![]);
    // Expanded, the assistant is all the window under the ribbon: its chat and its rail.
    let top = a.ui.panes.iter().find(|(p, _)| *p == crate::Pane::Assistant).map(|(_, r)| r.top()).expect("the assistant shown");
    let ours: Vec<String> = texts_in(&out.shapes)
        .into_iter()
        .filter(|d| d.rect.center().y >= top && !d.text.trim().is_empty())
        .map(|d| d.text.chars().take(20).collect())
        .collect();
    windows::layout::findings(&out.shapes).into_iter().filter(|f| ours.iter().any(|t| f.contains(t.as_str()))).collect()
}

/// An open loop the model proposes has a card of its own: its goal, its first message (whom to,
/// its subject and text), the follow-ups and days it proposed (changeable), what approving allows
/// after; approved there, the loop is started with
/// them (`loop.approveStart`).
#[test]
fn a_proposed_open_loop_is_approved_on_its_card_with_its_follow_ups_and_days() {
    let (mut a, ctx) = ready("assistant-start-loop");
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let start = json!({"goal": "Get the storyboard signed off", "account": "sample", "to": ["dana@client.example"], "subject": "Storyboard",
        "body": "Could you sign it off by Friday?", "follow_ups": 2, "days": 14});
    answers(&mut a, &chat, "", &[("start_loop", start)]);
    let t = texts(&ctx, &mut a);
    for line in [
        "Start an open loop",
        "Get the storyboard signed off",
        "Follow-ups without asking",
        "14 days",
        "Then up to 2 follow-ups to dana@client.example in this conversation go without asking, for 14 days",
        // The first message itself, all of it, and whom it goes to: what's approved is what was read.
        "To: dana@client.example",
        "Subject: Storyboard",
        "Could you sign it off by Friday?",
    ] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(!t.iter().any(|x| x.contains("Start an open loop:")), "not the engine's English line, with what was proposed: {t:?}");
    assert!(a.session.loop_items().is_empty(), "nothing started yet");
    // The card takes its place in its second frame, its folds under the message laid out.
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Queue first message");
    let l = a.session.loop_items().first().cloned().expect("started");
    let approval = l.approval.expect("approved");
    assert_eq!((approval.sends_left, approval.expires_at - approval.approved_at), (2, 14 * 86_400));
}

/// A moment as the cards write it.
fn when(a: &MailApp, at: i64) -> String {
    crate::i18n::date(&mailcraft_engine::model::dates::when_text(at, &a.session.clock))
}

/// Two loops proposed in chat `chat`: one with a first message for Dana, Lee copied, and one
/// that only follows the conversation of the Inbox's first message.
fn two_starts(a: &mut MailApp, chat: &str) {
    let m = a.session.list.iter().find(|m| !m.message_id.trim().is_empty()).cloned().expect("a sample message with a Message-ID");
    let first = json!({"goal": "Get the storyboard signed off", "account": "sample", "to": ["dana@client.example"], "cc": ["lee@client.example"],
        "subject": "Storyboard", "body": "Could you sign it off by Friday?", "follow_ups": 2, "days": 14});
    let track = json!({"goal": "Hear back about the frames", "reply_to": m.key.to_id(), "follow_ups": 1});
    answers(a, chat, "", &[("start_loop", first), ("start_loop", track)]);
}

/// A proposed loop's button says what approving does (fork issue 186): **Queue first message**
/// where a message would go, with when it would leave the Outbox, whom it's from and to, each
/// field on its own, and when what it allows ends; **Track this thread** where nothing is sent.
/// Neither says Approve. The release time follows the hold AI settings give. Tracked, nothing
/// is sent; queued, the message is.
#[test]
fn a_proposed_loops_button_says_what_approving_does_with_its_release_time() {
    let (mut a, ctx) = ready("assistant-start-loop-says");
    // Tall enough for both cards to be in sight at once.
    let _tall = windows::layout::Dressed::new(egui::vec2(1280.0, 2400.0), "");
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let saved = a.session.run("account.setSignature", &json!({"account": "sample", "signature": "Riley of the studio"})).unwrap()["saved"].clone();
    a.session.run("account.signatureDefaults", &json!({"account": "sample", "new": saved, "reply": saved})).unwrap();
    two_starts(&mut a, &chat);
    let from = a.session.account("sample").map(|x| x.config.email.to_lowercase()).unwrap_or_default();
    let now = a.session.clock.now;
    let t = texts(&ctx, &mut a);
    for line in [
        "Queue first message".to_string(),
        "Track this thread".to_string(),
        format!("From: {from}"),
        "To: dana@client.example".to_string(),
        "Cc: lee@client.example".to_string(),
        format!("Held in the Outbox until {}, then sent unless you cancel it", when(&a, now + 5 * 60)),
        // One line tells what happens now from what's allowed later, its end in its zone.
        format!("Queue 1 now · Allow up to 2 more through {} (UTC)", when(&a, now + 14 * 86_400)),
        format!("Send nothing now · Allow 1 more through {} (UTC)", when(&a, now + 30 * 86_400)),
        "Nothing is sent now: the loop waits for a reply in this conversation".to_string(),
        // What the account adds under the message goes too: said.
        "Your signature, added under it as it's sent".to_string(),
    ] {
        assert!(has(&t, &line), "{line}: {t:?}");
    }
    assert_eq!(t.iter().filter(|x| x.contains("Held in the Outbox until")).count(), 1, "only where a message goes: {t:?}");
    assert!(has(&t, "Riley of the studio"), "the signature itself: {t:?}");
    assert!(!has(&t, "Track without sending"), "a new conversation has nothing to follow without its message: {t:?}");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let buttons: Vec<String> = named(&ctx, &mut a, size).into_iter().filter_map(|n| n.label).collect();
    assert!(!buttons.iter().any(|b| b == "Approve"), "the button says what it does: {buttons:?}");
    // The hold changed in AI settings: the card says the new time before the click.
    a.run("options.agentSendHold", json!({"minutes": 20}));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, &format!("Held in the Outbox until {}", when(&a, now + 20 * 60))), "{t:?}");
    // The switch over every message: said where the allowance is.
    a.run("options.agentSendingPaused", json!({"on": true}));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Queue 1 now · Each later message is asked, as Ask before every message is on"), "{t:?}");
    assert!(!has(&t, "Allow up to 2 more"), "what holds is said, not what was chosen: {t:?}");
    a.run("options.agentSendingPaused", json!({"on": false}));

    click_named(&ctx, &mut a, "Track this thread");
    let tracked = a.session.loop_items().first().cloned().expect("tracked");
    assert_eq!((tracked.goal.as_str(), tracked.state.clone(), tracked.sends.len()), ("Hear back about the frames", LoopState::Waiting, 0));
    click_named(&ctx, &mut a, "Queue first message");
    let queued = a.session.loop_items().iter().find(|l| l.goal == "Get the storyboard signed off").cloned().expect("started");
    assert_eq!(queued.sends.len(), 1, "its first message went to the Outbox: {:?}", queued.state);
}

/// The start cards in light, dark and German: both buttons and what they say before the click
/// are drawn, nothing cut or over other text.
#[test]
fn a_proposed_loops_card_reads_in_dark_and_in_german() {
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        let (mut a, ctx) = ready(&format!("assistant-start-loop-{lang}-{dark}"));
        a.ui.dark = Some(dark);
        let _dressed = windows::layout::Dressed::new(egui::vec2(1280.0, 2400.0), lang);
        a.run("assistant.pane", json!({"on": true}));
        a.run("assistant.send", json!({"text": "Chase the storyboard"}));
        let chat = a.ui.assistant.chat.clone().expect("a chat begun");
        two_starts(&mut a, &chat);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let t = texts(&ctx, &mut a);
        let said = if lang == "de" {
            [
                "Erste Nachricht einreihen",
                "Diese Unterhaltung verfolgen",
                "im Postausgang zurückgehalten",
                "Jetzt wird nichts gesendet",
                "1 jetzt einreihen",
            ]
        } else {
            ["Queue first message", "Track this thread", "Held in the Outbox until", "Nothing is sent now", "Queue 1 now"]
        };
        for line in said {
            assert!(has(&t, line), "{lang} dark {dark}: {line}: {t:?}");
        }
        if lang == "de" {
            assert!(!has(&t, "Queue first message") && !has(&t, "Held in the Outbox"), "{t:?}");
        }
        let findings: Vec<String> = layout_findings(&ctx, &mut a).into_iter().filter(|f| said.iter().any(|o| f.contains(o))).collect();
        assert!(findings.is_empty(), "{lang} dark {dark}: {findings:?}");
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
}

/// A first message that answers a conversation can be left out (fork issue 186): the card
/// offers **Track without sending** and says, before the click, that the draft is dropped. Then
/// the loop waits for a reply there, and nothing was sent.
#[test]
fn a_first_message_that_answers_can_be_left_out_to_track_alone() {
    let (mut a, ctx) = ready("assistant-start-loop-alone");
    let _tall = windows::layout::Dressed::new(egui::vec2(1280.0, 2000.0), "");
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let m = a.session.list.iter().find(|m| !m.message_id.trim().is_empty()).cloned().expect("a sample message with a Message-ID");
    let answer =
        json!({"goal": "Settle the frames", "reply_to": m.key.to_id(), "body": "Thanks: the frames will be with you on Thursday.", "follow_ups": 2});
    answers(&mut a, &chat, "", &[("start_loop", answer)]);
    let t = texts(&ctx, &mut a);
    for line in [
        "Queue first message",
        "Track without sending",
        "Track without sending drops this draft: nothing is sent, and the loop waits for a reply in this conversation",
        "Thanks: the frames will be with you on Thursday.",
    ] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(a.session.loop_items().is_empty(), "nothing started yet");
    click_named(&ctx, &mut a, "Track without sending");
    let l = a.session.loop_items().first().cloned().expect("started");
    assert_eq!((l.goal.as_str(), l.state.clone(), l.sends.len()), ("Settle the frames", LoopState::Waiting, 0), "tracked, nothing sent");
    assert_eq!(l.approval.map(|x| x.sends_left), Some(2), "with the follow-ups approved");
    let t = texts(&ctx, &mut a);
    assert!(!has(&t, "Queue first message") && !has(&t, "Track without sending"), "decided: {t:?}");
}
