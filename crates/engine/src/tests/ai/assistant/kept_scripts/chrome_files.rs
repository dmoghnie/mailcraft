//! Files between a chat and the person's Chrome (`tools/chrome/files.rs`): a download lands in
//! the chat as one of its files, an upload takes only a file the chat holds, both only on
//! approved sites (as AI settings say: on approved sites unasked, asked each time, or off),
//! never on a blocked site nor in a run arriving mail started. Chrome is a fake: its answers
//! are given as events.
#![cfg(target_os = "macos")]

use super::chrome::{approve, card, chrome_answers, chrome_on, connected_chat, listed, nothing_sent, sent};
use super::*;
use mailcraft_model::AiToolResult;
use mailcraft_model::job::ChromeOp;

/// What Chrome gives for a download: a small PDF fixture, deleted from Chrome after.
fn invoice() -> Value {
    json!({"name": "invoice.pdf", "mime": "application/pdf", "size": 12, "data": "JVBERiBmaXh0dXJl", "left": false})
}

/// The result the model was given for its last call, and the next question.
fn told(s: &mut Session) -> (u64, AiToolResult) {
    let (q, asked) = question(s);
    (q, asked.turns.last().unwrap().results[0].clone())
}

/// A chat on Chrome with the tabs listed and the shop's site approved by downloading from it,
/// the file kept in the chat: the chat, and the next question.
fn downloaded(s: &mut Session, name: &str) -> (String, u64) {
    chrome_on(s);
    let (chat, _, q) = connected_chat(s, name);
    let (q, _) = listed(s, q);
    calls(s, q, "", &[("chrome_download", json!({"tab": 12, "selector": "a.invoice"}))]);
    assert!(nothing_sent(s), "a site not approved yet is asked first");
    let (_, run) = card(s, &chat, "chrome_download");
    assert!(run["what"].as_str().unwrap().contains("shop.example"), "{run}");
    approve(s, &chat, "chrome_download");
    let (id, op) = sent(s).pop().unwrap();
    assert_eq!(op, ChromeOp::Download { tab: 12, host: "shop.example".into(), selector: Some("a.invoice".into()), url: None });
    chrome_answers(s, id, invoice());
    let (q, result) = told(s);
    assert!(!result.error && result.content.contains("invoice.pdf") && result.content.contains("file f1"), "{}", result.content);
    assert!(!result.content.contains("JVBER") && !result.content.contains("%PDF"), "never its contents: {}", result.content);
    (chat, q)
}

#[test]
fn a_download_lands_in_the_chat_as_its_file_and_the_record_keeps_only_its_size() {
    let mut s = ready("chrome-download");
    let (chat, q) = downloaded(&mut s, "Get my invoice");
    let files = &s.ai.assistant.chat(&chat).unwrap().files;
    assert_eq!(files.len(), 1);
    assert_eq!(
        (files[0].name.as_str(), files[0].mime.as_str(), files[0].data.as_slice()),
        ("invoice.pdf", "application/pdf", b"%PDF fixture".as_slice())
    );
    let (_, line) = s.ai.log.iter().rev().find(|(_, e)| e.purpose == "chrome download").unwrap();
    assert_eq!((line.server.as_str(), line.received, line.outcome.as_str()), ("shop.example", 12, "answered"));
    assert!(!format!("{line:?}").contains("invoice"), "never the file's name: {line:?}");
    // On the approved site again: unasked.
    calls(&mut s, q, "", &[("chrome_download", json!({"url": "https://shop.example/receipt.pdf"}))]);
    let (_, op) = sent(&mut s).pop().expect("sent at once");
    assert!(matches!(op, ChromeOp::Download { url: Some(_), .. }));
}

#[test]
fn an_upload_takes_only_a_file_the_chat_holds() {
    let mut s = ready("chrome-upload");
    let (_, q) = downloaded(&mut s, "Send my invoice on");
    calls(&mut s, q, "", &[("chrome_upload", json!({"tab": 12, "selector": "input[type=file]", "file": "f9"}))]);
    assert!(nothing_sent(&s));
    let (q, result) = told(&mut s);
    assert!(result.error && result.content.contains("no file f9"), "{}", result.content);
    calls(
        &mut s,
        q,
        "",
        &[("chrome_upload", json!({"tab": 12, "selector": "input[type=file]", "message_file": {"id": "nothing", "name": "a.pdf"}}))],
    );
    assert!(nothing_sent(&s));
    let (q, result) = told(&mut s);
    assert!(result.error, "{}", result.content);
    calls(&mut s, q, "", &[("chrome_upload", json!({"tab": 12, "selector": "input[type=file]", "file": "f1"}))]);
    let (id, op) = sent(&mut s).pop().expect("the chat's own file, on an approved site, unasked");
    let ChromeOp::Upload { name, mime, data, drop, .. } = op else { panic!("an upload") };
    assert_eq!((name.as_str(), mime.as_str(), data.as_str(), drop), ("invoice.pdf", "application/pdf", "JVBERiBmaXh0dXJl", false));
    chrome_answers(&mut s, id, json!(true));
    let (_, result) = told(&mut s);
    assert!(!result.error && result.content.contains("Nothing was submitted"), "{}", result.content);
}

