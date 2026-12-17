//! A session whose chats the tests answer as a model would: the questions queued, and the
//! answers and tool calls given back. Two models: one on this computer, asked by default, and
//! one in the cloud. The sample account's mail may go only to the one on this computer.

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiToolCall, AiWork, Event, Job, MessageKey, Summary};
use serde_json::{Value, json};

use super::super::{Book, By, Change, NewFact, Writer};
use crate::Session;
use crate::tests::{file_in, sample_session};

/// The models: on this computer, and in the cloud.
pub(super) struct Models {
    pub local: String,
    pub cloud: String,
}

/// A sample session whose mail may go to a model on this computer alone, which chats ask.
pub(super) fn ready(name: &str) -> (Session, Models) {
    let mut s = sample_session(name);
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let saved = |s: &mut Session, v: Value| s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string();
    let local = saved(&mut s, json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"}));
    let cloud = saved(
        &mut s,
        json!({"name": "Cloud", "api": "anthropic", "url": "https://api.anthropic.com/v1", "model": "claude-opus-5-5", "key": "sk-secret-0123456789"}),
    );
    s.run("ai.use", &json!({"task": "chat", "profile": local})).unwrap();
    s.take_jobs();
    (s, Models { local, cloud })
}

/// The questions queued, each with its id and what it asks.
pub(super) fn questions(s: &mut Session) -> Vec<(u64, AiChat)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Ask { id, chat, .. } } => Some((id, chat)),
            _ => None,
        })
        .collect()
}

/// The one question queued.
pub(super) fn question(s: &mut Session) -> (u64, AiChat) {
    let mut q = questions(s);
    assert_eq!(q.len(), 1, "one question");
    q.remove(0)
}

/// `text` said in chat `chat` (none: a new one), asking `profile` when given; the chat's id.
pub(super) fn send(s: &mut Session, chat: Option<&str>, text: &str, profile: Option<&str>) -> String {
    let mut v = json!({"text": text});
    if let Some(c) = chat {
        v["chat"] = json!(c);
    }
    if let Some(p) = profile {
        v["profile"] = json!(p);
    }
    s.run("assistant.send", &v).unwrap()["chat"].as_str().unwrap().to_string()
}

/// The model answers question `id` with `text` and calls of `tools` (each a name and its input),
/// `call_0` on.
pub(super) fn calls(s: &mut Session, id: u64, text: &str, tools: &[(&str, Value)]) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let a = AiAnswer { text: text.into(), calls, ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

/// Question `id` fails at its server.
pub(super) fn fails(s: &mut Session, id: u64) {
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: None, error: Some("the server is down".into()) } });
}

/// What the tools gave back in the last turn of `asked`, in order.
pub(super) fn results(asked: &AiChat) -> Vec<String> {
    asked.turns.last().map(|t| t.results.iter().map(|r| r.content.clone()).collect()).unwrap_or_default()
}

/// The chat as `assistant.chat` gives it.
pub(super) fn chat(s: &mut Session, id: &str) -> Value {
    s.run("assistant.chat", &json!({"chat": id})).unwrap()["chat"].clone()
}

/// `text` remembered, pinned or not, as if a chat holding the sample account's mail wrote it.
pub(super) fn from_sample(s: &mut Session, text: &str, pinned: bool) -> Change {
    let writer = Writer { by: By::Assistant { chat: "earlier".into() }, sources: vec!["sample".into()], ..Writer::default() };
    let new = NewFact { text: text.into(), pinned, ..NewFact::default() };
    s.memory_write(|book: &Book, at| book.add(new, &writer, at)).unwrap()
}

/// `text` remembered by the person, pinned or not: their own words, from no account.
pub(super) fn said_by_person(s: &mut Session, text: &str, pinned: bool) -> String {
    let v = s.run("memory.add", &json!({"text": text, "kind": "business", "pinned": pinned})).unwrap();
    v["id"].as_str().unwrap().to_string()
}

/// A message arriving in the sample Inbox, unread, as uid `uid`, with `subject`.
pub(super) fn arrives(s: &mut Session, uid: u32, subject: &str) -> MessageKey {
    let store = s.store.clone().unwrap();
    let mut m = Summary::clone(&store.load_folder("sample", "INBOX").unwrap().messages[0]);
    m.key.uid = uid;
    m.subject = subject.into();
    m.message_id = format!("<arrived-{uid}@bank.example>");
    (m.flags.seen, m.flags.answered, m.bulk, m.date) = (false, false, false, s.clock.now);
    file_in(s, m, None)
}
