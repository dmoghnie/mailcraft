//! Helpers' tests: who a helper may read and which model it asks, the tools it may call, where
//! it's listed; then (`tests/`) the delegate call that starts one and what it proposes, with a
//! session whose model's answers the tests give.

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiToolCall, AiWork, Event, Folder, FolderRole, Job};
use serde_json::{Value, json};

use super::*;
use crate::tests::sample_session;

mod lifting;
mod running;
mod scenario;
mod spending;
mod usage;

/// The models: one on this computer, the chat's; one in the cloud, for quick decisions.
pub(super) struct Models {
    pub local: String,
    pub cloud: String,
}

/// A sample session whose `sample` mail may go to models on this computer alone, and a second
/// account, `work`, whose mail may go to any: the chat asks the local model, quick decisions
/// the cloud one. The work account's id is the second.
pub(super) fn ready(name: &str) -> (Session, Models, String) {
    let mut s = sample_session(name);
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let work = s.run("account.add", &json!({"email": "work@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox = Folder { account: work.clone(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: work.clone(), folders: vec![inbox] });
    s.run("ai.allow", &json!({"account": work, "reach": "any"})).unwrap();
    let saved = |s: &mut Session, v: Value| s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string();
    let local = saved(&mut s, json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"}));
    let cloud = saved(
        &mut s,
        json!({"name": "Cloud", "api": "anthropic", "url": "https://api.anthropic.com/v1", "model": "claude-opus-5-5", "key": "sk-secret-0123456789"}),
    );
    s.run("ai.use", &json!({"task": "chat", "profile": local})).unwrap();
    s.run("ai.use", &json!({"task": "decision", "profile": cloud})).unwrap();
    s.take_jobs();
    (s, Models { local, cloud }, work)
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

/// The model answers question `id` with `text` and the calls of `tools` (each a name and its
/// input), numbered from `call_0`.
pub(super) fn calls(s: &mut Session, id: u64, text: &str, tools: &[(&str, Value)]) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    let a = AiAnswer { text: text.into(), calls, sent: 10, received: 20, ..AiAnswer::default() };
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(a), error: None } });
}

/// The model answers question `id` with `text` alone.
pub(super) fn answer(s: &mut Session, id: u64, text: &str) {
    calls(s, id, text, &[]);
}

/// Question `id` fails with `error`.
pub(super) fn fail(s: &mut Session, id: u64, error: &str) {
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: None, error: Some(error.into()) } });
}

/// Chat `id`, as it is now.
pub(super) fn chat_of(s: &mut Session, id: &str) -> Chat {
    s.assistant_chat(id).unwrap().clone()
}

/// `text` said in a new chat; its id.
pub(super) fn send(s: &mut Session, text: &str) -> String {
    s.run("assistant.send", &json!({"text": text})).unwrap()["chat"].as_str().unwrap().to_string()
}

/// The id of the sample message with subject `subject`.
pub(super) fn message(s: &Session, subject: &str) -> String {
    s.list.iter().find(|m| m.subject == subject).map(|m| m.key.to_id()).unwrap_or_else(|| panic!("no {subject}"))
}

/// A helper of chat `parent`'s call `call_0`, made as `delegate` makes one: asking `profile`,
/// reading `accounts`, calling `tools`.
fn helper_of(s: &mut Session, parent: &str, profile: &str, accounts: &[&str], tools: &[&str]) -> String {
    let id = s.assistant_new("Helper", None);
    let held = s.ai.assistant.chats.get(parent).map(|c| c.accounts.clone()).unwrap_or_default();
    let c = s.ai.assistant.chats.get_mut(&id).unwrap();
    c.accounts = held;
    c.helper = Some(HelperOf {
        parent: parent.into(),
        call: "call_0".into(),
        profile: profile.into(),
        accounts: accounts.iter().map(|a| (*a).to_string()).collect(),
        tools: tools.iter().map(|t| (*t).to_string()).collect(),
        told_all: false,
    });
    s.assistant_changed(&id);
    id
}

