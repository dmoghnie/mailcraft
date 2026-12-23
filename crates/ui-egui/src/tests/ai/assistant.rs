//! MailCraft's AI assistant in the window: Home › Ask AI opens it; a suggestion asks about the
//! messages selected, pointed at; the answer is shown formatted, a card for each tool, the
//! change it proposes approved from its card and made; the chats listed, one deleted. The model
//! is the test's: its answers are handed to the session.

use super::*;
use mailcraft_engine::AboutKind;
use mailcraft_engine::model::{AiAnswer, AiDone, AiToolCall};

mod agents;
mod always;
mod background;
mod browser_notices;
mod busy;
mod chat;
mod forms;
mod helpers;
mod lines;
mod navigation;
mod notified;
mod plan;
mod results;
mod streaming;
mod versions;
mod waiting;

/// The sample app with a model on this computer that the sample account's mail may go to.
fn ready(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("ai.allow", json!({"account": "sample", "reach": "local"}));
    a.run("ai.saveProfile", json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, ctx)
}

fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    drawn_strings(ctx, a, size)
}

/// The model answers the question chat `chat` waits on with `text`, calling `tools`.
fn answers(a: &mut MailApp, chat: &str, text: &str, tools: &[(&str, serde_json::Value)]) {
    let id = a.session.ai.assistant.asking(chat).expect("the chat waits on its model");
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let answer = AiAnswer { text: text.into(), calls, ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
}

/// The colour `text` is painted in, where the frame has it, and its first line's baseline.
fn painted_at(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Option<(egui::Color32, f32)> {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let out = sized_frame(ctx, a, size, vec![]);
    out.shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.job.text.trim() == text => {
            // A section's own colour, else (a placeholder) the colour the shape is drawn in.
            let own = t.galley.job.sections.first().map(|x| x.format.color).filter(|c| *c != egui::Color32::PLACEHOLDER);
            let row = t.galley.rows.first()?;
            let baseline = t.pos.y + row.pos.y + row.glyphs.first()?.pos.y;
            Some((t.override_text_color.or(own).unwrap_or(t.fallback_color), baseline))
        }
        _ => None,
    })
}

fn painted(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Option<egui::Color32> {
    painted_at(ctx, a, text).map(|(c, _)| c)
}

#[test]
fn the_assistant_asks_about_whats_selected_and_a_change_is_approved_on_its_card() {
    let (mut a, ctx) = ready("assistant-pane");
    click_named(&ctx, &mut a, "Ask AI");
    assert!(a.session.prefs.assistant_pane.shown, "Home › Ask AI opens the pane");
    // The box's row settles in a frame.
    frame(&ctx, &mut a, vec![]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "New chat") && has(&t, "What needs my attention today?"), "{t:?}");
    assert!(has(&t, "localhost:11434"), "where the model is: {t:?}");
    // A message selected: asked about, pointed at.
    let m = a.session.list.first().cloned().unwrap();
    a.run("list.select", json!({"key": m.key.to_id()}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Sum up the selected messages");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let turns = &a.session.ai.assistant.chat(&chat).unwrap().turns;
    assert_eq!(turns[0].context, [mailcraft_engine::ContextItem::Message { id: m.key.to_id() }]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Sum up the selected messages") && has(&t, &m.subject), "what was said, and its message: {t:?}");
    assert!(has(&t, "Stop"), "it can be stopped while it answers");
    // The answer: formatted, a picture shown as a link; a read, and a move proposed beside it,
    // put off (no card) for the model to propose again with any other changes.
    let move_it = ("move_messages", json!({"ids": [m.key.to_id()], "folder": "archive"}));
    answers(
        &mut a,
        &chat,
        "It's about **the review**. ![tracker](https://tracker.example/p.png)",
        &[("read_message", json!({"id": m.key.to_id()})), move_it.clone()],
    );
    let t = texts(&ctx, &mut a);
    for line in ["the review", "tracker", "Read a message"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(!has(&t, "Needs your approval") && !has(&t, "to Archive"), "put off: {t:?}");
    // Proposed again: a card to approve it on.
    answers(&mut a, &chat, "", &[move_it]);
    let t = texts(&ctx, &mut a);
    for line in ["Move", "Needs your approval", "Approve", "Decline"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(a.session.list.iter().any(|x| x.key == m.key), "nothing moved before it's approved");
    // The card takes its place in its second frame, its lines under the change laid out.
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Approve");
    assert!(!a.session.list.iter().any(|x| x.key == m.key), "approved: moved");
    // Made, a step of the reply, whose trail opens as the model goes on.
    settled(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), "Done"));
    answers(&mut a, &chat, "Archived.", &[]);
    assert!(has(&texts(&ctx, &mut a), "Archived."));
    // The chats kept: listed, and the one shown deleted, the pane showing a new chat.
    click_named(&ctx, &mut a, "Chats");
    assert!(has(&texts(&ctx, &mut a), "Sum up the selected messages"), "listed by how it began");
    click_named(&ctx, &mut a, "Delete Sum up the selected messages");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.assistant_heads().is_empty());
    assert_eq!(a.ui.assistant.chat, None);
    click_named(&ctx, &mut a, "Close the AI assistant");
    assert!(!a.session.prefs.assistant_pane.shown);
}

/// No model set up: the pane says where to add one, and the message list has no Ask AI.
#[test]
fn without_a_model_the_assistant_says_where_one_is_set_up() {
    let (mut a, _) = app("assistant-unset");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("assistant.pane", json!({"on": true}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Add a model to ask about your mail"), "{t:?}");
    click_named(&ctx, &mut a, "Set up AI");
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.backstage.as_ref().map(|b| b.page), Some(crate::backstage::Page::Ai(mailcraft_engine::AiSection::Models))));
}

/// Something said to the AI by a command (a `--cmd` script's, an agent's), not from the pane's
/// box: the pane shows that chat, its answer as it comes.
#[test]
fn a_chat_begun_by_a_command_is_the_one_shown() {
    let (mut a, ctx) = ready("assistant-scripted");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "What came in today?") && has(&t, "Stop"), "{t:?}");
    answers(&mut a, &chat, "Two messages.", &[]);
    assert!(has(&texts(&ctx, &mut a), "Two messages."));
}

