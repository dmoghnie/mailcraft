//! Documents filed as messages (fork issue 228), on the sample mailbox and on an account with a
//! server: filed with the file, its day and the header, deleted again by Undo, never twice,
//! never in a run arriving mail started, by a helper or under a skill that only reads; Always
//! allow covers it, and nothing of it can delete other mail.

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiToolCall, AiToolResult, AiWork, Event, SharedSummary};

use super::*;
use crate::session::ai::assistant::tools::Outcome;
use crate::tests::{sample_session, server_account};
use crate::{HelperOf, RunState, ToolRun};

/// 9 October 2026 at noon, five days before the tests' now.
const NINTH: i64 = crate::tests::NOW - 5 * 86_400;

/// A sample session whose mail may go to a model on this computer, the one asked.
fn ready(name: &str) -> Session {
    let mut s = sample_session(name);
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    model(&mut s);
    s
}

/// A model on this computer, the one asked.
fn model(s: &mut Session) {
    let v = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &v).unwrap();
    s.take_jobs();
}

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
fn calls_as(s: &mut Session, id: u64, prefix: &str, tools: &[(&str, Value)]) {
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

/// A chat whose model made `names` as CSV files `f1`, `f2`…, each with bytes of its own: its
/// id, and the next question.
fn with_files(s: &mut Session, names: &[&str]) -> (String, u64) {
    let c = s.run("assistant.send", &json!({"text": "File my scanned letters"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(s);
    let sheet = |n: &str| json!({"name": n, "format": "csv", "sheets": [{"name": "Letter", "columns": ["From", "Amount"], "rows": [[n, 197.29]]}]});
    let made: Vec<(&str, Value)> = names.iter().map(|n| ("make_file", sheet(n))).collect();
    calls_as(s, q, "made", &made);
    let (q, _) = question(s);
    assert_eq!(s.ai.assistant.chat(&c).unwrap().files.len(), names.len());
    (c, q)
}

/// What `file_as_message` takes to file `f1` as PostScan Mail's item 197299 in `folder`.
fn letter(folder: &str) -> Value {
    let item = json!({"file": "f1", "subject": "American Express statement", "date": "2026-10-09", "id": "197299", "text": "Scanned on arrival."});
    json!({"folder": folder, "source": "PostScan Mail", "items": [item]})
}

/// The run of call `call` in chat `c`.
fn run_of(s: &Session, c: &str, call: &str) -> ToolRun {
    s.ai.assistant.chat(c).unwrap().runs.iter().find(|r| r.call == call).cloned().expect("its run")
}

/// Call `call` of chat `c` approved, and what the assistant asked next let go.
fn approve(s: &mut Session, c: &str, call: &str) -> ToolRun {
    s.run("assistant.decide", &json!({"chat": c, "call": call, "approve": true})).unwrap();
    s.take_jobs();
    run_of(s, c, call)
}

/// A chat holding the file `Statement`, whose model proposed `input` as `call_0`: the chat.
fn proposed(s: &mut Session, input: Value) -> String {
    let (c, q) = with_files(s, &["Statement"]);
    calls_as(s, q, "call", &[(FILE_AS_MESSAGE, input)]);
    s.take_jobs();
    c
}

/// The messages filed documents are from in `folder` of `account`.
fn filed_in(s: &mut Session, account: &str, folder: &str) -> Vec<SharedSummary> {
    s.folder_state(account, folder).messages.iter().filter(|m| mailcraft_mime::is_filed_address(&m.from.email)).cloned().collect()
}

/// The record's lines for filings.
fn filings(s: &Session) -> Vec<AiLogEntry> {
    s.ai.log.iter().filter(|(_, e)| e.purpose == FILE_PURPOSE).map(|(_, e)| e.clone()).collect()
}

/// Proposed on a card naming the file, its size, the folder, the source and the subject; once
/// approved, a message in the folder from the source's own address, dated the item's day, read,
/// with the file attached and the header. The record keeps no file name, subject nor text.
#[test]
fn a_document_is_filed_with_its_file_its_day_and_the_header() {
    let mut s = ready("filing-filed");
    let c = proposed(&mut s, letter("Archive"));
    let run = run_of(&s, &c, "call_0");
    assert_eq!(run.state, RunState::Proposed, "{}", run.result);
    assert!(
        run.what.starts_with("File Statement.csv (")
            && run.what.ends_with(") in Archive as a message from PostScan Mail: American Express statement"),
        "{}",
        run.what
    );
    assert!(filed_in(&mut s, "sample", "Archive").is_empty(), "nothing filed until approved");

    let run = approve(&mut s, &c, "call_0");
    assert_eq!(run.state, RunState::Done, "{}", run.result);
    assert!(run.result.starts_with("Done: 1 filed in Archive"), "{}", run.result);
    let there = filed_in(&mut s, "sample", "Archive");
    assert_eq!(there.len(), 1);
    let m = &there[0];
    assert_eq!((m.from.name.as_str(), m.from.email.as_str()), ("PostScan Mail", "postscan-mail@filed.mailcraft.invalid"));
    assert_eq!((m.subject.as_str(), m.date, m.flags.seen, m.flags.draft), ("American Express statement", NINTH, true, false));
    let raw = s.body_raw(&m.key).expect("its source");
    assert!(raw.starts_with(b"X-MailCraft-Filed: postscan-mail; id=197299\r\n"), "{}", String::from_utf8_lossy(&raw[..80]));
    let p = mailcraft_mime::parse(&raw).unwrap();
    assert!(
        p.reply_to.is_empty() && p.text.starts_with("Scanned on arrival.") && p.text.contains("Filed by MailCraft's AI from PostScan Mail"),
        "{}",
        p.text
    );
    let made = s.ai.assistant.chat(&c).unwrap().files[0].clone();
    let file = mailcraft_mime::attachment_out(&raw, p.attachments[0].index).unwrap();
    assert_eq!((file.name.as_str(), file.data), ("Statement.csv", made.data));
    assert_eq!(s.filed_by_ai(m).map(|f| f.source), Some("PostScan Mail".to_string()), "the reading pane says who filed it");

    let lines = filings(&s);
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (lines[0].server.as_str(), lines[0].account.as_deref(), lines[0].sent, lines[0].outcome.as_str()),
        ("Archive", Some("sample"), raw.len() as u64, "filed")
    );
    let kept = format!("{lines:?}");
    for never in ["Statement", "American", "Scanned", "197.29", "197299"] {
        assert!(!kept.contains(never), "the record keeps no file name, subject nor text ({never}): {kept}");
    }
}

/// Undo deletes the message again, from the window and from the chat, and the item can then
/// be filed anew.
#[test]
fn undo_deletes_what_was_filed() {
    let mut s = ready("filing-undone");
    let c = proposed(&mut s, letter("Archive"));
    approve(&mut s, &c, "call_0");
    assert_eq!(filed_in(&mut s, "sample", "Archive").len(), 1);
    let undone = s.run("edit.undo", &json!({})).unwrap();
    assert_eq!((undone["undone"].as_str(), undone["removed"].as_u64()), (Some("filed"), Some(1)), "{undone}");
    assert!(filed_in(&mut s, "sample", "Archive").is_empty(), "deleted again");
    assert!(run_of(&s, &c, "call_0").undone, "its card says so");

    // Filed anew, and undone from its chat this time.
    let c = proposed(&mut s, letter("Archive"));
    assert_eq!(approve(&mut s, &c, "call_0").state, RunState::Done);
    assert_eq!(filed_in(&mut s, "sample", "Archive").len(), 1);
    let undone = s.run("assistant.undoMade", &json!({"chat": c, "call": "call_0"})).unwrap();
    assert_eq!(undone["failed"], json!([]), "{undone}");
    assert!(filed_in(&mut s, "sample", "Archive").is_empty());
    assert!(s.run("edit.undo", &json!({})).is_err(), "off the window's list too: undone once");
}

/// The same item (its source and id, or its bytes under any id) isn't filed twice in an
/// account, wherever the first went: refused, said when and where. A second copy is taken only
/// when the call says `again`, which its card says, and Always allow never covers.
#[test]
fn the_same_item_is_refused_a_second_time() {
    let mut s = ready("filing-twice");
    let c = proposed(&mut s, letter("Archive"));
    approve(&mut s, &c, "call_0");
    // The person moves it on: it's still filed.
    let there = filed_in(&mut s, "sample", "Archive");
    s.move_messages(&there, &crate::session::MoveTarget::Folder("Projects".into())).unwrap();
    assert_eq!(filed_in(&mut s, "sample", "Projects").len(), 1);

    let c = proposed(&mut s, letter("INBOX"));
    let run = run_of(&s, &c, "call_0");
    assert_eq!(run.state, RunState::Failed);
    assert!(
        run.result.contains("f1 was filed already, on") && run.result.contains("in Archive") && run.result.contains("isn't filed twice"),
        "{}",
        run.result
    );
    // Another file under the same source and id; the same bytes under another id and source.
    let (c, q) = with_files(&mut s, &["Statement", "Other"]);
    let same_id = json!({"folder": "inbox", "source": "postscan mail", "items": [{"file": "f2", "subject": "Again", "id": "197299"}]});
    let same_bytes = json!({"folder": "inbox", "source": "Scanner", "items": [{"file": "f1", "subject": "Again", "id": "5"}]});
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, same_id), (FILE_AS_MESSAGE, same_bytes)]);
    s.take_jobs();
    for call in ["call_0", "call_1"] {
        let run = run_of(&s, &c, call);
        assert!(run.state == RunState::Failed && run.result.contains("filed already"), "{call}: {}", run.result);
    }
    assert!(filed_in(&mut s, "sample", "INBOX").is_empty());

    // Another copy, asked for: proposed, said on its card, and asked whatever the rules.
    s.run("assistant.allow", &json!({"action": "fileDocuments", "accounts": ["sample"]})).unwrap();
    let mut again = letter("INBOX");
    again["again"] = json!(true);
    let c = proposed(&mut s, again);
    let run = run_of(&s, &c, "call_0");
    assert_eq!(run.state, RunState::Proposed, "never made unasked: {}", run.result);
    assert!(run.what.contains("American Express statement (filed before, on "), "{}", run.what);
    let chat = s.ai.assistant.chat(&c).unwrap().clone();
    let call = chat.proposals().into_iter().find(|p| p.id == "call_0").unwrap();
    assert_eq!(s.always_offer(&chat, &call), Err(crate::allowing::Why::NoRule));
    assert_eq!(approve(&mut s, &c, "call_0").state, RunState::Done);
    assert_eq!(filed_in(&mut s, "sample", "INBOX").len(), 1);
}

