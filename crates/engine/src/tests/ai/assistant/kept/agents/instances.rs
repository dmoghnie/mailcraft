//! A conversation of an agent is that agent in operation (design 2.6): it goes by the agent's
//! instructions, model, tools and accounts, read as each reply begins. An edit is picked up at
//! the conversation's next reply, never in the middle of one, and the chat says so once.

use super::editing::{kept, made};
use super::*;
use mailcraft_model::{Folder, FolderRole};

/// A second account, on a server, with an Inbox, whose mail may go to local models.
pub(super) fn work_account(s: &mut Session) -> String {
    let id = s.run("account.add", &json!({"email": "riley@work.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let inbox =
        Folder { account: id.clone(), path: "INBOX".into(), delimiter: Some('/'), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox] });
    s.run("ai.allow", &json!({"account": id, "reach": "local"})).unwrap();
    s.take_jobs();
    id
}

/// A new conversation of agent `id`, begun by saying `text`: the chat's id.
pub(super) fn begin(s: &mut Session, id: &str, text: &str) -> String {
    s.run("assistant.send", &json!({"text": text, "agent": id})).unwrap()["chat"].as_str().unwrap().to_string()
}

/// The names of the tools chat `chat`'s model may have.
fn tools(s: &Session, chat: &str) -> Vec<String> {
    s.assistant_tools(chat).into_iter().map(|t| t.name).collect()
}

/// What the model was given back for call `n` of its last answer.
fn result(put: &mailcraft_model::AiChat, n: usize) -> mailcraft_model::AiToolResult {
    put.turns.last().unwrap().results[n].clone()
}

/// A conversation begun for an agent is told the agent's instructions, asks the agent's model
/// and reads the agent's accounts alone; the Assistant's is as it always was.
#[test]
fn a_conversation_of_an_agent_goes_by_its_instructions_model_and_accounts() {
    let mut s = ready("agents-instance");
    let work = work_account(&mut s);
    let v = json!({"name": "Other", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "qwen3"});
    let other = s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string();
    s.take_jobs();
    let id =
        made(&mut s, "PostScan filer", json!({"about": "Files scanned letters", "instructions": "File each scan by its sender.", "profile": other}));
    let chat = begin(&mut s, &id, "File what came in");
    let mut sent = asked(&mut s);
    assert_eq!(sent.len(), 1);
    let (q, _, endpoint, put) = sent.remove(0);
    assert_eq!(endpoint.model, "qwen3", "its agent's model");
    assert!(put.system.contains("You are working as the person's agent “PostScan filer” (Files scanned letters)"), "{}", put.system);
    assert!(put.system.contains("File each scan by its sender."));
    assert!(put.system.contains("- sample:") && !put.system.contains(&format!("- {work}:")), "only the accounts ticked: {}", put.system);
    let shown = chat_shown(&mut s, &chat);
    assert_eq!((shown["chat"]["agent"].clone(), shown["chat"]["agentRev"].clone()), (json!(id), json!(1)));
    assert_eq!(s.agent_of_chat(&chat), id);
    let b = boxes(&mut s).into_iter().find(|b| b.agent.id == id).unwrap();
    assert_eq!((b.running, b.counted().count()), (1, 1), "it's one of its agent's conversations");
    // The other account's mail is read by nothing in it, and the refusal says whose say it is.
    calls(&mut s, q, "", &[("list_folders", json!({})), ("list_folders", json!({"account": work}))]);
    let (q, put) = question(&mut s);
    assert!(!result(&put, 0).content.contains(&work), "{}", result(&put, 0).content);
    let refused = result(&put, 1);
    assert!(refused.error && refused.content.contains("the agent PostScan filer may not read account"), "{}", refused.content);
    answer(&mut s, q, "Nothing to file.");
    // Said in it again, it stays its agent's; a chat can't be given another agent.
    send(&mut s, Some(&chat), "And now?");
    let (q, put) = question(&mut s);
    assert!(put.system.contains("File each scan by its sender."));
    answer(&mut s, q, "Still nothing.");
    assert!(matches!(s.run("assistant.send", &json!({"chat": chat, "text": "Hello", "agent": "assistant"})), Err(CmdError::Params(_))));
    // The Assistant's own: the chat model, every account, nothing said of an agent.
    let own = send(&mut s, None, "What needs me?");
    let (_, _, endpoint, put) = asked(&mut s).remove(0);
    assert_eq!(endpoint.model, "llama3.2");
    assert!(!put.system.contains("the person's agent") && put.system.contains(&format!("- {work}:")), "{}", put.system);
    assert_eq!(chat_shown(&mut s, &own)["chat"]["agent"], Value::Null);
    assert_eq!(
        s.run("assistant.send", &json!({"text": "Hello", "agent": "assistant"})).unwrap()["chat"].as_str().map(|c| s.agent_of_chat(c)),
        Some(ASSISTANT_ID.to_string())
    );
}

/// An edit made while a reply is under way doesn't change that reply: its next step is told
/// the same and has the same tools. The conversation's next reply goes by the new definition,
/// keeps its `rev`, and says once, where it begins, that the agent's instructions changed.
#[test]
fn an_edit_is_picked_up_at_the_next_reply_and_the_chat_says_so() {
    let mut s = ready("agents-edit-live");
    let id = made(&mut s, "PostScan filer", json!({"instructions": "File each scan by its sender."}));
    let chat = begin(&mut s, &id, "File what came in");
    let (q, first) = question(&mut s);
    assert!(first.system.contains("by its sender") && tools(&s, &chat).iter().any(|t| t == "move_messages"));
    // The person changes the agent in the middle of the reply.
    s.clock.now += 120;
    s.run("agent.save", &json!({"id": id, "instructions": "File each scan by its date.", "tools": "reads"})).unwrap();
    assert_eq!(kept(&mut s, &id).rev, 2);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (q, step) = question(&mut s);
    assert_eq!(step.system, first.system, "the reply under way is told what it began with");
    assert!(tools(&s, &chat).iter().any(|t| t == "move_messages"), "and keeps its tools");
    answer(&mut s, q, "Nothing to file.");
    let shown = chat_shown(&mut s, &chat);
    assert_eq!(shown["chat"]["agentRev"], 1, "that reply went by the first definition");
    assert!(shown["chat"]["turns"].as_array().unwrap().iter().all(|t| t.get("agentChanged").is_none()));
    // The next reply goes by the new one.
    send(&mut s, Some(&chat), "And now?");
    let (q, next) = question(&mut s);
    assert!(next.system.contains("by its date") && !next.system.contains("by its sender"), "{}", next.system);
    assert!(!tools(&s, &chat).iter().any(|t| t == "move_messages"), "it only reads now");
    let shown = chat_shown(&mut s, &chat);
    assert_eq!(shown["chat"]["agentRev"], 2);
    let marks: Vec<(String, Value)> = shown["chat"]["turns"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| Some((t["text"].as_str()?.to_string(), t.get("agentChanged")?.clone())))
        .collect();
    assert_eq!(marks, [("And now?".to_string(), json!(NOW + 120))], "said once, where the reply under the new one begins");
    // A tool that isn't a reading one is refused, whatever the model names.
    calls(&mut s, q, "", &[("move_messages", json!({"ids": [], "to": "Archive"}))]);
    let (q, put) = question(&mut s);
    let refused = result(&put, 0);
    assert!(refused.error && refused.content.contains("the agent PostScan filer only reads"), "{}", refused.content);
    answer(&mut s, q, "Done.");
    // Not said again while nothing changes.
    send(&mut s, Some(&chat), "Thanks");
    let again = chat_shown(&mut s, &chat);
    let said = again["chat"]["turns"].as_array().unwrap().iter().filter(|t| t.get("agentChanged").is_some()).count();
    assert_eq!(said, 1);
    // A change of its grants alone isn't one of its instructions.
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Welcome.");
    s.run("agent.save", &json!({"id": id, "grants": {"web": true}})).unwrap();
    send(&mut s, Some(&chat), "Once more");
    let said = chat_shown(&mut s, &chat)["chat"]["turns"].as_array().unwrap().iter().filter(|t| t.get("agentChanged").is_some()).count();
    assert_eq!(said, 1);
}

/// An edit that takes away an account whose mail a conversation already holds refuses that
/// conversation's next reply, saying to start a new one; a new one reads what's left.
#[test]
fn a_conversation_holding_mail_its_agent_no_longer_reads_goes_no_further() {
    let mut s = ready("agents-narrowed");
    let work = work_account(&mut s);
    let id = made(&mut s, "PostScan filer", json!({"accounts": ["sample", work]}));
    let chat = begin(&mut s, &id, "What folders are there?");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("list_folders", json!({}))]);
    let (q, _) = question(&mut s);
    answer(&mut s, q, "Two Inboxes.");
    s.run("agent.save", &json!({"id": id, "accounts": [work]})).unwrap();
    let refused = s.run("assistant.send", &json!({"chat": chat, "text": "And now?"})).unwrap_err();
    assert!(
        matches!(&refused, CmdError::Disabled(why) if why.contains("the agent PostScan filer may no longer read") && why.contains("start a new conversation")),
        "{refused}"
    );
    assert!(asked(&mut s).is_empty(), "nothing of it goes to a model");
    let fresh = begin(&mut s, &id, "What folders are there?");
    let (_, put) = question(&mut s);
    assert!(put.system.contains(&format!("- {work}:")) && !put.system.contains("- sample:"), "{}", put.system);
    assert_ne!(fresh, chat);
}

/// A chat the agent is woken in for an open loop is a conversation of the loop's agent from its
/// first reply: told that agent's instructions, and held to what it reads.
#[test]
fn a_loops_wake_is_a_conversation_of_the_loops_agent() {
    let mut s = ready("agents-loop-wake");
    let work = work_account(&mut s);
    let id = made(&mut s, "Print chaser", json!({"instructions": "Chase the print shop politely."}));
    let by = CreatedBy::Chat { id: "c999".into() };
    let item =
        LoopItem { agent: Some(id.clone()), ..LoopItem::new("l00000000aa".into(), "Chase the print shop", "sample", "me@studio.example", by, NOW) };
    s.loop_keep_for_tests(item.sound().unwrap()).unwrap();
    let chat = s.assistant_begin("A reply came", &[], "l00000000aa", "sample", false).unwrap();
    let (_, put) = question(&mut s);
    assert!(put.system.contains("Chase the print shop politely."), "its agent's instructions: {}", put.system);
    assert!(!put.system.contains(&format!("- {work}:")), "only the accounts its agent reads: {}", put.system);
    assert_eq!(chat_shown(&mut s, &chat)["chat"]["agent"], json!(id));
    assert_eq!(s.agent_of_chat(&chat), id);
}
