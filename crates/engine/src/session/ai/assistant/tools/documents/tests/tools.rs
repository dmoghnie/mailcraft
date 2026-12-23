//! Documents in the assistant's tools (fork issue 213): what `save_to_folder` saved is found
//! again by its text and by the item's id at its source, beside the mail, read by its id, and
//! found by a grep and by the address it names; and who is given documents at all (a model
//! every account's mail may go to, never a run arriving mail started).

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiToolCall, AiToolResult, AiWork, Event, Job};
use serde_json::Value;

use super::*;
use crate::session::ai::assistant::links::Found;
use crate::session::ai::assistant::{Chat, RunState};

/// The one question queued.
fn question(s: &mut Session) -> (u64, AiChat) {
    let mut q: Vec<(u64, AiChat)> = s
        .take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Ask { id, chat, .. } } => Some((id, chat)),
            _ => None,
        })
        .collect();
    assert_eq!(q.len(), 1, "one question");
    q.remove(0)
}

/// The model answers question `id` with calls of `tools`, numbered from `<prefix>_0`.
fn calls(s: &mut Session, id: u64, prefix: &str, tools: &[(&str, Value)]) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("{prefix}_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(AiAnswer { calls, ..AiAnswer::default() }), error: None } });
}

/// What the model was given back for its last call, and the next question.
fn told(s: &mut Session) -> (u64, AiToolResult) {
    let (q, asked) = question(s);
    (q, asked.turns.last().unwrap().results.last().unwrap().clone())
}

/// The model calls `tool` with `input`: what it's given back, and the next question.
fn call(s: &mut Session, q: u64, prefix: &str, tool: &str, input: Value) -> (u64, AiToolResult) {
    calls(s, q, prefix, &[(tool, input)]);
    told(s)
}