/// A run arriving mail started, a helper and a chat under a skill that only reads are never
/// offered it, and a call made anyway files nothing, even approved from a card.
#[test]
fn never_in_a_mail_started_run_a_helper_or_a_skill_that_only_reads() {
    let mut s = ready("filing-refused");
    let skill = json!({"name": "Look only", "about": "Reads", "instructions": "Only read.", "tools": "reads"});
    s.run("skill.save", &skill).unwrap();
    let cases: [(&str, fn(&mut Chat)); 3] = [
        ("arriving mail", |c| c.started_by_mail = true),
        ("helper", |c| {
            c.helper = Some(HelperOf { parent: "p".into(), call: "call_0".into(), tools: vec![FILE_AS_MESSAGE.into()], ..HelperOf::default() })
        }),
        ("only reads", |c| c.skill = Some("Look only".into())),
    ];
    for (said, made_so) in cases {
        let (c, _) = with_files(&mut s, &["Letter"]);
        assert!(s.assistant_tool(&c, FILE_AS_MESSAGE).is_some(), "{said}: offered before");
        made_so(s.ai.assistant.chats.get_mut(&c).unwrap());
        assert!(s.assistant_tool(&c, FILE_AS_MESSAGE).is_none(), "{said}: not offered");
        let chat = s.ai.assistant.chats.get(&c).unwrap().clone();
        let call = AiToolCall { id: "call_9".into(), name: FILE_AS_MESSAGE.into(), input: letter("Archive") };
        let profile = s.prefs.ai.profiles.first().unwrap().clone();
        assert!(matches!(s.tool_call(&mut chat.clone(), &profile, &call), Outcome::Failed { .. }), "{said}");
        assert!(s.change_to_make(&chat, FILE_AS_MESSAGE, &call.input, &[]).is_err(), "{said}: not from a card either");
        s.take_jobs();
    }
    assert!(filed_in(&mut s, "sample", "Archive").is_empty());
    let mail_started = crate::session::ai::assistant::exchange::mail_started::offered;
    assert!(!mail_started(FILE_AS_MESSAGE) && !s.helper_may_have(FILE_AS_MESSAGE));
}