#[test]
fn files_never_move_on_a_blocked_site() {
    let mut s = ready("chrome-files-blocked");
    s.run("ai.scriptBlockedHosts", &json!({"hosts": ["bank.example"]})).unwrap();
    let (_, q) = downloaded(&mut s, "Shop");
    // Tab 15 is on the bank's site, blocked in AI settings.
    calls(&mut s, q, "", &[("chrome_download", json!({"tab": 15, "selector": "a"}))]);
    assert!(nothing_sent(&s));
    let (q, result) = told(&mut s);
    assert!(result.error && result.content.contains("blocked"), "{}", result.content);
    calls(&mut s, q, "", &[("chrome_upload", json!({"tab": 15, "selector": "input", "file": "f1"}))]);
    assert!(nothing_sent(&s));
    let (_, result) = told(&mut s);
    assert!(result.error && result.content.contains("blocked"), "{}", result.content);
}

#[test]
fn ai_settings_say_whether_files_move_unasked_are_asked_each_time_or_are_off() {
    let mut s = ready("chrome-files-settings");
    for mode in ["approved", "ask", "off"] {
        assert_eq!(s.run("ai.chromeDownloads", &json!({"mode": mode})).unwrap()["downloads"], mode);
        assert_eq!(s.run("ai.chromeUploads", &json!({"mode": mode})).unwrap()["uploads"], mode);
    }
    for junk in [json!({}), json!({"mode": "always"}), json!({"mode": 1})] {
        assert!(s.run("ai.chromeDownloads", &junk).is_err() && s.run("ai.chromeUploads", &junk).is_err(), "{junk}");
    }
    for id in ["ai.chromeDownloads", "ai.chromeUploads"] {
        assert!(s.agent_command(id).is_err(), "{id} is the person's alone");
    }
    s.run("ai.chromeDownloads", &json!({"mode": "approved"})).unwrap();
    s.run("ai.chromeUploads", &json!({"mode": "approved"})).unwrap();
    let (chat, q) = downloaded(&mut s, "Shop");
    // Ask each time: a card for each, naming the file and the site, even on an approved site.
    s.run("ai.chromeUploads", &json!({"mode": "ask"})).unwrap();
    calls(&mut s, q, "", &[("chrome_upload", json!({"tab": 12, "selector": "input[type=file]", "file": "f1"}))]);
    assert!(nothing_sent(&s));
    let (_, run) = card(&mut s, &chat, "chrome_upload");
    assert_eq!(run["state"], "proposed");
    let what = run["what"].as_str().unwrap();
    assert!(what.contains("invoice.pdf") && what.contains("shop.example"), "{what}");
    approve(&mut s, &chat, "chrome_upload");
    let (id, _) = sent(&mut s).pop().expect("sent once approved");
    chrome_answers(&mut s, id, json!(true));
    // Off: refused, saying the setting is off.
    s.run("ai.chromeDownloads", &json!({"mode": "off"})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("chrome_download", json!({"tab": 12, "selector": "a"}))]);
    assert!(nothing_sent(&s));
    let (_, result) = told(&mut s);
    assert!(result.error && result.content.contains("downloads in Chrome are off in AI settings"), "{}", result.content);
    // A site forgotten here is asked again.
    assert_eq!(s.chrome_connections()[0].2, ["shop.example"]);
    s.run("ai.chromeForgetSite", &json!({"chat": chat, "site": "shop.example"})).unwrap();
    assert!(s.chrome_share(&chat).unwrap().sites.is_empty());
    assert!(s.run("ai.chromeForgetSite", &json!({"chat": chat, "site": "shop.example"})).is_err(), "not approved any more");
}

#[test]
fn a_run_arriving_mail_started_never_moves_files_in_chrome() {
    let mut s = ready("chrome-files-by-mail");
    chrome_on(&mut s);
    s.assistant_begin("A reply came", &[], "l1", "sample", true).unwrap();
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name.starts_with("chrome_")), "not offered");
    calls(
        &mut s,
        q,
        "",
        &[("chrome_download", json!({"tab": 12, "selector": "a"})), ("chrome_upload", json!({"tab": 12, "selector": "input", "file": "f1"}))],
    );
    assert!(nothing_sent(&s), "named anyway, neither is made");
}
