//! Scripts parse standard JSON and fetch files, not only text (issue #226): `parse_json` takes
//! every escape and `null`; a response that isn't text becomes a file the chat holds, within
//! what a chat's files may be, the script given its id.

use super::*;
use crate::CHAT_FILES_BYTES_MOST;

/// What a script that makes no calls comes to, as the model would be told.
fn ran(script: &str) -> String {
    crate::run_script_against(script, b"")
}

#[test]
fn parse_json_takes_every_escape_and_null() {
    let json = r#"{"url": "https:\/\/files.example\/scan.pdf", "name": "Café 😀", "gone": null, "items": [1, {"deep": null}], "n": 2.5}"#;
    let script = format!(
        "let v = parse_json({}); [v.url, v.name, type_of(v.gone), type_of(v.items[1].deep), v.items.len(), v.n]",
        serde_json::to_string(json).unwrap()
    );
    let said = ran(&script);
    assert!(said.contains(r#"["https://files.example/scan.pdf","Café 😀","()","()",2,2.5]"#), "{said}");
    // Any value at the top, as RFC 8259 has it.
    assert!(ran(r#"parse_json("[true, null]").len()"#).contains("It came to: 2"));
    // An error says where.
    let said = ran(r#"parse_json("{\"a\": [1, 2,}")"#);
    assert!(said.contains("parse_json") && said.contains("line 1 column"), "{said}");
}

/// The kept script `fetch`, called in a new chat, its request answered with `response`: the
/// chat's id and what the model's told next.
fn fetched(s: &mut Session, response: mailcraft_model::ScriptHttpResponse) -> (String, String) {
    s.run("script.save", &json!({"name": "fetch", "about": "Fetches the scan", "code": r#"let r = http(#{url: "https://files.example/scans/scan.pdf", file: true}); r.file"#}))
        .unwrap();
    let chat = send(s, None, "Fetch the scan");
    let (q, _) = question(s);
    calls(s, q, "", &[("fetch", json!({}))]);
    let id = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ScriptHttp { id, request, .. } } => {
                assert!(request.file, "asked for as a file");
                Some(id)
            }
            _ => None,
        })
        .expect("the request goes");
    s.apply(Event::Ai { done: AiDone::ScriptHttp { id, result: Ok(response) } });
    let (_, next) = question(s);
    (chat, results(&next)[0].content.clone())
}

fn ready_to_fetch(name: &str) -> Session {
    let mut s = ready(name);
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s
}

#[test]
fn a_binary_response_becomes_a_file_the_chat_holds() {
    let mut s = ready_to_fetch("http-file");
    let pdf = b"%PDF-1.7\n\xff\xfe binary scan".to_vec();
    let response = mailcraft_model::ScriptHttpResponse {
        status: 200,
        headers: [("Content-Type".to_string(), "application/pdf".to_string())].into(),
        file: Some(pdf.clone()),
        ..Default::default()
    };
    let (chat, said) = fetched(&mut s, response);
    assert!(said.contains(r#""id":"f1""#) && said.contains(r#""name":"scan.pdf""#) && said.contains(r#""type":"application/pdf""#), "{said}");
    assert!(!said.contains("binary scan"), "the bytes aren't given to the model: {said}");
    let shown = s.run("assistant.chat", &json!({"chat": chat})).unwrap();
    let files = shown["chat"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(
        (&files[0]["id"], &files[0]["name"], &files[0]["mime"], &files[0]["bytes"]),
        (&json!("f1"), &json!("scan.pdf"), &json!("application/pdf"), &json!(pdf.len()))
    );
}

#[test]
fn a_response_past_what_a_chat_holds_is_refused() {
    let mut s = ready_to_fetch("http-file-big");
    let response = mailcraft_model::ScriptHttpResponse { status: 200, file: Some(vec![7u8; CHAT_FILES_BYTES_MOST + 1]), ..Default::default() };
    let (chat, said) = fetched(&mut s, response);
    assert!(said.contains("over 20 MB") && said.contains("isn't kept"), "{said}");
    let shown = s.run("assistant.chat", &json!({"chat": chat})).unwrap();
    assert_eq!(shown["chat"]["files"], json!([]));
}