/// A new chat offers the skills that are on: one clicked begins a chat with it, said as the
/// window shows its name; one turned off isn't offered.
#[test]
fn a_skill_begins_a_chat_from_a_new_chat() {
    let (mut a, ctx) = ready("assistant-skills");
    a.run("assistant.pane", json!({"on": true}));
    a.run("skill.turn", json!({"name": "Tidy my Inbox", "on": false}));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Or begin with a skill") && has(&t, "Catch up") && has(&t, "Answer what waits on me"), "{t:?}");
    assert!(!has(&t, "Tidy my Inbox"), "turned off: {t:?}");
    click_named(&ctx, &mut a, "Catch up");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let c = a.session.ai.assistant.chat(&chat).unwrap();
    assert_eq!((c.skill.as_deref(), c.turns[0].turn.text.as_str()), (Some("Catch up"), "Catch up"));
    assert!(a.session.ai.assistant.asking(&chat).is_some(), "its model asked");
}

/// An answer's sources are listed under it; one the chat saw opens with a click.
#[test]
fn an_answers_sources_are_listed_under_it_and_open() {
    let (mut a, ctx) = ready("assistant-sources");
    let key = |a: &MailApp, subject: &str| a.session.list.iter().find(|m| m.subject == subject).map(|m| m.key.to_id()).unwrap();
    let (story, reply) = (key(&a, "Storyboard review on Thursday"), key(&a, "Re: Storyboard review on Thursday"));
    a.run("list.open", json!({"key": reply}));
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Sum it up", "context": [{"kind": "message", "id": story}]}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let link = mailcraft_engine::assistant_message_link(&story);
    answers(&mut a, &chat, &format!("[The review]({link}) moves to Thursday, as [the studio](https://studio.example/) says."), &[]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Sources:") && has(&t, "The review;") && has(&t, "the studio"), "{t:?}");
    click_named(&ctx, &mut a, "The review;");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.to_id()), Some(story), "opened");
}