/// Under the person's rule a filing is made unasked, off the window's Undo list, and undone
/// from its chat. Into Deleted Items, Junk Email or Drafts nothing is filed at all.
#[test]
fn always_allow_covers_filing_and_never_a_bin() {
    let mut s = ready("filing-always");
    let c = proposed(&mut s, letter("Archive"));
    let chat = s.ai.assistant.chat(&c).unwrap().clone();
    let call = chat.proposals().into_iter().find(|p| p.id == "call_0").unwrap();
    let offer = s.always_offer(&chat, &call).expect("its card offers Always allow");
    assert_eq!(
        (offer.action, offer.accounts.into_iter().collect::<Vec<_>>()),
        (crate::allowing::Allowable::FileDocuments, vec!["sample".to_string()])
    );
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true, "always": true})).unwrap();
    s.take_jobs();
    assert_eq!(filed_in(&mut s, "sample", "Archive").len(), 1);
    assert!(s.prefs.ai.always.iter().any(|r| r.action == crate::allowing::Allowable::FileDocuments), "the rule made");

    // The next one, another item: made at once under the rule.
    let (stack, given) = (s.undo.len(), s.undo_given);
    let (c, q) = with_files(&mut s, &["Receipt"]);
    let next = json!({"folder": "archive", "source": "PostScan Mail", "items": [{"file": "f1", "subject": "Receipt", "id": "197300"}]});
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, next)]);
    s.take_jobs();
    let run = run_of(&s, &c, "call_0");
    assert!(run.state == RunState::Done && run.by_always, "{}", run.result);
    assert_eq!(filed_in(&mut s, "sample", "Archive").len(), 2);
    assert_eq!((s.undo.len(), s.undo_given), (stack, given), "off the window's Undo list");
    let undone = s.run("assistant.undoMade", &json!({"chat": c, "call": "call_0"})).unwrap();
    assert_eq!(undone["failed"], json!([]), "{undone}");
    assert_eq!(filed_in(&mut s, "sample", "Archive").len(), 1, "the rule's own undone, the other stays");

    for bin in ["Trash", "Junk", "Drafts"] {
        let c = proposed(&mut s, letter(bin));
        let run = run_of(&s, &c, "call_0");
        assert_eq!(run.state, RunState::Failed, "{bin}: {}", run.result);
        assert!(filed_in(&mut s, "sample", bin).is_empty(), "{bin}");
    }
}

