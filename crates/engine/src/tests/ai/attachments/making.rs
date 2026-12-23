//! Files MailCraft's AI makes (`make_file`): kept in the chat, sealed and deleted with it, at most
//! 20 a chat; attached to a message it writes (`write_message`'s `files`), beside files of mail
//! the chat may read (`forward_files`); opened or saved by the person; and a text drawn as a PDF
//! with the fonts the open message prints in.

use mailcraft_mime::made::{Block, Cell, Text};
use mailcraft_mime::office::{self, Preview};
use mailcraft_model::{AiAnswer, AiChat, AiToolCall};

use super::*;
use crate::{CHAT_FILES_MOST, Chat, MadeFile, RunState};

fn send(s: &mut Session, chat: Option<&str>, text: &str) -> String {
    let mut v = json!({"text": text});
    if let Some(c) = chat {
        v["chat"] = json!(c);
    }
    s.run("assistant.send", &v).unwrap()["chat"].as_str().unwrap().to_string()
}

/// The one question queued.
fn question(s: &mut Session) -> (u64, AiChat) {
    let mut q: Vec<(u64, AiChat)> = asked(s).into_iter().map(|(id, _, _, chat)| (id, chat)).collect();
    assert_eq!(q.len(), 1, "one question");
    q.remove(0)
}

/// The model answers question `id` with calls of `tools`, each named `call_<n>`.
fn calls(s: &mut Session, id: u64, tools: &[(&str, Value)]) {
    let calls = tools
        .iter()
        .enumerate()
        .map(|(n, (name, input))| AiToolCall { id: format!("call_{n}"), name: (*name).into(), input: input.clone() })
        .collect();
    s.apply(Event::Ai { done: AiDone::Answered { id, answer: Some(AiAnswer { calls, ..AiAnswer::default() }), error: None } });
}

fn the_chat(s: &Session, id: &str) -> Chat {
    s.ai.assistant.chat(id).cloned().expect("the chat")
}

fn budget() -> Value {
    json!({"name": "Budget", "format": "xlsx", "sheets": [{"name": "Q1", "columns": ["Item", "Cost"], "rows": [["Paint", 12.5], ["=HYPERLINK(\"x\")", null]]}]})
}

/// A chat whose model made the budget workbook: its id, and the next question.
fn made(s: &mut Session) -> (String, u64) {
    let c = send(s, None, "Put the costs in a spreadsheet");
    let (q, _) = question(s);
    calls(s, q, &[("make_file", budget())]);
    let (next, _) = question(s);
    (c, next)
}

/// The model makes a workbook: it's in the chat at once, nothing to approve, its id told the
/// model; it reads back as written, its formula-like text kept as text.
#[test]
fn a_file_is_made_in_the_chat_at_once() {
    let mut s = ready("ai-made-file");
    let (c, _) = {
        let c = send(&mut s, None, "Put the costs in a spreadsheet");
        let (q, _) = question(&mut s);
        calls(&mut s, q, &[("make_file", budget())]);
        let (next, sent) = question(&mut s);
        let result = sent.turns.iter().flat_map(|t| &t.results).find(|r| r.id == "call_0").map(|r| r.content.clone()).unwrap();
        assert!(result.contains("Budget.xlsx") && result.contains("f1"), "{result}");
        (c, next)
    };
    let chat = the_chat(&s, &c);
    assert_eq!(chat.runs[0].state, RunState::Ran, "made at once, not proposed");
    let [f] = chat.files.as_slice() else { panic!("one file: {:?}", chat.files) };
    assert_eq!((f.id.as_str(), f.name.as_str(), f.call.as_str()), ("f1", "Budget.xlsx", "call_0"));
    assert_eq!(f.accounts, chat.accounts);
    let Some(Preview::Workbook(sheets)) = office::preview(&f.name, &f.mime, &f.data) else { panic!("a workbook") };
    assert_eq!(sheets[0].1, [vec!["Item", "Cost"], vec!["Paint", "12.5"], vec!["=HYPERLINK(\"x\")"]]);
    // The window reads its bytes, and its card shows the file, not the bytes.
    let (name, bytes) = s.assistant_file(&c, "f1").unwrap();
    assert_eq!((name.as_str(), bytes.len()), ("Budget.xlsx", f.data.len()));
    let shown = s.run("assistant.chat", &json!({"chat": c})).unwrap();
    assert_eq!(shown["chat"]["files"][0], json!({"id": "f1", "name": "Budget.xlsx", "mime": f.mime, "bytes": f.data.len(), "made": f.made}));
}