/// Ask AI who this is, from a sender's menu, and Research with AI, from a message's More
/// actions: each a chat of its own, shown, what's in the box kept.
#[test]
fn who_is_this_and_research_begin_chats_of_their_own() {
    let (mut a, ctx) = ready("assistant-who");
    let m = a.session.list.iter().find(|m| m.subject == "Storyboard review on Thursday").cloned().unwrap();
    a.run("list.open", json!({"key": m.key.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    a.ui.assistant.draft = "half written".into();
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let at = named(&ctx, &mut a, size).into_iter().find(|n| n.name() == Some(m.from.display())).and_then(|n| n.centre()).expect("the sender");
    click_at(&ctx, &mut a, at, egui::PointerButton::Secondary, egui::Modifiers::NONE);
    click_named(&ctx, &mut a, "Ask AI who this is");
    assert!(a.session.prefs.assistant_pane.shown, "the pane shown");
    let who = a.ui.assistant.chat.clone().expect("a chat begun");
    let first =
        |a: &MailApp, chat: &str| a.session.ai.assistant.chat(chat).map(|c| (c.turns[0].turn.text.clone(), c.turns[0].context.clone())).unwrap();
    let (text, context) = first(&a, &who);
    assert!(text.starts_with(&format!("Who is {}?", m.from)) && context.is_empty(), "{text}");
    assert!(a.ui.assistant.draft.is_empty(), "the new chat has its own composer");

    frame(&ctx, &mut a, vec![]);
    click_last(&ctx, &mut a, "More actions");
    click_last(&ctx, &mut a, "Research with AI");
    let research = a.ui.assistant.chat.clone().expect("a chat begun");
    assert_ne!(research, who, "a chat of its own");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "New chat");
    assert!(a.ui.assistant.chat.is_none());
    assert_eq!(a.ui.assistant.draft, "half written", "the original unsent draft was kept");
    let (text, context) = first(&a, &research);
    assert!(text.starts_with("Research this thread:"), "{text}");
    assert_eq!(context, [mailcraft_engine::ContextItem::Message { id: m.key.to_id() }]);
}

/// A message an answer links to opens with a click: its folder, and the message in it.
#[test]
fn a_message_an_answer_links_to_opens_with_a_click() {
    let (mut a, ctx) = ready("assistant-link");
    a.run("assistant.pane", json!({"on": true}));
    let m = a.session.list.first().cloned().unwrap();
    let id = m.key.to_id();
    a.run("assistant.send", json!({"text": "What's this about?", "context": [{"kind": "message", "id": id}]}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let link = mailcraft_engine::assistant_message_link(&id);
    answers(&mut a, &chat, &format!("It's this one:\n\n- [the message you pointed at]({link}) from Zoe"), &[]);
    // Drawn as a link, in the links' colour; the words around it as text.
    let t = a.ui.tokens;
    assert_eq!(painted(&ctx, &mut a, "the message you pointed at"), Some(t.accent));
    assert_eq!(painted(&ctx, &mut a, "from Zoe"), Some(t.text));
    // On the line of the words around it, not above them.
    let (link, text) = (painted_at(&ctx, &mut a, "the message you pointed at").unwrap().1, painted_at(&ctx, &mut a, "from Zoe").unwrap().1);
    assert!((link - text).abs() < 0.5, "the link's baseline {link}, the text's {text}");
    a.run("folder.open", json!({"account": "sample", "folder": "Archive"}));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.reading.as_ref().is_none_or(|r| r.key != m.key));
    click_named(&ctx, &mut a, "the message you pointed at");
    assert!(matches!(&a.session.view, mailcraft_engine::View::Folder { folder, .. } if *folder == m.key.folder), "{:?}", a.session.view);
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(m.key.clone()));
}

/// An event or a person an answer links to opens with a click: the event in its window, on the
/// calendar's day; the person's card in People.
#[test]
fn an_event_or_a_person_an_answer_links_to_opens_with_a_click() {
    let (mut a, ctx) = ready("assistant-link-pim");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "When's lunch with Jun, and who's Zoe?"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("find_events", json!({"query": "Jun"})), ("find_people", json!({"query": "zoe"}))]);
    // The names the tools gave: what's between the brackets their lines start with.
    let runs = a.session.ai.assistant.chat(&chat).unwrap().runs.clone();
    let name = |n: usize| runs[n].result.split(['[', ']']).nth(1).unwrap().to_string();
    let (event, person) = (name(0), name(1));
    answers(&mut a, &chat, &format!("- [the lunch](mailcraft:{event}) today\n- [who Zoe is](mailcraft:{person})"), &[]);
    chat::open_trail(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Searched the calendar") && has(&t, "Searched the contacts"), "the tools' cards: {t:?}");
    click_named(&ctx, &mut a, "the lunch");
    assert_eq!(a.session.module, mailcraft_engine::Module::Calendar);
    assert!(matches!(&a.ui.dialog, Some(Dialog::Event(f)) if f.summary == "Lunch with Jun"), "the event opens");
    a.ui.dialog = None;
    a.ui.people_view = crate::panes::people::PeopleView::Cards;
    click_named(&ctx, &mut a, "who Zoe is");
    assert_eq!(a.session.module, mailcraft_engine::Module::People);
    assert_eq!(a.ui.person.as_deref(), Some("zoe@sample.mailcraft"));
    assert_eq!(a.ui.people_view, crate::panes::people::PeopleView::People, "the card shown");
    assert!(has(&texts(&ctx, &mut a), "Director"), "Zoe's card");
}

/// A task or a note an answer links to opens with a click: the task's form, or the note in
/// Notes, to write on.
#[test]
fn a_task_or_a_note_an_answer_links_to_opens_with_a_click() {
    let (mut a, ctx) = ready("assistant-link-todo");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "When's the sound stage booked, and what did I note about the poster?"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    answers(&mut a, &chat, "", &[("find_tasks", json!({"query": "sound stage"})), ("find_notes", json!({"query": "poster"}))]);
    let runs = a.session.ai.assistant.chat(&chat).unwrap().runs.clone();
    let name = |n: usize| runs[n].result.split(['[', ']']).nth(1).unwrap().to_string();
    let (task, note) = (name(0), name(1));
    answers(&mut a, &chat, &format!("- [the stage](mailcraft:{task})\n- [the poster note](mailcraft:{note})"), &[]);
    chat::open_trail(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Searched the tasks") && has(&t, "Searched the notes"), "the tools' cards: {t:?}");
    click_named(&ctx, &mut a, "the stage");
    assert_eq!(a.session.module, mailcraft_engine::Module::Tasks);
    assert!(matches!(&a.ui.dialog, Some(Dialog::Task(f)) if f.title == "Book the sound stage"), "the task opens");
    a.ui.dialog = None;
    a.ui.notes_query = "fox".into();
    click_named(&ctx, &mut a, "the poster note");
    assert_eq!(a.session.module, mailcraft_engine::Module::Notes);
    assert_eq!(a.ui.note_edit.as_ref().map(|(uid, _)| uid.as_str()), Some("note-poster@sample.mailcraft"));
    assert!(a.ui.notes_query.is_empty(), "shown, whatever the list was searching for");
}

/// An event the model proposes is a card named as the window's New event, added once Approve is
/// clicked; the answer's link to it opens it.
#[test]
fn an_event_proposed_is_added_from_its_card_and_opens_from_the_answer() {
    let (mut a, ctx) = ready("assistant-new-event");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Remind me tomorrow to zoom the team"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let day = mailcraft_engine::model::dates::day_string(mailcraft_engine::model::dates::today(&a.session.clock) + 1);
    answers(&mut a, &chat, "", &[("add_event", json!({"summary": "Zoom the team", "start": format!("{day}T10:00")}))]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "New event") && has(&t, "Needs your approval"), "{t:?}");
    click_named(&ctx, &mut a, "Approve");
    let run = a.session.ai.assistant.chat(&chat).unwrap().runs[0].clone();
    assert_eq!(run.state, mailcraft_engine::RunState::Done, "{}", run.result);
    let name = run.result.trim_end_matches('.').rsplit(' ').next().unwrap().to_string();
    answers(&mut a, &chat, &format!("[Zoom the team](mailcraft:{name}) is in your calendar."), &[]);
    click_named(&ctx, &mut a, "Zoom the team");
    assert_eq!(a.session.module, mailcraft_engine::Module::Calendar);
    assert!(matches!(&a.ui.dialog, Some(Dialog::Event(f)) if f.summary == "Zoom the team"), "the event opens");
}

/// A model with a long name (Ollama's `owner/Model-Name:tag`) is named in a line that fits the
/// pane, cut short: it stretched the pane past the width it was set to, and where the window
/// had no room for that, the pane's left side (its title, the model, the cards' buttons) was
/// cut off.
#[test]
fn a_long_model_name_keeps_the_pane_within_its_width() {
    let (mut a, ctx) = ready("assistant-long-model");
    let long = "orcarouter/Qwen3.8-27B-Uncensored:mlx-4bit";
    a.run("ai.saveProfile", json!({"id": "p1", "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": long}));
    a.run("assistant.pane", json!({"on": true, "width": 320}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let all = named(&ctx, &mut a, size);
    let pane = a.ui.panes.iter().find(|(p, _)| *p == crate::Pane::Assistant).map(|(_, r)| *r).expect("the pane shown");
    assert!(pane.width() <= 321.0, "the pane is {} wide, not the 320 it was set to", pane.width());
    for label in ["Model", "Close the AI assistant", "Send"] {
        let r = all.iter().find(|n| n.label.as_deref() == Some(label)).and_then(|n| n.rect).unwrap_or_else(|| panic!("no {label}"));
        assert!(pane.expand(1.0).contains_rect(r), "{label} at {r:?}, outside the pane {pane:?}");
    }
}

/// A script the model ran shows on a card of its own, saying what it does; its code and a card
/// for each call it made unfold under it.
#[test]
fn a_script_shows_on_its_card_and_its_code_and_calls_unfold_under_it() {
    let (mut a, ctx) = ready("assistant-script");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.run(
        "ai.saveProfile",
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "scripts": true}),
    );
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(&mut a, &chat, "", &[("run_script", json!({"script": "find_messages(#{limit: 3}).total", "what": "Count the newest"}))]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Ran a script") && has(&t, "Count the newest") && has(&t, "The script"), "{t:?}");
    assert!(!has(&t, "Searched the mail"), "folded: {t:?}");
    click_named(&ctx, &mut a, "The script");
    // Unfolded once it's done opening.
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "find_messages(#{limit: 3}).total") && has(&t, "Searched the mail"), "{t:?}");
}

