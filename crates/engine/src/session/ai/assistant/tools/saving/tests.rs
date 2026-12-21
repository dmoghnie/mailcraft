//! Saving the chat's files into a folder the person granted (fork issue 212), on a temporary folder:
//! saved with their subfolders made, under a number where a name is taken, asked first where the
//! folder asks, never outside it (a full path, `..`, a link), nor with no folder granted, in a run
//! arriving mail started, by a helper or under a skill that only reads (`tests/limits.rs`).

use std::path::{Path, PathBuf};

use mailcraft_model::{AiAnswer, AiChat, AiDone, AiToolCall, AiToolResult, AiWork, Event, Job};
use serde_json::{Value, json};

use super::*;
use crate::tests::sample_session;

mod limits;

/// A sample session whose mail may go to a model on this computer, the one asked.
fn ready(name: &str) -> Session {
    let mut s = sample_session(name);
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let v = json!({"name": "Local", "api": "openAi", "url": "http://localhost:11434/v1/", "model": "llama3.2"});
    s.run("ai.saveProfile", &v).unwrap();
    s.take_jobs();
    s
}

/// An empty folder of the test's own, its path with links resolved (as the picker's is kept).
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mailcraft-saving-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

/// `dir` granted, saved into as `mode` says: its id.
fn grant(s: &mut Session, dir: &Path, mode: &str) -> String {
    let shown = s.run("ai.saveFolderAdd", &json!({"path": dir.to_string_lossy()})).unwrap();
    let id = shown["folders"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string();
    if mode != "allowed" {
        s.run("ai.saveFolderMode", &json!({"folder": id, "mode": mode})).unwrap();
    }
    id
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

/// The model answers question `id` with calls of `tools`, numbered from `call_0`.
fn calls(s: &mut Session, id: u64, tools: &[(&str, Value)]) {
    calls_as(s, id, "call", tools);
}

/// The same, numbered from `<prefix>_0`.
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

/// A CSV file made in a chat, named `name`.
fn sheet(name: &str) -> Value {
    json!({"name": name, "format": "csv", "sheets": [{"name": "Letter", "columns": ["From", "Amount"], "rows": [["American Express", 197.29]]}]})
}

/// A chat whose model made `names` as files `f1`, `f2`…: its id, and the next question.
fn with_files(s: &mut Session, names: &[&str]) -> (String, u64) {
    let c = s.run("assistant.send", &json!({"text": "File my scanned letters"})).unwrap()["chat"].as_str().unwrap().to_string();
    let (q, _) = question(s);
    let made: Vec<(&str, Value)> = names.iter().map(|n| ("make_file", sheet(n))).collect();
    calls_as(s, q, "made", &made);
    let (q, _) = question(s);
    assert_eq!(s.ai.assistant.chat(&c).unwrap().files.len(), names.len());
    (c, q)
}

/// The run of call `call_<n>` in chat `c`.
fn run_of(s: &Session, c: &str, call: &str) -> ToolRun {
    s.ai.assistant.chat(c).unwrap().runs.iter().find(|r| r.call == call).cloned().expect("its run")
}

/// The record's lines for saves.
fn saves(s: &Session) -> Vec<AiLogEntry> {
    s.ai.log.iter().filter(|(_, e)| e.purpose == SAVE_PURPOSE).map(|(_, e)| e.clone()).collect()
}

/// Several files saved in one call, at paths the model chose, their subfolders made private to
/// the person: the model is told each one's path and size, never what's in it, and the record
/// keeps the folder's own name and the size, never the file's name or path.
#[test]
fn files_are_saved_into_the_folder_with_their_subfolders() {
    let mut s = ready("saving-saved");
    let dir = folder("saved");
    let id = grant(&mut s, &dir, "allowed");
    let (c, q) = with_files(&mut s, &["Statement", "Receipt"]);
    let files = json!([
        {"file": "f1", "path": "2026/American Express/2026-12-17_American-Express_197299.csv"},
        {"file": "f2", "path": "2026/Shop/receipt.csv"},
    ]);
    calls(&mut s, q, &[("save_to_folder", json!({"folder": id, "files": files}))]);
    let (_, result) = told(&mut s);
    assert!(!result.error, "{}", result.content);
    let first = dir.join("2026/American Express/2026-12-17_American-Express_197299.csv");
    let made = s.ai.assistant.chat(&c).unwrap().files.clone();
    assert_eq!(std::fs::read(&first).unwrap(), made[0].data);
    assert_eq!(std::fs::read(dir.join("2026/Shop/receipt.csv")).unwrap(), made[1].data);
    assert!(result.content.contains("f1 → 2026/American Express/2026-12-17_American-Express_197299.csv"), "{}", result.content);
    assert!(!result.content.contains("197.29") && !result.content.contains(&*dir.to_string_lossy()), "no contents, no full path: {}", result.content);
    assert_eq!(run_of(&s, &c, "call_0").state, RunState::Ran, "saved at once");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join("2026/American Express")).unwrap().permissions().mode() & 0o777, 0o700, "made private");
    }
    let lines = saves(&s);
    assert_eq!(lines.len(), 2);
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    assert_eq!((lines[0].server.as_str(), lines[0].sent, lines[0].outcome.as_str()), (name.as_str(), made[0].data.len() as u64, "saved"));
    let kept = format!("{lines:?}");
    for never in ["Statement", "2026-12-17", "American", "receipt", "Shop"] {
        assert!(!kept.contains(never), "the record keeps no file name nor path ({never}): {kept}");
    }
    assert!(!kept.contains(&*dir.parent().unwrap().to_string_lossy()), "nor the folder's full path: {kept}");
}