/// A text becomes a Word document or a PDF; what can't be made says why, and makes nothing.
#[test]
fn a_text_becomes_a_document_and_junk_is_refused() {
    let mut s = ready("ai-made-docs");
    let c = send(&mut s, None, "Write it up");
    let (q, _) = question(&mut s);
    let text = json!({"title": "Plan", "blocks": [{"type": "heading", "text": "Budget"}, {"type": "bullets", "items": ["Paint"]}]});
    let doc = json!({"name": "plan.pdf", "format": "docx", "title": text["title"], "blocks": text["blocks"]});
    let pdf = json!({"name": "plan", "format": "pdf", "title": text["title"], "blocks": text["blocks"]});
    let junk = [
        json!({"name": "x", "format": "exe"}),
        json!({"name": "x", "format": "csv", "sheets": [{"rows": [[1]]}, {"rows": [[2]]}]}),
        json!({"name": "x", "format": "xlsx", "sheets": "rows"}),
        json!({"name": "x", "format": "docx", "blocks": [{"type": "picture"}]}),
        json!({"name": "x", "format": "pdf"}),
    ];
    let mut all = vec![("make_file", doc), ("make_file", pdf)];
    all.extend(junk.iter().map(|j| ("make_file", j.clone())));
    calls(&mut s, q, &all);
    let chat = the_chat(&s, &c);
    let names: Vec<&str> = chat.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["plan.docx", "plan.pdf"]);
    assert!(chat.files[1].data.starts_with(b"%PDF-"));
    assert!(mailcraft_mime::pdf_text(&chat.files[1].data).unwrap().contains("Budget"));
    let failed = chat.runs.iter().filter(|r| r.state == RunState::Failed).count();
    let said: Vec<&str> = chat.runs.iter().map(|r| r.result.as_str()).collect();
    assert_eq!(failed, junk.len(), "{said:?}");
}

/// A chat holds at most 20 files: the next is refused, saying so.
#[test]
fn a_chat_holds_twenty_files_at_most() {
    let mut s = ready("ai-made-many");
    let c = send(&mut s, None, "Make lots");
    let (q, _) = question(&mut s);
    let one = json!({"name": "n", "format": "csv", "sheets": [{"rows": [["a"]]}]});
    // Over two steps: a step runs 16 calls at most.
    let half = CHAT_FILES_MOST / 2;
    calls(&mut s, q, &vec![("make_file", one.clone()); half]);
    let (q, _) = question(&mut s);
    let rest: Vec<(&str, Value)> = (half..=CHAT_FILES_MOST).map(|_| ("make_file", one.clone())).collect();
    calls(&mut s, q, &rest);
    let chat = the_chat(&s, &c);
    assert_eq!(chat.files.len(), CHAT_FILES_MOST);
    let last = chat.runs.last().unwrap();
    assert_eq!(last.state, RunState::Failed);
    assert!(last.result.contains("20 files"), "{}", last.result);
    let ids: std::collections::BTreeSet<&str> = chat.files.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids.len(), CHAT_FILES_MOST, "each its own id");
}

/// The file goes with the message the model writes, once the person approves it: opened with it
/// attached, beside a file of a message the chat read, copied from that message.
#[test]
fn a_message_carries_the_files_made_and_forwarded() {
    let mut s = ready("ai-made-attached");
    let (c, q) = made(&mut s);
    let story = s.list.iter().find(|m| m.subject == "Storyboard review on Thursday").map(|m| m.key.to_id()).unwrap();
    s.run("list.open", &json!({"key": story})).unwrap();
    s.take_jobs();
    let input = json!({"to": "zoe@studio.example", "subject": "Costs", "body": "Attached.", "files": ["f1"], "forward_files": [{"id": story, "name": "colour-key.png"}]});
    calls(&mut s, q, &[("write_message", input)]);
    let chat = the_chat(&s, &c);
    let run = chat.runs.iter().find(|r| r.tool == "write_message").unwrap();
    assert_eq!(run.state, RunState::Proposed, "{}", run.result);
    assert!(run.what.contains("with 2 files: Budget.xlsx, colour-key.png"), "{}", run.what);
    assert!(s.compose.is_none() && s.composes.is_empty(), "nothing written before it's approved");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let made = the_chat(&s, &c).files[0].data.clone();
    let w = s.compose.as_ref().or(s.composes.last()).expect("opened");
    let names: Vec<&str> = w.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Budget.xlsx", "colour-key.png"]);
    assert_eq!(w.attachments[0].data, made);
    assert!(!w.attachments[1].data.is_empty());
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Send { .. })), "not sent");
}