/// A change a script proposes shows on a card of its own under the script, unfolded, and is
/// approved there.
#[test]
fn a_change_a_script_proposes_is_approved_on_its_card() {
    let (mut a, ctx) = ready("assistant-script-change");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.run(
        "ai.saveProfile",
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "scripts": true}),
    );
    let m = a.session.list.first().cloned().unwrap();
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    let script = r#"let m = find_messages(#{limit: 1}).messages[0]; move_messages(#{ids: [m.id], folder: "archive"}).proposed"#;
    answers(&mut a, &chat, "", &[("run_script", json!({"script": script, "what": "Archive the newest"}))]);
    // Waiting on the person, the trail is folded; its change to approve isn't.
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Approve") && !has(&t, "Ran a script"), "{t:?}");
    chat::open_trail(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    for line in ["Ran a script", "Move", "Needs your approval", "Approve", "Decline"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(!has(&t, "Searched the mail"), "its reads stay folded: {t:?}");
    click_named(&ctx, &mut a, "Approve");
    assert!(!a.session.list.iter().any(|x| x.key == m.key), "approved: moved");
    settled(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), "Done"));
}

/// Frames enough for a fold opening or closing to be done.
fn settled(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..20 {
        frame(ctx, a, vec![]);
    }
}

/// A script waiting for the answer to its question says so on its card; its question unfolds
/// under it.
#[test]
fn a_script_waiting_for_its_question_says_so() {
    let (mut a, ctx) = ready("assistant-script-asks");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.run(
        "ai.saveProfile",
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "scripts": true}),
    );
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(&mut a, &chat, "", &[("run_script", json!({"script": r#"ask("Is anything urgent?")"#}))]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Ran a script") && has(&t, "Waiting for the answer…") && !has(&t, "Downloading the message…"), "{t:?}");
    click_named(&ctx, &mut a, "The script");
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&texts(&ctx, &mut a), "Asked the model"));
}

/// A question that failed says why, with Try again, which asks again; a stopped answer says
/// it was stopped.
#[test]
fn a_failed_question_is_tried_again_from_the_pane() {
    let (mut a, ctx) = ready("assistant-again");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    let q = a.session.ai.assistant.asking(&chat).expect("asked");
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id: q, text: "So far".into(), thinking: String::new() } });
    a.run("assistant.stop", json!({"chat": chat}));
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "So far") && has(&t, "Stopped") && has(&t, "Retry answer") && !has(&t, "Try again"), "{t:?}");
    click_named(&ctx, &mut a, "Retry answer");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.ai.assistant.asking(&chat).is_some(), "asked again");
    let q = a.session.ai.assistant.asking(&chat).expect("asked");
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: None, error: Some("the model's server: HTTP 503".into()) } });
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Retry answer") && !has(&t, "So far"), "{t:?}");
}