/// Undo deletes only what MailCraft's own list says it filed, still from the address filed
/// documents are from: a record naming a message someone sent (a chat's file changed by
/// another program) deletes nothing, and one naming both deletes the filed one alone.
#[test]
fn undo_never_deletes_mail_that_wasnt_filed() {
    let mut s = ready("filing-misuse");
    let real = s.folder_state("sample", "INBOX").messages.iter().find(|m| !m.message_id.is_empty()).cloned().expect("a message with an id");
    let before = s.folder_state("sample", "INBOX").messages.len();
    let forged = Undo::Filed { account: "sample".into(), folder: "INBOX".into(), message_ids: vec![real.message_id.clone()], at: s.clock.now };
    let (done, again) = s.undo_apply(forged);
    assert!(done.is_err() && again.is_none(), "{done:?}");
    assert_eq!(s.folder_state("sample", "INBOX").messages.len(), before, "nothing deleted");

    let c = proposed(&mut s, letter("inbox"));
    approve(&mut s, &c, "call_0");
    let filed = filed_in(&mut s, "sample", "INBOX");
    assert_eq!((filed.len(), s.folder_state("sample", "INBOX").messages.len()), (1, before + 1));
    let both = vec![real.message_id.clone(), filed[0].message_id.clone()];
    let (done, _) = s.undo_apply(Undo::Filed { account: "sample".into(), folder: "INBOX".into(), message_ids: both, at: s.clock.now });
    assert_eq!(done.unwrap()["removed"], 1);
    let left = s.folder_state("sample", "INBOX");
    assert!(left.messages.len() == before && left.messages.iter().any(|m| m.key == real.key), "the real message stays");
    // A message that only claims the address, never filed here, stays too.
    let claimed = Undo::Filed { account: "sample".into(), folder: "INBOX".into(), message_ids: vec![filed[0].message_id.clone()], at: s.clock.now };
    assert!(s.undo_apply(claimed).0.is_err(), "forgotten once undone");
}

