//! An answer streamed to the window (fork issue 43): what came of it shows while the question
//! waits, the status over the box saying Thinking… until its text comes and Answering… then
//! (while it only thinks, the thinking's end shows under Reasoning); the
//! whole answer takes its place once it comes, said once.
use super::*;

/// What came so far of the answer chat `chat` waits on: `text` and `thinking`, since the last.
fn part(a: &mut MailApp, chat: &str, text: &str, thinking: &str) {
    let id = a.session.ai.assistant.asking(chat).expect("the chat waits on its model");
    a.session.apply(MailEvent::Ai { done: AiDone::Part { id, text: text.into(), thinking: thinking.into() } });
}

/// How many of the strings drawn say `what`.
fn times(t: &[String], what: &str) -> usize {
    t.iter().filter(|x| x.contains(what)).count()
}

/// A few frames, for what came to show; what's drawn then.
fn settle(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
    texts(ctx, a)
}

/// The text that came shows as it comes, the status saying Answering…; the whole answer
/// replaces it once it's answered, said once, and Answering… goes.
#[test]
fn a_streamed_answer_shows_as_it_comes_and_the_whole_one_replaces_it() {
    let (mut a, ctx) = ready("assistant-43-stream");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "What did Zoe send?"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Thinking…") && !has(&t, "The revised"), "nothing came yet: {t:?}");
    part(&mut a, &chat, "The revised", "");
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "The revised") && has(&t, "Answering…"), "what came, while it answers: {t:?}");
    assert!(!has(&t, "Thinking…"), "it isn't thinking: {t:?}");
    part(&mut a, &chat, " frames are in.", "");
    let t = settle(&ctx, &mut a);
    assert_eq!(times(&t, "The revised frames are in."), 1, "the parts joined, once: {t:?}");
    answers(&mut a, &chat, "The revised frames are in.", &[]);
    assert!(a.session.ai.assistant.asking(&chat).is_none(), "answered");
    let t = settle(&ctx, &mut a);
    assert_eq!(times(&t, "The revised frames are in."), 1, "the answer, said once: {t:?}");
    assert_eq!(times(&t, "The revised"), 1, "no part of it left beside it: {t:?}");
    assert!(!has(&t, "Answering…"), "no longer answering: {t:?}");
}

/// While it only thinks, Thinking… and what it thought show; once text comes, the text does,
/// the status saying Answering…; answered, the thinking is folded under Reasoning and the answer said once.
#[test]
fn a_streamed_answers_thinking_shows_until_its_text_comes() {
    let (mut a, ctx) = ready("assistant-43-thinking");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Sum up my week"}));
    let chat = a.ui.assistant.chat.clone().expect("a chat");
    part(&mut a, &chat, "", "Count the meetings first.");
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Thinking…") && has(&t, "Count the meetings first."), "its thinking, as it comes: {t:?}");
    assert!(!has(&t, "Answering…"), "nothing said yet: {t:?}");
    part(&mut a, &chat, "Three meetings this week.", "");
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Three meetings this week.") && has(&t, "Answering…"), "its text, as it comes: {t:?}");
    assert!(!has(&t, "Thinking…") && !has(&t, "Count the meetings first."), "the thinking gives way to the text: {t:?}");
    let id = a.session.ai.assistant.asking(&chat).expect("still waits");
    let answer = AiAnswer { text: "Three meetings this week.".into(), thinking: "Count the meetings first.".into(), ..AiAnswer::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(answer), error: None } });
    let t = settle(&ctx, &mut a);
    assert_eq!(times(&t, "Three meetings this week."), 1, "the answer, said once: {t:?}");
    assert!(has(&t, "Reasoning"), "its thinking, folded: {t:?}");
    assert!(!has(&t, "Count the meetings first.") && !has(&t, "Thinking…") && !has(&t, "Answering…"), "{t:?}");
}

/// While a model sums up the start of a chat left out for room, the chat says so, with no Try
/// again; the summary in, the chat's own question goes.
#[test]
fn summing_up_a_chats_start_shows_until_its_question_goes() {
    let (mut a, ctx) = ready("assistant-summing");
    let id = a.session.prefs.ai.profiles[0].id.clone();
    let small =
        json!({"id": id, "name": "Local", "api": "openAi", "url": "http://localhost:11434/v1", "model": "small", "context": 16384, "maxTokens": 512});
    a.run("ai.saveProfile", small);
    a.run("assistant.pane", json!({"on": true}));
    let story = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("assistant.send", json!({"text": "What's this about?", "context": [{"kind": "message", "id": story}]}));
    let chat = a.ui.assistant.chat.clone().expect("a chat begun");
    answers(&mut a, &chat, "A review on Thursday.", &[]);
    for n in 0..10 {
        a.run("assistant.send", json!({"chat": chat, "text": format!("{}{n}", "word ".repeat(1500))}));
        if a.session.ai.assistant.summarising(&chat).is_some() {
            break;
        }
        answers(&mut a, &chat, "Noted.", &[]);
    }
    let q = a.session.ai.assistant.summarising(&chat).expect("its start summed up");
    let t = settle(&ctx, &mut a);
    assert!(has(&t, "Summing up the start of the chat…") && !has(&t, "Retry answer"), "{t:?}");
    let summary = mailcraft_engine::model::AiAnswer { text: "Asked about a review on Thursday.".into(), ..Default::default() };
    a.session.apply(MailEvent::Ai { done: AiDone::Answered { id: q, answer: Some(summary), error: None } });
    let t = settle(&ctx, &mut a);
    assert!(!has(&t, "Summing up the start of the chat…") && has(&t, "Thinking…"), "{t:?}");
}