/// A script the model proposes to keep has its card, to approve, with its code under it; kept,
/// it's listed.
#[test]
fn a_script_proposed_to_be_kept_is_approved_from_its_card() {
    let (mut a, ctx) = ready("assistant-keep-script");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.run(
        "ai.saveProfile",
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "scripts": true}),
    );
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Keep that"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    let keep = json!({"name": "unread_count", "about": "How many messages are unread", "script": "find_messages(#{query: \"is:unread\"}).total"});
    answers(&mut a, &chat, "", &[("keep_script", keep)]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Keep a script") && has(&t, "The script") && has(&t, "Approve"), "{t:?}");
    click_named(&ctx, &mut a, "Approve");
    frame(&ctx, &mut a, vec![]);
    let kept = a.session.run("script.list", &json!({})).unwrap();
    assert!(kept["scripts"].as_array().unwrap().iter().any(|k| k["name"] == "unread_count"), "{kept}");
}

/// The last control named `label` in the window, clicked (a menu's item is drawn over the rest).
fn click_last(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let all = named(ctx, a, size);
    let at = all.iter().filter(|n| n.name() == Some(label)).filter_map(Named::centre).next_back();
    let at = at.unwrap_or_else(|| panic!("no {label} to click: {:?}", all.iter().filter_map(Named::name).collect::<Vec<_>>()));
    click(ctx, a, at);
}

/// A conversation summed up from its message's More actions: a card at the top of the reading
/// pane shows what's written as it comes and the model writing it, then the summary; Close lets
/// it go.
#[test]
fn a_conversation_is_summed_up_from_more_actions_and_closed() {
    let (mut a, ctx) = ready("assistant-summary");
    let key = a.session.list.iter().find(|m| m.subject == "Re: Storyboard review on Thursday").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": key.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_last(&ctx, &mut a, "More actions");
    click_last(&ctx, &mut a, "Summarize with AI");
    let id = a.session.about_message(&key, AboutKind::Summary).and_then(|s| s.asking).expect("asked for, on its way");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Summary") && has(&t, "Summarizing…") && has(&t, "small at localhost:11434"), "{t:?}");
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id, text: "- Zoe wants scenes 4 to 7".into(), thinking: String::new() } });
    assert!(has(&texts(&ctx, &mut a), "Zoe wants scenes 4 to 7"), "what came so far");
    let answer = AiAnswer { text: "- Zoe wants scenes 4 to 7 on Thursday.".into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Zoe wants scenes 4 to 7 on Thursday.") && !has(&t, "Summarizing…"), "{t:?}");
    click_last(&ctx, &mut a, "Close the summary");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.about_message(&key, AboutKind::Summary).is_none(), "let go");
    assert!(!has(&texts(&ctx, &mut a), "Zoe wants scenes 4 to 7 on Thursday."));
}

/// A message translated from its More actions: a card of its own at the top of the reading pane,
/// what's written shown as it comes.
#[test]
fn a_message_is_translated_from_more_actions() {
    let (mut a, ctx) = ready("assistant-translation");
    let key = a.session.list.iter().find(|m| m.subject == "Storyboard review on Thursday").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": key.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_last(&ctx, &mut a, "More actions");
    click_last(&ctx, &mut a, "Translate with AI");
    let id = a.session.about_message(&key, AboutKind::Translation).and_then(|w| w.asking).expect("asked for, on its way");
    assert!(a.session.about_message(&key, AboutKind::Summary).is_none(), "a translation alone");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Translation") && has(&t, "Translating…"), "{t:?}");
    let answer = AiAnswer { text: "Bonjour Riley, l'animatique est en bonne forme.".into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    assert!(has(&texts(&ctx, &mut a), "Bonjour Riley, l'animatique est en bonne forme."));
    click_last(&ctx, &mut a, "Close the translation");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.about_message(&key, AboutKind::Translation).is_none(), "closed");
}