/// Saved in Drafts rather than opened, the message keeps its file there too.
#[test]
fn a_draft_saved_in_drafts_carries_the_file() {
    let mut s = ready("ai-made-draft");
    let (c, q) = made(&mut s);
    let input = json!({"to": "zoe@studio.example", "subject": "Costs", "body": "Attached.", "files": ["f1"], "save": "drafts"});
    calls(&mut s, q, &[("write_message", input)]);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    s.take_jobs();
    let drafts = s.folder_state("sample", "Drafts").messages.clone();
    let draft = drafts.iter().find(|m| m.subject == "Costs").expect("in Drafts");
    assert!(draft.has_attachments);
    let raw = s.body_raw(&draft.key).expect("its source");
    let files = mailcraft_mime::parse(&raw).unwrap().attachments;
    assert_eq!(files.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Budget.xlsx"]);
}

/// A file the chat doesn't have, or a message's the model may not read, is refused as it's
/// proposed.
#[test]
fn files_a_message_cant_carry_are_refused() {
    let mut s = ready("ai-made-refused");
    let (c, q) = made(&mut s);
    let story = s.list.iter().find(|m| m.subject == "Storyboard review on Thursday").map(|m| m.key.to_id()).unwrap();
    let cases = [
        json!({"body": "x", "files": ["f9"]}),
        json!({"body": "x", "files": "f1"}),
        json!({"body": "x", "forward_files": [{"id": story}]}),
        json!({"body": "x", "forward_files": [{"id": "nowhere", "name": "a.png"}]}),
        json!({"body": "x", "forward_files": [{"id": story, "name": "not-there.png"}]}),
    ];
    calls(&mut s, q, &cases.iter().map(|c| ("write_message", c.clone())).collect::<Vec<_>>());
    let chat = the_chat(&s, &c);
    let writes: Vec<_> = chat.runs.iter().filter(|r| r.tool == "write_message").collect();
    assert_eq!(writes.len(), cases.len());
    let said: Vec<&str> = writes.iter().map(|r| r.result.as_str()).collect();
    assert!(writes.iter().all(|r| r.state == RunState::Failed), "{said:?}");
}

/// A file named again goes once: a message carries no more files than the chat holds (a loop's
/// card names at most that many and those forwarded).
#[test]
fn a_file_named_twice_goes_once() {
    let mut s = ready("ai-made-twice");
    let (c, q) = made(&mut s);
    let input = json!({"to": "zoe@studio.example", "subject": "Costs", "body": "Attached.", "files": vec!["f1"; 50].into_iter().chain([" f1 "]).collect::<Vec<_>>()});
    calls(&mut s, q, &[("write_message", input)]);
    let run = the_chat(&s, &c).runs.into_iter().find(|r| r.tool == "write_message").unwrap();
    assert_eq!(run.state, RunState::Proposed, "{}", run.result);
    assert!(run.what.contains(" with Budget.xlsx"), "{}", run.what);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let w = s.compose.as_ref().or(s.composes.last()).expect("opened");
    assert_eq!(w.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Budget.xlsx"]);
}

/// A message's file is forwarded only by its name, which the card shows: one named by its index
/// alone, or by an index that is another file's, is refused (the person would approve one file
/// and send another).
#[test]
fn a_forwarded_file_is_the_one_named() {
    let mut s = ready("ai-made-named");
    let (c, q) = made(&mut s);
    let key = s.list.iter().find(|m| m.subject == "Storyboard review on Thursday").map(|m| m.key.clone()).unwrap();
    let story = key.to_id();
    s.run("list.open", &json!({"key": story})).unwrap();
    s.take_jobs();
    let raw = s.body_raw(&key).expect("its source");
    let png = mailcraft_mime::parse(&raw).unwrap().attachments.iter().find(|a| a.name == "colour-key.png").map(|a| a.index).unwrap();
    let cases = [
        json!({"body": "x", "forward_files": [{"id": story, "index": png}]}),
        json!({"body": "x", "forward_files": [{"id": story, "name": "invoice.pdf", "index": png}]}),
        json!({"body": "x", "forward_files": [{"id": story, "name": "colour-key.png", "index": png}]}),
    ];
    calls(&mut s, q, &cases.iter().map(|c| ("write_message", c.clone())).collect::<Vec<_>>());
    let chat = the_chat(&s, &c);
    let states: Vec<(RunState, &str)> = chat.runs.iter().filter(|r| r.tool == "write_message").map(|r| (r.state, r.result.as_str())).collect();
    assert!(matches!(states[..], [(RunState::Failed, _), (RunState::Failed, _), (RunState::Proposed, _)]), "{states:?}");
}

/// A file is saved where the person asked (never one that could run a program to be opened);
/// deleting the chat deletes its files.
#[test]
fn a_file_is_saved_and_goes_with_its_chat() {
    let mut s = ready("ai-made-saved");
    let (c, _) = made(&mut s);
    let dir = std::env::temp_dir().join(format!("mailcraft-made-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Budget.xlsx");
    let v = s.run("assistant.saveFile", &json!({"chat": c, "file": "f1", "path": path.to_string_lossy(), "open": true})).unwrap();
    assert_eq!(std::fs::read(&path).unwrap().len() as u64, v["bytes"].as_u64().unwrap());
    let run = dir.join("Budget.exe");
    assert!(s.run("assistant.saveFile", &json!({"chat": c, "file": "f1", "path": run.to_string_lossy(), "open": true})).is_err());
    assert!(s.run("assistant.saveFile", &json!({"chat": c, "file": "f7", "path": path.to_string_lossy()})).is_err());
    std::fs::remove_dir_all(&dir).ok();
    s.run("assistant.delete", &json!({"chat": c})).unwrap();
    assert!(s.assistant_file(&c, "f1").is_err());
}

/// Kept and read again, a chat's files are as they were; a damaged or grown list is read within
/// the caps, without a crash.
#[test]
fn a_chats_files_are_kept_within_the_caps() {
    let file = |n: usize, bytes: usize| MadeFile {
        id: format!("f{n}"),
        call: "call_0".into(),
        name: format!("{n}.csv"),
        mime: "text/csv".into(),
        data: vec![b'a'; bytes],
        made: 1,
        accounts: vec!["sample".into()],
        from: String::new(),
    };
    let chat = Chat { id: "c1".into(), files: vec![file(1, 3), file(2, 4)], ..Chat::default() };
    let kept = serde_json::to_string(&chat).unwrap();
    assert!(kept.contains("\"data\":\"YWFh\""), "bytes kept as base64");
    assert_eq!(serde_json::from_str::<Chat>(&kept).unwrap(), chat);
    let many = Chat { files: (1..=30).map(|n| file(n, 10)).collect(), ..Chat::default() };
    let back: Chat = serde_json::from_str(&serde_json::to_string(&many).unwrap()).unwrap();
    assert_eq!(back.files.len(), CHAT_FILES_MOST);
    let big = Chat { files: vec![file(1, 15 << 20), file(2, 15 << 20), file(3, 10)], ..Chat::default() };
    let back: Chat = serde_json::from_str(&serde_json::to_string(&big).unwrap()).unwrap();
    assert_eq!(back.files.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["f1", "f3"], "within 20 MB");
    let junk = r#"{"id": "c1", "files": [{"id": "f1", "data": "not base64!"}, {"id": "", "data": "YQ=="}, {"id": "f2", "data": "YQ=="}, {"id": "f2", "data": "Yg=="}]}"#;
    let back: Chat = serde_json::from_str(junk).unwrap();
    assert_eq!(back.files.iter().map(|f| (f.id.as_str(), f.data.as_slice())).collect::<Vec<_>>(), [("f2", &b"a"[..])]);
}

/// A text as a PDF: its title, headings, paragraphs, bullets and table are all in its text.
#[test]
fn a_text_is_made_into_a_pdf() {
    let s = sample_session("ai-made-pdf");
    let text = Text {
        title: String::new(),
        blocks: vec![
            Block::Heading { text: "Festival poster".into(), level: 1 },
            Block::Paragraph { text: "Proofs are due Thursday.\nPrinting starts Monday.".into() },
            Block::Bullets { items: vec!["Colour key".into(), "Storyboard".into()] },
            Block::Table {
                columns: vec!["Item".into(), "Cost".into()],
                rows: vec![vec![Some(Cell::Text("Paint".into())), Some(Cell::Number(12.5))]],
            },
        ],
    };
    let pdf = s.made_pdf(&text, "Poster plan").unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    let read = mailcraft_mime::pdf_text(&pdf).unwrap();
    for words in ["Poster plan", "Festival poster", "Proofs are due Thursday.", "Printing starts Monday.", "Colour key", "Paint", "12.5"] {
        assert!(read.contains(words), "{words} in {read}");
    }
    assert!(s.made_pdf(&Text::default(), "empty").is_err(), "nothing to say");
}