/// A chat whose model made a statement (a CSV file, `f1`) and saved it in the folder `folder`
/// from PostScan Mail, as item 197299: the chat's id, the next question, and what saving said.
fn saved_statement(s: &mut Session, folder: &str) -> (String, u64, AiToolResult) {
    let c = s.run("assistant.send", &json!({"text": "File my scanned letters"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(s);
    let sheet = json!({"name": "Statement", "format": "csv", "sheets": [{"name": "Letter", "columns": ["From", "Amount", "Contact"],
        "rows": [["Quartz Lantern Bank", 197.29, "zoe@studio.example"]]}]});
    let (q, made) = call(s, q, "made", "make_file", sheet);
    assert!(!made.error, "{}", made.content);
    let files = json!([{"file": "f1", "path": "2026/Quartz/2026-09-17_Quartz_197299.csv", "id": "197299", "date": "2026-09-17"}]);
    let (q, result) = call(s, q, "save", "save_to_folder", json!({"folder": folder, "source": "PostScan Mail", "files": files}));
    assert!(!result.error, "{}", result.content);
    (c, q, result)
}

/// What `save_to_folder` saved is indexed as it's saved, with its source, the item's id there
/// and its day, in a folder whose own files aren't indexed; `find_messages` gives it beside the
/// mail, by its text and by the item's id, each with its path, folder and source; `read_file`
/// reads it by its id; and what the model is given of it is fenced off as others' words.
#[test]
fn a_saved_document_is_found_by_its_text_and_by_the_items_id() {
    let mut s = ready("documents-found");
    let dir = folder("found");
    std::fs::write(dir.join("already-there.txt"), b"Quartz Lantern notes nobody saved through MailCraft").unwrap();
    let id = grant(&mut s, &dir);
    let (c, q, saved) = saved_statement(&mut s, &id);
    let doc_id = id_of(&id, "2026/Quartz/2026-09-17_Quartz_197299.csv");
    assert!(saved.content.contains(&format!("found again as document {doc_id}")), "{}", saved.content);
    let doc = s.ai.assistant.documents.book.get(&doc_id).unwrap().clone();
    assert_eq!((doc.source.as_str(), doc.source_name.as_str(), doc.source_id.as_str()), ("postscan-mail", "PostScan Mail", "197299"));
    assert_eq!(mailcraft_model::dates::day_string(s.clock.local_day(doc.date)), "2026-09-17");
    assert_eq!(s.documents_count(), 1, "the file nobody saved through MailCraft isn't read");
    let lines = index_lines(&s);
    assert_eq!((lines.len(), lines[0].outcome.as_str()), (1, "indexed"));
    assert!(!serde_json::to_string(&lines).unwrap().contains("Quartz"), "no file's name in the record");

    // By its text, beside the mail.
    let (q, found) = call(&mut s, q, "find", "find_messages", json!({"query": "quartz lantern"}));
    assert!(!found.error, "{}", found.content);
    assert!(found.content.contains("Documents in the folders granted (1 found"), "{}", found.content);
    let row = found.content.lines().find(|l| l.starts_with(&format!("[{doc_id}]"))).expect("its row");
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    for said in ["2026/Quartz/2026-09-17_Quartz_197299.csv", &format!("folder “{name}”"), "source: PostScan Mail, id 197299", "Quartz Lantern Bank"]
    {
        assert!(row.contains(said), "{said}: {row}");
    }
    assert!(!found.content.contains(&*dir.to_string_lossy()), "never the folder's full path: {}", found.content);
    assert!(found.content.contains("<<mail-"), "fenced off as others' words: {}", found.content);
    let run = s.ai.assistant.chat(&c).unwrap().runs.iter().find(|r| r.call == "find_0").cloned().unwrap();
    assert_eq!((run.state, run.found), (RunState::Ran, vec![Found::Document { id: doc_id.clone() }]));

    // By the item's id at its source.
    let (q, by_id) = call(&mut s, q, "byid", "find_messages", json!({"query": "197299"}));
    assert!(by_id.content.contains(&format!("[{doc_id}]")) && by_id.content.contains("[by the item's id]"), "{}", by_id.content);
    // Narrowed to what only mail has, a search gives no documents.
    let (q, mail_only) = call(&mut s, q, "mail", "find_messages", json!({"query": "quartz from:zoe"}));
    assert!(!mail_only.content.contains(&doc_id), "{}", mail_only.content);

    // Read by its id.
    let (q, read) = call(&mut s, q, "read", "read_file", json!({"id": doc_id}));
    assert!(!read.error, "{}", read.content);
    for said in [
        format!("<file document=\"{doc_id}\">"),
        "Quartz Lantern Bank".into(),
        "197.29".into(),
        "Source: PostScan Mail".into(),
        "Item id: 197299".into(),
    ] {
        assert!(read.content.contains(&said), "{said}: {}", read.content);
    }
    // A grep looks in it, and everything with someone lists what names their address.
    let (q, grepped) = call(&mut s, q, "grep", "grep_messages", json!({"pattern": "197\\.2\\d"}));
    assert!(grepped.content.contains(&format!("[{doc_id}]")) && grepped.content.contains("> Quartz Lantern Bank"), "{}", grepped.content);
    let (q, person) = call(&mut s, q, "person", "everything_with", json!({"email": "zoe@studio.example"}));
    assert!(person.content.contains("Documents naming their address (1 found") && person.content.contains(&doc_id), "{}", person.content);

    // Its link opens its folder's place; a link to one the chat never saw opens nothing.
    let opened = s.run("assistant.open", &json!({"chat": c, "link": format!("mailcraft:{doc_id}")})).unwrap();
    assert_eq!(opened["document"]["path"], "2026/Quartz/2026-09-17_Quartz_197299.csv");
    assert!(s.run("assistant.open", &json!({"chat": c, "link": "mailcraft:s0000000000"})).is_err());

    // Deleted from the folder: reading it says so, and it's forgotten.
    std::fs::remove_file(dir.join("2026/Quartz/2026-09-17_Quartz_197299.csv")).unwrap();
    let (_, gone) = call(&mut s, q, "gone", "read_file", json!({"id": doc_id}));
    assert!(gone.error && gone.content.contains("isn't in its folder any more"), "{}", gone.content);
    assert_eq!(s.documents_count(), 0);
}

/// A document is taken as mail of every account: it's given only to a model that every
/// account's mail may go to, never to a run arriving mail started, and only of the folders
/// granted; a model that may be given none isn't told of documents.
#[test]
fn documents_go_only_where_every_accounts_mail_may_go() {
    let mut s = ready("documents-gate");
    let dir = folder("gate");
    std::fs::write(dir.join("ledger.txt"), b"Quartz ledger").unwrap();
    let id = indexed(&mut s, &dir);
    let doc_id = id_of(&id, "ledger.txt");
    let cloud = json!({"name": "Cloud", "api": "openAi", "url": "https://models.example/v1/", "model": "big"});
    s.run("ai.saveProfile", &cloud).unwrap();
    let profile = |s: &Session, name: &str| s.prefs.ai.profiles.iter().find(|p| p.name == name).cloned().unwrap();
    let (local, cloud) = (profile(&s, "Local"), profile(&s, "Cloud"));
    let chat = Chat::default();

    // The sample account's mail goes to local models alone: so do documents.
    assert!(s.documents_for(&chat, &local).is_ok());
    assert!(s.document_named(&chat, &local, &doc_id).is_ok());
    assert!(s.documents_told(&chat, &local).contains("read_file"));
    let Err(found::NoDocuments::Said(why)) = s.documents_for(&chat, &cloud) else { panic!("given to a model elsewhere") };
    assert!(why.contains("every account"), "{why}");
    assert!(s.document_named(&chat, &cloud, &doc_id).is_err());
    assert_eq!(s.documents_told(&chat, &cloud), "");
    let mut held = Chat::default();
    let (found, refused) = s.documents_found(&mut held, &cloud, "quartz", 10);
    assert!(found.is_empty() && refused.is_some() && held.accounts.is_empty());

    // Given, every account's mail is in the chat from then on.
    let (found, refused) = s.documents_found(&mut held, &local, "quartz", 10);
    assert!(!found.is_empty() && refused.is_none());
    assert_eq!(held.accounts, ["sample"]);

    // Never in a run arriving mail started.
    let by_mail = Chat { started_by_mail: true, ..Chat::default() };
    assert!(s.documents_for(&by_mail, &local).is_err());
    assert!(s.document_named(&by_mail, &local, &doc_id).is_err());
    assert_eq!(s.documents_told(&by_mail, &local), "");
    let mut by_mail = by_mail;
    assert!(s.documents_found(&mut by_mail, &local, "quartz", 10).0.is_empty());
    assert!(s.documents_grepped(&mut by_mail, &local, &regex::Regex::new("Quartz").unwrap(), 10).is_empty());

    // An account kept from MailCraft's AI keeps documents from every model.
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    assert!(s.documents_for(&chat, &local).is_err());
}

/// A scan has no text: it's listed, and looked at by the model for pictures only when the
/// assistant asks, by the document's id.
#[test]
fn a_scan_is_looked_at_only_when_asked() {
    let mut s = ready("documents-scan");
    let dir = folder("scan");
    std::fs::write(dir.join("letter-scan.pdf"), pdf_fixtures::scan(2)).unwrap();
    let id = indexed(&mut s, &dir);
    let doc_id = id_of(&id, "letter-scan.pdf");
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::Ai { .. })), "indexing asks no model");
    let c = s.run("assistant.send", &json!({"text": "What does the scanned letter say?"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    let (q, read) = call(&mut s, q, "read", "read_file", json!({"id": doc_id}));
    assert!(read.content.contains("scanned PDF") && read.content.contains("look_at_files"), "{}", read.content);
    calls(&mut s, q, "look", &[("look_at_files", json!({"id": doc_id, "question": "What does it say?"}))]);
    let looks: Vec<AiChat> = s
        .take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Ask { chat, .. } } => Some(chat),
            _ => None,
        })
        .collect();
    assert_eq!(looks.len(), 1, "the question about its pages");
    assert_eq!(looks[0].turns[0].images.len(), 1, "its pages, as pictures");
    assert_eq!(s.ai.assistant.chat(&c).unwrap().runs.iter().find(|r| r.call == "look_0").unwrap().state, RunState::Waiting);
}