/// What's to act on in a message, found from its More actions: a card lists the dates, tasks,
/// amounts and tracking numbers found; Add to calendar and Add to tasks open a New event and a
/// New task filled in from them, nothing made until they're saved; Close lets it go.
#[test]
fn dates_and_tasks_are_found_from_more_actions() {
    let (mut a, ctx) = ready("assistant-facts");
    let key = a.session.list.iter().find(|m| m.subject == "Storyboard review on Thursday").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": key.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_last(&ctx, &mut a, "More actions");
    click_last(&ctx, &mut a, "Find dates and tasks with AI");
    let id = a.session.about_message(&key, AboutKind::Facts).and_then(|w| w.asking).expect("asked for, on its way");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Found in this message") && has(&t, "Looking for dates and tasks…"), "{t:?}");
    let text = r#"{"events": [{"title": "Storyboard review", "start": "2026-11-26T14:30", "end": "2026-11-26T15:30", "place": "Room 2"}],
        "tasks": [{"title": "Send the revised frames", "due": "2026-11-25"}], "amounts": [], "tracking": [{"carrier": "DHL", "number": "JD0123456789"}]}"#;
    let answer = AiAnswer { text: text.into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|s| s.starts_with("Storyboard review · ") && s.ends_with(" · Room 2")) && has(&t, "DHL JD0123456789"), "{t:?}");
    let tasks_before = a.session.pim.values().map(|p| p.tasks.len()).sum::<usize>();
    click_last(&ctx, &mut a, "Add to calendar");
    match &a.ui.dialog {
        Some(Dialog::Event(f)) => {
            assert_eq!((f.summary.as_str(), f.location.as_str(), f.date.as_str()), ("Storyboard review", "Room 2", "2026-11-26"))
        }
        _ => panic!("a New event"),
    }
    a.ui.dialog = None;
    click_last(&ctx, &mut a, "Add to tasks");
    match &a.ui.dialog {
        Some(Dialog::Task(f)) => assert_eq!((f.title.as_str(), f.due.as_str()), ("Send the revised frames", "2026-11-25")),
        _ => panic!("a New task"),
    }
    a.ui.dialog = None;
    assert_eq!(a.session.pim.values().map(|p| p.tasks.len()).sum::<usize>(), tasks_before, "nothing made until it's saved");
    click_last(&ctx, &mut a, "Close what was found");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.about_message(&key, AboutKind::Facts).is_none(), "let go");
}

/// A file summed up from its menu: a card named after the file shows what's written about it;
/// Close lets it go.
#[test]
fn a_file_is_summed_up_from_its_menu() {
    let (mut a, ctx) = ready("assistant-file");
    let key = a.session.list.iter().find(|m| m.subject == "Storyboard review on Thursday").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": key.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_last(&ctx, &mut a, "More options");
    click_last(&ctx, &mut a, "Summarize with AI");
    let index = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.attachments[0].index).unwrap();
    let id = a.session.about_message(&key, AboutKind::Attachment(index)).and_then(|w| w.asking).expect("asked for, on its way");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Reading the file…") && t.iter().filter(|s| s.as_str() == "colour-key.png").count() >= 2, "the chip and the card: {t:?}");
    let answer = AiAnswer { text: "A colour key: four swatches.".into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    assert!(has(&texts(&ctx, &mut a), "A colour key: four swatches."));
    click_last(&ctx, &mut a, "Close the file's summary");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.about_message(&key, AboutKind::Attachment(index)).is_none(), "let go");
}