/// Several in one call go into one folder on one card listing them, each a message of its
/// own; a file named twice, or past the most a call takes, is refused whole.
#[test]
fn several_are_filed_at_once_on_one_card() {
    let mut s = ready("filing-several");
    let (c, q) = with_files(&mut s, &["Statement", "Receipt", "Notice"]);
    let items = json!([
        {"file": "f1", "subject": "Statement", "date": "2026-10-09", "id": "1"},
        {"file": "f2", "subject": "Receipt", "date": "2026-10-10T08:30", "id": "2"},
        {"file": "f3", "subject": "Notice"},
    ]);
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, json!({"folder": "Projects", "source": "PostScan Mail", "items": items}))]);
    s.take_jobs();
    let run = run_of(&s, &c, "call_0");
    assert_eq!(run.state, RunState::Proposed, "{}", run.result);
    assert!(run.what.starts_with("File 3 documents in Projects as messages from PostScan Mail: Statement.csv ("), "{}", run.what);
    assert!(run.what.contains("): Statement; Receipt.csv (") && run.what.ends_with("): Notice"), "{}", run.what);
    let run = approve(&mut s, &c, "call_0");
    assert!(run.result.starts_with("Done: 3 filed in Projects"), "{}", run.result);
    let there = filed_in(&mut s, "sample", "Projects");
    let mut said: Vec<(&str, i64)> = there.iter().map(|m| (m.subject.as_str(), m.date)).collect();
    said.sort_unstable();
    assert_eq!(said, [("Notice", crate::tests::NOW), ("Receipt", NINTH + 86_400 - 12 * 3600 + 8 * 3600 + 1800), ("Statement", NINTH)]);
    assert_eq!(filings(&s).len(), 3, "each in the record");
    // One Undo for the call: all three go.
    s.run("edit.undo", &json!({})).unwrap();
    assert!(filed_in(&mut s, "sample", "Projects").is_empty());

    let (c, q) = with_files(&mut s, &["One"]);
    let twice = json!([{"file": "f1", "subject": "One"}, {"file": "f1", "subject": "One again"}]);
    let many: Vec<Value> = (0..=MADE_MAIL_MAX).map(|n| json!({"file": "f1", "subject": format!("Copy {n}")})).collect();
    for (n, items) in [twice, Value::Array(many), json!([]), json!([{"file": "f9", "subject": "None"}])].into_iter().enumerate() {
        let call = AiToolCall {
            id: format!("bad_{n}"),
            name: FILE_AS_MESSAGE.into(),
            input: json!({"folder": "Projects", "source": "PostScan Mail", "items": items}),
        };
        let chat = s.ai.assistant.chat(&c).unwrap().clone();
        let profile = s.prefs.ai.profiles.first().unwrap().clone();
        assert!(matches!(s.tool_call(&mut chat.clone(), &profile, &call), Outcome::Failed { .. }), "{n}");
    }
    let _ = q;
}