/// A helper reads what its parent may, narrowed as asked, and only what its own model may have;
/// the mail its parent holds already is in what it's handed, so it holds it too. An account
/// its parent may not read is refused.
#[test]
fn a_helpers_accounts_are_its_parents_that_its_model_may_have() {
    let (mut s, m, work) = ready("helpers-scope");
    let c = send(&mut s, "Hello");
    s.take_jobs();
    let parent = s.ai.assistant.chats.get(&c).unwrap().clone();
    let local = s.prefs.ai.profile(&m.local).unwrap().clone();
    let cloud = s.prefs.ai.profile(&m.cloud).unwrap().clone();
    let sample = "sample".to_string();
    assert_eq!(s.helper_scope(&parent, &local, None, &local).unwrap(), vec![sample.clone(), work.clone()]);
    // The cloud model may not have the sample's mail, which goes only to models on this computer.
    assert_eq!(s.helper_scope(&parent, &local, None, &cloud).unwrap(), vec![work.clone()]);
    assert_eq!(s.helper_scope(&parent, &local, Some(std::slice::from_ref(&sample)), &local).unwrap(), vec![sample.clone()]);
    let e = s.helper_scope(&parent, &local, Some(&["elsewhere".to_string()]), &local).unwrap_err();
    assert!(e.contains("elsewhere isn't an account this chat may read"), "{e}");
    // Narrowed to work, it still holds the sample mail its parent holds.
    let holding = Chat { accounts: vec![sample.clone()], ..parent.clone() };
    assert_eq!(s.helper_scope(&holding, &local, Some(std::slice::from_ref(&work)), &local).unwrap(), vec![work.clone(), sample.clone()]);
    // Never more than its parent: a parent that may read only work hands on only work.
    let only_work = AiProfile { plugin_accounts: Some([work.clone()].into()), ..local.clone() };
    assert_eq!(s.helper_scope(&parent, &only_work, None, &local).unwrap(), vec![work.clone()]);
}

/// A helper asks the model for quick decisions unless another is named; mail of an account that
/// goes only to models on this computer takes it along its fallbacks to one that is, and with
/// none it isn't started, saying which account's mail needs one.
#[test]
fn a_local_only_accounts_mail_takes_a_helper_to_a_local_model_or_none() {
    let (mut s, m, work) = ready("helpers-profile");
    let local = s.prefs.ai.profile(&m.local).unwrap().clone();
    assert_eq!(s.helper_profile(None, &local, std::slice::from_ref(&work)).unwrap().id, m.cloud);
    assert_eq!(s.helper_profile(Some(&m.local), &local, std::slice::from_ref(&work)).unwrap().id, m.local);
    let e = s.helper_profile(None, &local, &["sample".to_string()]).unwrap_err();
    assert!(e.contains("the mail of sample goes only to a model on this computer or its network"), "{e}");
    let e = s.helper_profile(Some("p99"), &local, &[]).unwrap_err();
    assert!(e.contains("no model profile p99"), "{e}");
    // The cloud model falls back to the local one: that one is asked.
    let mut cloud = s.prefs.ai.profile(&m.cloud).unwrap().clone();
    cloud.fallback = Some(m.local.clone());
    s.prefs.ai.profiles.retain(|p| p.id != m.cloud);
    s.prefs.ai.profiles.push(cloud);
    assert_eq!(s.helper_profile(None, &local, &["sample".to_string(), work]).unwrap().id, m.local);
}