/// The writing style in AI settings: Learn from my sent mail asks the model, said while
/// it's learned; the style kept shows in its box.
#[test]
fn the_writing_style_is_learned_from_options() {
    // Tall enough for the whole Options page.
    let _tall = windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    let (mut a, ctx) = ready("assistant-style");
    a.run("ui.aiSettings", json!({"section": "assistant"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&texts(&ctx, &mut a), "Your writing style"));
    click_last(&ctx, &mut a, "Learn from my sent mail");
    assert_eq!(a.session.style_shown()["learning"], true);
    assert!(has(&texts(&ctx, &mut a), "Learning from your sent mail…"));
    a.run("ai.setStyle", json!({"text": "Warm, brief."}));
    frame(&ctx, &mut a, vec![]);
    assert!(texts(&ctx, &mut a).iter().any(|s| s.contains("Warm, brief.")), "the style in its box");
}

/// Draft replies, beside each account's reach in AI settings: only once Needs me is on;
/// ticked, the account's mail that needs the person gets replies drafted.
#[test]
fn replies_are_drafted_for_an_account_from_options() {
    // Tall enough for the whole Options page.
    let _tall = windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    let (mut a, ctx) = ready("assistant-drafting");
    a.run("ui.aiSettings", json!({"section": "accounts"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_last(&ctx, &mut a, "Draft replies");
    assert!(a.session.prefs.ai.auto_drafts.is_empty(), "not before Needs me is on");
    a.run("ai.needsMe", json!({"on": true}));
    frame(&ctx, &mut a, vec![]);
    click_last(&ctx, &mut a, "Draft replies");
    assert!(a.session.prefs.ai.auto_drafts.contains("sample"));
}

/// How the replies went, from the chats menu: the chat shown's replies, each with its model,
/// its counts, its tools and how it ended.
#[test]
fn how_the_replies_went_is_shown_from_the_chats_menu() {
    let (mut a, ctx) = ready("assistant-replies");
    click_named(&ctx, &mut a, "Ask AI");
    let sent = a.session.run("assistant.send", &json!({"text": "What does Zoe want?"})).unwrap();
    let chat = sent["chat"].as_str().unwrap().to_string();
    a.ui.assistant.chat = Some(chat.clone());
    answers(&mut a, &chat, "Let me look.", &[("list_folders", json!({}))]);
    answers(&mut a, &chat, "The revised frames.", &[]);
    frame(&ctx, &mut a, vec![]);
    assert!(texts(&ctx, &mut a).iter().any(|t| t.starts_with('≈') && t.contains(" of 29k")), "the chat's context line");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Chats");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "How the replies went…");
    assert!(matches!(&a.ui.dialog, Some(Dialog::Replies { chat: Some(c) }) if *c == chat), "{:?}", a.ui.dialog);
    // A modal is sized in its first frame and drawn from the next.
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    for line in [
        "How the replies went",
        "Answered",
        "Local · small",
        "Questions: 2 · Steps: 1",
        "1 · small",
        "2 · small",
        "4,096 reserved for output",
        "Estimated input:",
        "32,768 context window",
        "list_folders: Ran",
    ] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    // Token counts are grouped as the language writes numbers, as Spending writes them.
    let german = windows::layout::Dressed::new(egui::vec2(1280.0, 800.0), "de");
    frame(&ctx, &mut a, vec![]);
    let t = texts(&ctx, &mut a);
    drop(german);
    assert!(t.iter().any(|x| x.contains("4.096") && x.contains("32.768")), "{t:?}");
    assert!(t.iter().any(|x| x.starts_with('≈') && x.contains(" von 29k")), "the chat's own line: {t:?}");
}

/// What a reply cost, where its model's prices are known, and a reply stopped at what its
/// model may cost for one, in How the replies went.
#[test]
fn what_a_reply_cost_and_its_stop_are_shown_in_how_the_replies_went() {
    let (mut a, ctx) = ready("assistant-replies-cost");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    a.run(
        "ai.saveProfile",
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "prices": {"read": 1_000_000, "written": 1_000_000}, "spendReply": 1}),
    );
    click_named(&ctx, &mut a, "Ask AI");
    let sent = a.session.run("assistant.send", &json!({"text": "Look around"})).unwrap();
    let chat = sent["chat"].as_str().unwrap().to_string();
    a.ui.assistant.chat = Some(chat.clone());
    answers(&mut a, &chat, "Let me look.", &[("list_folders", json!({}))]);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Chats");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "How the replies went…");
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    for line in ["Stopped: it cost too much", "Cost: 0.0"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
}

/// The model's thinking: in a box of its own as it comes, with how long it has been thinking;
/// once answered, folded under how long the step took. An answer that is all thinking opens it,
/// says what to change, and opens its model's settings with a click.
#[test]
fn thinking_shows_how_long_it_took_and_an_answer_that_is_all_thinking_says_what_to_change() {
    let (mut a, ctx) = ready("assistant-thinking");
    click_named(&ctx, &mut a, "Ask AI");
    // Sent 75 seconds before the window's clock.
    a.session.set_clock(NOW - 75, 0);
    let sent = a.session.run("assistant.send", &json!({"text": "Sort my old mail"})).unwrap();
    let chat = sent["chat"].as_str().unwrap().to_string();
    a.ui.assistant.chat = Some(chat.clone());
    let id = a.session.ai.assistant.asking(&chat).unwrap();
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id, text: String::new(), thinking: "Counting the old mail first.".into() } });
    frame(&ctx, &mut a, vec![]);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Thinking…") && has(&t, " · 1 min") && has(&t, "Counting the old mail first."), "{t:?}");

    let answer = AiAnswer { thinking: "Counting the old mail first, one by one.".into(), cut: true, ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Reasoning · 1 min") && has(&t, "Counting the old mail first, one by one."), "open: {t:?}");
    assert!(t.iter().any(|l| l.starts_with("It spent its whole answer thinking")), "{t:?}");
    assert!(!has(&t, "The answer was cut short at the longest answer set for this model."), "{t:?}");
    click_named(&ctx, &mut a, "Change Local");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::AiModel(f)) = a.ui.dialog.as_ref() else { panic!("the model's dialog: {:?}", a.ui.dialog) };
    assert_eq!(f.name, "Local");
}

/// Said while it answers: Steer puts it in at its next step and Queue keeps it for after the
/// answer, each shown above the box; Change takes one back into the box; the answer ended, what
/// steers is said.
#[test]
fn said_while_it_answers_waits_above_the_box() {
    let (mut a, ctx) = ready("assistant-held");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What came in today?"}));
    let chat = a.ui.assistant.chat.clone().expect("the pane shows the chat begun");
    let first = a.session.ai.assistant.asking(&chat).expect("asked");
    a.ui.assistant.draft = "Only from Zoe".into();
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Steer");
    frame(&ctx, &mut a, vec![]);
    a.ui.assistant.draft = "Then archive them".into();
    click_named(&ctx, &mut a, "Queue");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.assistant.draft.is_empty());
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "At its next step") && has(&t, "After its answer") && has(&t, "Only from Zoe"), "{t:?}");
    // AccessKit node order need not follow the layout. Edit the queued message's own row.
    let nodes = named(&ctx, &mut a, windows::layout::SIZE.with(std::cell::Cell::get));
    let row = nodes.iter().find(|n| n.name() == Some("After its answer")).and_then(Named::centre).expect("queued row");
    let change = nodes
        .iter()
        .filter(|n| n.name() == Some("Change"))
        .filter_map(|n| n.rect)
        .find(|rect| rect.y_range().contains(row.y))
        .expect("change button in the queued row");
    click(&ctx, &mut a, change.center());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.ui.assistant.draft, "Then archive them", "back in the box");
    assert_eq!(a.session.ai.assistant.chat(&chat).unwrap().pending.len(), 1);
    a.session.apply(MailEvent::Ai {
        done: AiDone::Answered {
            id: first,
            answer: Some(mailcraft_engine::model::AiAnswer { text: "Two.".into(), ..Default::default() }),
            error: None,
        },
    });
    assert!(a.session.ai.assistant.asking(&chat).is_some(), "what steered is said");
    assert!(a.session.ai.assistant.chat(&chat).unwrap().pending.is_empty());
}