/// A name already there is never written over: the file is saved under a number, and the model
/// is told so; saved again, the next number.
#[test]
fn a_name_taken_gets_a_number_and_nothing_is_overwritten() {
    let mut s = ready("saving-numbered");
    let dir = folder("numbered");
    let id = grant(&mut s, &dir, "allowed");
    std::fs::write(dir.join("letter.csv"), b"the person's own").unwrap();
    let (_, q) = with_files(&mut s, &["Letter"]);
    calls(&mut s, q, &[("save_to_folder", json!({"folder": id, "files": [{"file": "f1", "path": "letter.csv"}]}))]);
    let (q, result) = told(&mut s);
    assert!(!result.error && result.content.contains("letter (2).csv") && result.content.contains("a number was added"), "{}", result.content);
    assert_eq!(std::fs::read(dir.join("letter.csv")).unwrap(), b"the person's own", "left as it was");
    calls(&mut s, q, &[("save_to_folder", json!({"folder": id, "files": [{"file": "f1", "path": "letter.csv"}]}))]);
    let (_, result) = told(&mut s);
    assert!(result.content.contains("letter (3).csv"), "{}", result.content);
}

/// A folder set to ask: the call waits on a card naming the file, the folder and the path, and
/// nothing is written until the person approves it; then it's saved.
#[test]
fn a_folder_set_to_ask_saves_once_approved() {
    let mut s = ready("saving-asked");
    let dir = folder("asked");
    let id = grant(&mut s, &dir, "ask");
    let (c, q) = with_files(&mut s, &["Letter"]);
    calls(&mut s, q, &[("save_to_folder", json!({"folder": id, "files": [{"file": "f1", "path": "2026/letter.csv"}]}))]);
    let run = run_of(&s, &c, "call_0");
    assert_eq!(run.state, RunState::Proposed);
    let what = run.what.clone();
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    assert!(what.contains("Letter.csv") && what.contains(&name) && what.contains("2026/letter.csv"), "{what}");
    assert!(!dir.join("2026").exists(), "nothing written before it's approved");
    // Never an Always allow rule: the folder's own setting says whether it asks.
    let always = s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true, "always": true}));
    assert!(always.is_err() && s.prefs.ai.always.is_empty() && !dir.join("2026").exists(), "{always:?}");
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": true})).unwrap();
    assert_eq!(run_of(&s, &c, "call_0").state, RunState::Done, "{}", run_of(&s, &c, "call_0").result);
    assert!(dir.join("2026/letter.csv").is_file());
}

/// Declined, nothing is written.
#[test]
fn declined_nothing_is_saved() {
    let mut s = ready("saving-declined");
    let dir = folder("declined");
    let id = grant(&mut s, &dir, "ask");
    let (c, q) = with_files(&mut s, &["Letter"]);
    calls(&mut s, q, &[("save_to_folder", json!({"folder": id, "files": [{"file": "f1", "path": "letter.csv"}]}))]);
    s.run("assistant.decide", &json!({"chat": c, "call": "call_0", "approve": false})).unwrap();
    assert_eq!(run_of(&s, &c, "call_0").state, RunState::Declined);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

/// A file that could run a program is saved without permission to run, and the model told so.
#[cfg(unix)]
#[test]
fn a_file_that_runs_code_is_saved_without_permission_to_run() {
    use std::os::unix::fs::PermissionsExt;
    let mut s = ready("saving-runnable");
    let dir = folder("runnable");
    let id = grant(&mut s, &dir, "allowed");
    let (_, q) = with_files(&mut s, &["Tool"]);
    calls(
        &mut s,
        q,
        &[("save_to_folder", json!({"folder": id, "files": [{"file": "f1", "path": "bin/run.sh"}, {"file": "f1", "path": "bin/run.command"}]}))],
    );
    let (_, result) = told(&mut s);
    assert!(!result.error && result.content.contains("could run a program"), "{}", result.content);
    for name in ["run.sh", "run.command"] {
        let mode = std::fs::metadata(dir.join("bin").join(name)).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0, "{name}: {mode:o}");
    }
    assert!(runnable(&["x.exe"], "", b"") && runnable(&["notes"], "application/x-sh", b"") && runnable(&["notes"], "", b"#!/bin/sh"));
    assert!(!runnable(&["notes.csv"], "text/csv", b"a,b"));
}

/// The path the model gives is read as names inside the folder: never a full path or `..`.
#[test]
fn a_path_is_read_inside_the_folder() {
    assert_eq!(disk::parts_of(" 2026\\Bank/./statement.pdf ").unwrap(), ["2026", "Bank", "statement.pdf"]);
    assert_eq!(disk::parts_of("a//b.pdf").unwrap(), ["a", "b.pdf"]);
    assert_eq!(disk::parts_of("odd:name?.pdf").unwrap(), ["odd_name_.pdf"]);
    for refused in [
        "",
        "/etc/passwd",
        "\\\\server\\share\\x",
        "~/x.pdf",
        "C:/x.pdf",
        "c:x",
        "../x.pdf",
        "a/../../x.pdf",
        "a/..",
        "a/",
        "a/.",
        "a/b/c/d/e/f/g/h/i.pdf",
    ] {
        assert!(disk::parts_of(refused).is_err(), "{refused}");
    }
}