/// A helper calls only the tools it was given, whatever it names: sending in a loop, running a
/// command, writing memory or starting a helper fails, as does reading an account beyond its
/// own; it's told only its own tools, and never `delegate`.
#[test]
fn a_helper_calls_only_the_tools_it_was_given() {
    let (mut s, m, work) = ready("helpers-guard");
    let c = send(&mut s, "Hello");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Hi");
    let never = [
        DELEGATE,
        "send_in_loop",
        "start_loop",
        "run_command",
        "list_commands",
        "remember",
        "run_script",
        "keep_script",
        "use_skill",
        "propose_agent",
    ];
    for name in never {
        assert!(!s.helper_may_have(name), "{name}");
    }
    assert!(s.helper_may_have("find_messages") && s.helper_may_have("recall") && s.helper_may_have("move_messages"));
    let h = helper_of(&mut s, &c, &m.local, &[&work], &["find_messages", "read_message", "list_folders"]);
    assert!(!s.delegate_offered(s.ai.assistant.chats.get(&h).unwrap()));
    let story = message(&s, "Storyboard review on Thursday");
    s.assistant_send(Some(&h), "Find the storyboard", &[], None, None, SendOptions::default()).unwrap();
    let (q, asked) = question(&mut s);
    let told: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(told, ["find_messages", "read_message", "load_tools"], "its own tools alone");
    assert!(asked.system.starts_with("You are a helper of MailCraft's assistant"), "{}", asked.system);
    assert!(asked.system.contains(&format!("- {work}:")) && !asked.system.contains("- sample:"), "{}", asked.system);
    let refused = [
        (DELEGATE, json!({"task": "More"})),
        ("send_in_loop", json!({"body": "Hi"})),
        ("run_command", json!({"id": "mail.delete"})),
        ("remember", json!({"text": "A fact"})),
        ("move_messages", json!({"ids": [story], "folder": "archive"})),
        ("read_message", json!({"id": story})),
    ];
    calls(&mut s, q, "", &refused);
    let (_, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    for (r, (name, _)) in results.iter().zip(&refused).take(5) {
        assert!(r.error && r.content.contains("isn't one of this helper's tools"), "{name}: {}", r.content);
    }
    let read = &results[5];
    assert!(read.error && read.content.contains("may not go to Local"), "beyond its accounts: {}", read.content);
}

/// A helper isn't in the chat list: it opens from the chat that started it, and goes with it.
#[test]
fn a_helper_is_not_listed_and_goes_with_its_parent() {
    let (mut s, m, work) = ready("helpers-listed");
    let c = send(&mut s, "Hello");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Hi");
    let h = helper_of(&mut s, &c, &m.local, &[&work], &["find_messages"]);
    let listed: Vec<&str> = s.ai.assistant.listed().map(|h| h.id.as_str()).collect();
    assert_eq!(listed, [c.as_str()]);
    let head = s.ai.assistant.heads().find(|x| x.id == h).unwrap();
    assert_eq!(head.parent.as_deref(), Some(c.as_str()));
    s.run("assistant.delete", &json!({"chat": c})).unwrap();
    assert_eq!(s.ai.assistant.heads().count(), 0, "its helper went with it");
}

/// Helpers are on until the person turns them off; a run incoming mail started never has them
/// (owner decision 13).
#[test]
fn helpers_are_on_until_turned_off_and_never_in_a_run_mail_started() {
    let (mut s, _, _) = ready("helpers-off");
    let c = send(&mut s, "Hello");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Hi");
    let chat = s.ai.assistant.chats.get(&c).unwrap().clone();
    assert!(s.delegate_offered(&chat) && s.helper_refuses(&chat, DELEGATE).is_none());
    assert_eq!(s.run("ai.helpers", &json!({"on": false})).unwrap()["on"], false);
    assert!(s.prefs.ai.helpers_off && !s.delegate_offered(&chat));
    let why = s.helper_refuses(&chat, DELEGATE).unwrap();
    assert!(why.contains("turned helpers off"), "{why}");
    assert_eq!(s.run("ai.helpers", &json!({})).unwrap()["on"], true, "switched back on");
    let by_mail = Chat { started_by_mail: true, ..chat };
    assert!(!s.delegate_offered(&by_mail));
    assert!(s.mail_started_refuses(&by_mail, DELEGATE).is_some());
}

/// A helper's chat is read-only to the person: nothing said, changed, asked again or switched in
/// it; it can be stopped, and its parent goes on as ever.
#[test]
fn a_helpers_chat_is_read_only_to_the_person() {
    let (mut s, m, work) = ready("helpers-read-only");
    let c = send(&mut s, "Hello");
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Hi");
    let h = helper_of(&mut s, &c, &m.local, &[&work], &["find_messages"]);
    let refused = [
        ("assistant.send", json!({"chat": h, "text": "More"})),
        ("assistant.edit", json!({"chat": h, "turn": 0, "text": "More"})),
        ("assistant.regenerate", json!({"chat": h})),
        ("assistant.retry", json!({"chat": h})),
        ("assistant.model", json!({"chat": h, "profile": ""})),
        ("assistant.branch", json!({"chat": h, "at": 0, "version": 0})),
        ("assistant.browser", json!({"chat": h, "alternate": false})),
    ];
    for (id, params) in &refused {
        let e = s.run(id, params).unwrap_err().to_string();
        assert!(e.contains("a helper's chat is read-only"), "{id}: {e}");
    }
    assert!(s.run("assistant.stop", &json!({"chat": h})).is_ok(), "a helper can be stopped");
    assert!(s.run("assistant.send", &json!({"chat": c, "text": "Thanks"})).is_ok(), "its parent goes on");
}