#[test]
fn switching_live_chats_restores_their_own_unsent_text_and_context() {
    let (mut a, ctx) = ready("assistant-switch-draft");
    a.run("assistant.pane", json!({"on":true}));
    a.run("assistant.send", json!({"text":"First request"}));
    let first = a.ui.assistant.chat.clone().unwrap();
    a.ui.assistant.draft = "First draft".into();
    let context = mailcraft_engine::ContextItem::Folder { account: "sample".into(), folder: "INBOX".into() };
    a.ui.assistant.point_at(vec![context.clone()]);
    a.run("assistant.send", json!({"text":"Second request"}));
    let second = a.ui.assistant.chat.clone().unwrap();
    assert_ne!(first, second);
    assert!(a.ui.assistant.draft.is_empty() && a.ui.assistant.context.is_empty());
    a.ui.assistant.draft = "Second draft".into();
    answers(&mut a, &first, "First reply while away", &[]);
    a.act(crate::Action::OpenChat(first.clone()));
    assert_eq!(a.ui.assistant.draft, "First draft");
    assert_eq!(a.ui.assistant.context, vec![context]);
    assert!(has(&texts(&ctx, &mut a), "First reply while away"));
    a.act(crate::Action::OpenChat(second));
    assert_eq!(a.ui.assistant.draft, "Second draft");
    assert!(a.ui.assistant.context.is_empty());
}

#[test]
fn the_chat_picker_reopens_on_the_selected_page() {
    let (mut a, ctx) = ready("assistant-picker-pages");
    click_named(&ctx, &mut a, "Ask AI");
    for n in 1..=13 {
        let title = format!("History item {n:02}");
        let result = a.session.run("assistant.send", &json!({"text":title})).unwrap();
        if n == 13 {
            answers(&mut a, result["chat"].as_str().unwrap(), "", &[("add_task", json!({"title":"Review history"}))]);
        } else {
            answers(&mut a, result["chat"].as_str().unwrap(), "Done", &[]);
        }
    }
    click_named(&ctx, &mut a, "Chats");
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    let accessible = named_in(&sized_frame(&ctx, &mut a, size, vec![]));
    assert!(accessible.iter().any(|node| node.name() == Some("History item 13")));
    assert!(accessible.iter().any(|node| node.name() == Some("Next")));
    assert!(!accessible.iter().any(|node| node.name() == Some("Add the selected messages")), "only the active history pane receives focus");
    let first = texts(&ctx, &mut a);
    assert!(has(&first, "Needs your approval"));
    assert!(has(&first, "History item 13") && !has(&first, "History item 01"));
    click_named(&ctx, &mut a, "Next");
    click_named(&ctx, &mut a, "History item 01");
    click_named(&ctx, &mut a, "Chats");
    frame(&ctx, &mut a, vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    assert!(!has(&texts(&ctx, &mut a), "Previous"), "Enter opens the selected chat");
    click_named(&ctx, &mut a, "Chats");
    click_named(&ctx, &mut a, "Previous");
    assert!(has(&texts(&ctx, &mut a), "History item 13"));
}

#[test]
fn expanding_and_docking_chat_keeps_the_selected_session_and_draft() {
    let (mut a, ctx) = ready("assistant-workspace");
    click_named(&ctx, &mut a, "Ask AI");
    click_named(&ctx, &mut a, "What needs my attention today?");
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    a.ui.assistant.draft = "An unfinished follow-up".into();
    let width = |a: &MailApp| a.ui.panes.iter().find(|(pane, _)| *pane == crate::Pane::Assistant).expect("assistant shown").1.width();
    let docked_width = width(&a);
    click_named(&ctx, &mut a, "Expand assistant");
    frame(&ctx, &mut a, vec![]);
    let tree = sized_frame(&ctx, &mut a, windows::layout::SIZE.with(std::cell::Cell::get), vec![]).platform_output.accesskit_update.unwrap();
    assert!(tree.nodes.iter().any(|(id, node)| id == &tree.focus && node.label() == Some("Dock assistant")));
    assert!(width(&a) > docked_width + 200.0);
    assert!(a.ui.panes.iter().all(|(pane, _)| *pane != crate::Pane::List));
    click_named(&ctx, &mut a, "Dock assistant");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::List));
    assert!((width(&a) - docked_width).abs() <= 1.0);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()));
    assert_eq!(a.ui.assistant.draft, "An unfinished follow-up");
}

#[test]
fn a_narrow_mail_window_still_opens_the_assistant() {
    let (mut a, ctx) = ready("narrow-assistant");
    a.run("assistant.pane", json!({"on": true}));
    let size = egui::vec2(800.0, 720.0);
    sized_frame(&ctx, &mut a, size, vec![]);
    assert!(a.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::Assistant));
    assert!(a.ui.panes.iter().all(|(pane, _)| *pane != crate::Pane::List));
    a.run("assistant.pane", json!({"on": false}));
    sized_frame(&ctx, &mut a, size, vec![]);
    assert!(a.ui.panes.iter().any(|(pane, _)| *pane == crate::Pane::List));
}
