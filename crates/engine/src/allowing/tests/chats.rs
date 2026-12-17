//! What the session-level tests of Always allow share: a sample session whose mail may go to a
//! model on this computer, and a scripted model that answers with tool calls (never a real
//! provider).

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiToolCall, AiWork, Event, Job};
use serde_json::{Value, json};

use crate::Session;
use crate::tests::sample_session;

pub(super) const STORYBOARD: &str = "Storyboard review on Thursday";

/// A sample session whose mail may go to a model on this computer, which is the one asked.
pub(super) fn ready(name: &str) -> Session {
    let mut s = sample_session(name);
    model_on(&mut s);
    s
}

/// The sample account's mail may go to a model on this computer, which is set up.
pub(super) fn model_on(s: &mut Session) {
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let v = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &v).unwrap();
    s.take_jobs();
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

/// The person says `text` in chat `chat` (none: a new one): its id.
pub(super) fn send(s: &mut Session, chat: Option<&str>, text: &str) -> String {
    let mut v = json!({"text": text});
    if let Some(c) = chat {
        v["chat"] = json!(c);
    }
    s.run("assistant.send", &v).unwrap()["chat"].as_str().unwrap().to_string()
}

/// The model answers question `id` with `text` and calls of `tools` (each a name and its input).
pub(super) fn calls(s: &mut Session, id: u64, text: &str, tools: &[(&str, Value)]) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let a = AiAnswer { text: text.into(), calls, ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

/// Chat `id` as `assistant.chat` gives it.
pub(super) fn chat(s: &mut Session, id: &str) -> Value {
    s.run("assistant.chat", &json!({"chat": id})).unwrap()
}

/// The key of the Inbox's message `subject`, as a change names it.
pub(super) fn id_of(s: &mut Session, subject: &str) -> String {
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.list.iter().find(|m| m.subject == subject).map(|m| m.key.to_id()).unwrap()
}

/// Message `subject` in `folder`, as it's kept.
pub(super) fn message(s: &mut Session, folder: &str, subject: &str) -> crate::model::SharedSummary {
    s.folder_state("sample", folder).messages.iter().find(|m| m.subject == subject).cloned().unwrap()
}

/// A message come into the sample Inbox from a print shop, as the network layer files one: the
/// automations it matches run.
pub(super) fn arrives(s: &mut Session, uid: u32, subject: &str) {
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder("sample", "INBOX").unwrap();
    let mut m = mailcraft_model::Summary::clone(&st.messages[0]);
    m.key.uid = uid;
    m.subject = subject.into();
    m.from = mailcraft_model::EmailAddress::new("Print Shop", "billing@print.example");
    m.message_id = format!("<arrived-{uid}@print.example>");
    (m.flags.seen, m.flags.answered, m.bulk, m.date) = (false, false, false, s.clock.now);
    st.messages.insert(0, m.into());
    store.save_folder("sample", "INBOX", &st).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
}