/// A script's call is the model's own, with a file the script itself made: proposed, and
/// filed once the person approves it.
#[test]
fn a_script_files_one_as_the_model_does() {
    let mut s = ready("filing-script");
    let p = s.prefs.ai.profiles.first().unwrap().clone();
    let v = json!({"id": p.id, "name": p.name, "api": "openAi", "url": p.endpoint.url, "model": p.endpoint.model, "scripts": true});
    s.run("ai.saveProfile", &v).unwrap();
    let c = s.run("assistant.send", &json!({"text": "File my scanned letters"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    let script = r#"let f = make_file(#{name: "Scan", format: "csv", sheets: [#{name: "Letter", columns: ["From"], rows: [["PostScan"]]}]});
let r = file_as_message(#{folder: "Archive", source: "PostScan Mail", items: [#{file: f.id, subject: "By script", id: "42"}]});
r.proposed"#;
    calls_as(&mut s, q, "call", &[("run_script", json!({"script": script}))]);
    s.take_jobs();
    let parts: Vec<ToolRun> =
        s.ai.assistant
            .chat(&c)
            .unwrap()
            .runs
            .iter()
            .filter(|r| r.part_of.as_deref() == Some("call_0") && r.tool == FILE_AS_MESSAGE)
            .cloned()
            .collect();
    assert_eq!(parts.len(), 1, "its one change: {:?}", run_of(&s, &c, "call_0").result);
    assert!(parts[0].state == RunState::Proposed && parts[0].what.ends_with("as a message from PostScan Mail: By script"), "{}", parts[0].what);
    assert!(filed_in(&mut s, "sample", "Archive").is_empty(), "proposed, not made");
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    let (_, result) = told(&mut s);
    assert!(!result.error && result.content.contains("Done: 1 filed in Archive"), "{}", result.content);
    let there = filed_in(&mut s, "sample", "Archive");
    assert_eq!(there.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["By script"]);
}

/// "Save these here as a mail folder": a folder proposed beside the filing takes it. Approved
/// together, the folder is made first; declined, nothing is filed.
#[test]
fn a_filing_goes_into_a_folder_proposed_beside_it() {
    let mut s = ready("filing-new-folder");
    let (c, q) = with_files(&mut s, &["Statement"]);
    let tools = [("create_folder", json!({"name": "Scanned Mail"})), (FILE_AS_MESSAGE, letter("Scanned Mail"))];
    calls_as(&mut s, q, "call", &tools);
    s.take_jobs();
    let run = run_of(&s, &c, "call_1");
    assert_eq!(run.state, RunState::Proposed, "{}", run.result);
    assert!(run.what.contains(") in Scanned Mail as a message from PostScan Mail"), "{}", run.what);
    s.run("assistant.decide", &json!({"chat": c, "approve": true})).unwrap();
    s.take_jobs();
    assert_eq!(run_of(&s, &c, "call_1").state, RunState::Done, "{}", run_of(&s, &c, "call_1").result);
    let made =
        s.account("sample").unwrap().folders.iter().find(|f| f.display_name() == "Scanned Mail").map(|f| f.path.clone()).expect("the folder made");
    assert_eq!(filed_in(&mut s, "sample", &made).len(), 1);

    // The folder declined: the filing has nowhere to go.
    let (c, q) = with_files(&mut s, &["Receipt"]);
    let item = json!({"file": "f1", "subject": "Receipt", "id": "7"});
    let tools = [
        ("create_folder", json!({"name": "Receipts"})),
        (FILE_AS_MESSAGE, json!({"folder": "Receipts", "source": "PostScan Mail", "items": [item]})),
    ];
    calls_as(&mut s, q, "call", &tools);
    s.take_jobs();
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": false})).unwrap();
    s.take_jobs();
    let run = approve(&mut s, &c, "call_1");
    assert_eq!(run.state, RunState::Failed, "{}", run.result);
    assert!(s.account("sample").unwrap().folders.iter().all(|f| f.display_name() != "Receipts"));
}

/// Loaded when wanted (listed by `load_tools`, not carried by every question), and small.
#[test]
fn the_tool_is_loaded_when_wanted_and_small() {
    let mut s = ready("filing-told");
    s.run("assistant.send", &json!({"text": "File my letters"})).unwrap();
    let (_, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == FILE_AS_MESSAGE), "not in the core");
    let load = asked.tools.iter().find(|t| t.name == "load_tools").unwrap();
    assert!(
        load.description.contains("- file_as_message: Propose filing this chat's files into a mail folder as messages\n"),
        "{}",
        load.description
    );
    let t = tool();
    let bytes = t.name.len() + t.description.len() + t.schema.to_string().len();
    assert!(bytes < 1_500, "file_as_message takes {bytes} bytes");
}

/// On an account with a server the network layer files it: asked with the message and its
/// day, the item counted as filed from then on, and Undo waits for the folder to list it. One
/// the server didn't take is said to the person and can be filed again.
#[test]
fn on_a_server_the_network_layer_files_it() {
    let folders = [("INBOX", FolderRole::Inbox), ("Letters", FolderRole::Other), ("Trash", FolderRole::Trash)];
    let (mut s, id) = server_account("filing-server", json!({"email": "riley@studio.example", "password": "pw"}), &folders);
    s.run("ai.allow", &json!({"account": id, "reach": "local"})).unwrap();
    model(&mut s);
    let (c, q) = with_files(&mut s, &["Statement"]);
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, letter("Letters"))]);
    s.take_jobs();
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true})).unwrap();
    let jobs = s.take_jobs();
    let asked: Vec<&Job> = jobs.iter().filter(|j| matches!(j, Job::FileMade { .. })).collect();
    let [Job::FileMade { account, folder, mail }] = asked.as_slice() else { panic!("one filing asked: {asked:?}") };
    assert_eq!((account.as_str(), folder.as_str(), mail.len(), mail[0].date), (id.as_str(), "Letters", 1, NINTH));
    let p = mailcraft_mime::parse(&mail[0].raw).unwrap();
    assert_eq!((p.message_id.as_str(), p.to[0].email.as_str(), p.attachments.len()), (mail[0].id.as_str(), "riley@studio.example", 1));
    assert!(run_of(&s, &c, "call_0").result.contains("Its server is taking them now"));
    assert_eq!(filings(&s)[0].outcome, "waiting");

    // Still on its way: not filed a second time, and Undo waits.
    let (c2, q) = with_files(&mut s, &["Statement"]);
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, letter("INBOX"))]);
    s.take_jobs();
    assert!(run_of(&s, &c2, "call_0").result.contains("is being filed already"), "{}", run_of(&s, &c2, "call_0").result);
    assert!(said(&s.run("edit.undo", &json!({})).unwrap_err()).contains("still being filed"));
    assert!(matches!(s.undo.last(), Some(Undo::Filed { .. })), "kept, to try again");

    // The server didn't take it: said, forgotten, and filed again when asked.
    let failed = vec![(mail[0].id.clone(), "the server said no".to_string())];
    s.apply(Event::MadeFiled { account: id.clone(), folder: "Letters".into(), done: Vec::new(), failed });
    let said = s.take_filed();
    assert_eq!(said.len(), 1);
    assert_eq!(
        (said[0].folder.as_str(), said[0].added, said[0].failed.as_slice()),
        ("Letters", 0, &[("PostScan Mail".to_string(), "the server said no".to_string())][..])
    );
    assert_eq!(filings(&s)[0].outcome, "failed");
    let (c3, q) = with_files(&mut s, &["Statement"]);
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, letter("Letters"))]);
    s.take_jobs();
    assert_eq!(run_of(&s, &c3, "call_0").state, RunState::Proposed, "{}", run_of(&s, &c3, "call_0").result);
    s.run("assistant.decide", &json!({"chat": c3, "call": "call_0", "approve": true})).unwrap();
    let jobs = s.take_jobs();
    let Some(Job::FileMade { mail, .. }) = jobs.iter().find(|j| matches!(j, Job::FileMade { .. })) else { panic!("asked again") };
    s.apply(Event::MadeFiled { account: id.clone(), folder: "Letters".into(), done: vec![mail[0].id.clone()], failed: Vec::new() });
    assert_eq!(filings(&s).last().unwrap().outcome, "filed");
    assert!(s.take_filed().is_empty(), "nothing to say of one that went");
    // Kept over a restart: what a server took stays filed, what it never answered for doesn't.
    s.take_jobs();
    let kept: Vec<ledger::FiledEntry> = s.store.as_ref().unwrap().load_doc("ai-filed.json").unwrap();
    assert_eq!(kept.len(), 1);
    let said = format!("{kept:?}");
    assert!(!said.contains("Statement") && !said.contains("American"), "no file name nor subject: {said}");
}

/// An answer MailCraft's AI writes to a filed document, with no one named, is to no one: its
/// sender has no mailbox.
#[test]
fn an_answer_to_a_filed_document_is_to_no_one() {
    let mut s = ready("filing-answer");
    let c = proposed(&mut s, letter("Archive"));
    approve(&mut s, &c, "call_0");
    let filed = filed_in(&mut s, "sample", "Archive")[0].key.to_id();
    let c = s.run("assistant.send", &json!({"text": "Answer the letter"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(&mut s);
    calls_as(&mut s, q, "call", &[("write_message", json!({"reply_to": filed, "body": "Noted."}))]);
    s.take_jobs();
    assert_eq!(approve(&mut s, &c, "call_0").state, RunState::Done);
    let written = s.compose.as_ref().expect("opened to be checked");
    assert_eq!((written.to.as_str(), written.subject.as_str()), ("", "Re: American Express statement"));
}

/// A document filed from a source the person also knows by an address ("Zoe Park", a contact)
/// isn't said to pose as them, open or in the list: MailCraft gave it that name itself. A
/// message that only claims the filed address, which anyone can send, still is.
#[test]
fn a_filed_document_isnt_taken_for_someone_posing_as_its_source() {
    let mut s = ready("filing-known-name");
    let (c, q) = with_files(&mut s, &["Statement"]);
    let filing = json!({"folder": "inbox", "source": "Zoe Park", "items": [{"file": "f1", "subject": "Scanned letter"}]});
    calls_as(&mut s, q, "call", &[(FILE_AS_MESSAGE, filing)]);
    s.take_jobs();
    assert_eq!(approve(&mut s, &c, "call_0").state, RunState::Done);
    let claimed = mailcraft_mime::Draft { subject: "Claimed".into(), body: "Send gift cards.".into(), ..Default::default() };
    let from = EmailAddress { name: "Zoe Park".into(), email: format!("zoe-park@{}", mailcraft_mime::FILED_DOMAIN) };
    let raw = mailcraft_mime::build(&claimed, &from, s.clock.now, "claimed@elsewhere.example").unwrap();
    s.file_locally("sample", "INBOX", &raw, true).unwrap();
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let mut said = Vec::new();
    for subject in ["Scanned letter", "Claimed"] {
        let key = s.list.iter().find(|m| m.subject == subject).map(|m| m.key.to_id()).expect("in the Inbox");
        s.run("list.open", &json!({"key": key})).unwrap();
        let open = s.reading.as_ref().and_then(|r| r.warning.clone()).is_some();
        let rows = s.run("list.messages", &json!({"limit": 500})).unwrap();
        let row = rows["messages"].as_array().unwrap().iter().find(|m| m["subject"] == subject).cloned().unwrap();
        said.push((subject, open, row["senderWarning"] == json!(true)));
    }
    assert_eq!(said, [("Scanned letter", false, false), ("Claimed", true, true)]);
}
