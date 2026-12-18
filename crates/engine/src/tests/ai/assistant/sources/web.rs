//! The web as the assistant's source (owner decision 11): off until the person turns it on, a
//! search's key kept in the keychain under its provider's name, never in the settings or the
//! record. A search or a page goes only where its query or link can't carry mail it may not:
//! never in a run arriving mail started, never in a chat holding mail of an account not let go
//! to any model (any mail while only local models may be asked), a page only by a link already
//! in the chat, and at most so many a reply. What comes back is fenced off as data, and its
//! links are the answer's sources. Answered here as `net` would, never by a real provider.

use super::*;
use crate::tests::ai::assistant::script::results;
use mailcraft_model::{Job, WebHit, WebPage, WebPageKind};

/// Web search through Brave (its key kept) and pages fetched, both on.
fn web_on(s: &mut Session) {
    s.run("ai.webSearch", &json!({"provider": "brave", "key": "bsk-test-key"})).unwrap();
    s.run("ai.webFetch", &json!({"on": true})).unwrap();
    s.take_jobs();
}

/// The web job queued, if any: a search's id and query, or a page's id and link. The other
/// jobs stay queued (a question asked again).
fn web_job(s: &mut Session) -> Option<(u64, String)> {
    let mut found = None;
    for j in s.take_jobs() {
        match j {
            Job::Ai { work: AiWork::WebSearch { id, search } } => found = Some((id, search.query)),
            Job::Ai { work: AiWork::WebFetch { id, fetch } } => found = Some((id, fetch.url)),
            other => s.jobs.push(other),
        }
    }
    found
}

fn hit(n: u32) -> WebHit {
    WebHit { title: format!("Checklist {n}"), url: format!("https://example.org/{n}"), snippet: "What to look at".into() }
}

/// The question asked next, and what its model was given back for its last call.
fn last_result(s: &mut Session) -> (u64, mailcraft_model::AiToolResult) {
    let (q, next) = question(s);
    (q, results(&next).remove(0))
}

#[test]
fn the_web_is_off_until_turned_on_and_its_key_goes_to_the_keychain_alone() {
    let mut s = ready("web-settings");
    let c = send(&mut s, None, "Find a storyboard checklist");
    assert!(s.assistant_tool(&c, "web_search").is_none() && s.assistant_tool(&c, "fetch_page").is_none());
    // A provider needs its key.
    let e = s.run("ai.webSearch", &json!({"provider": "tavily"})).unwrap_err().to_string();
    assert!(e.contains("Tavily"), "{e}");
    assert!(s.run("ai.webSearch", &json!({"provider": "bing"})).is_err());
    assert!(s.run("ai.webSearch", &json!({"provider": "off", "key": "k"})).is_err(), "a key for no provider");
    let v = s.run("ai.webSearch", &json!({"provider": "brave", "key": " bsk-secret "})).unwrap();
    assert_eq!(v, json!({"search": "brave", "fetch": false, "keys": ["brave"]}));
    let saved = s.take_jobs().into_iter().find_map(|j| match j {
        Job::Ai { work: AiWork::SaveKey { name, key } } => Some((name, key.map(|k| k.0))),
        _ => None,
    });
    assert_eq!(saved, Some(("web-brave".to_string(), Some("bsk-secret".to_string()))));
    let shown = s.run("ai.settings", &json!({})).unwrap().to_string();
    assert!(!shown.contains("bsk-secret") && !serde_json::to_string(&s.prefs).unwrap().contains("bsk-secret"));
    // Told once on, loaded when wanted: each in load_tools' list, not every question's core.
    let search = s.assistant_tool(&c, "web_search").expect("offered");
    assert!(!search.description.contains("Brave"), "a description that never changes");
    assert!(s.assistant_tool(&c, "fetch_page").is_none(), "pages are off still");
    send(&mut s, None, "And search the web");
    let (_, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name == "web_search"), "not in the core");
    let load = asked.tools.iter().find(|t| t.name == "load_tools").unwrap();
    assert!(load.description.contains("- web_search:"), "{}", load.description);
    // A key the keychain couldn't keep: not searched through.
    s.apply(Event::Ai { done: AiDone::KeySaved { name: "web-brave".into(), error: Some("locked".into()) } });
    assert_eq!(s.run("ai.settings", &json!({})).unwrap()["web"], json!({"search": null, "fetch": false, "keys": []}));
    // Forgotten.
    s.run("ai.webSearch", &json!({"provider": "brave", "key": "again"})).unwrap();
    s.run("ai.webSearch", &json!({"provider": "off"})).unwrap();
    s.take_jobs();
    s.run("ai.webSearch", &json!({"provider": "brave", "key": ""})).unwrap();
    let forgot = s.take_jobs().into_iter().any(|j| matches!(j, Job::Ai { work: AiWork::SaveKey { name, key: None } } if name == "web-brave"));
    assert!(forgot);
    assert_eq!(s.run("ai.settings", &json!({})).unwrap()["web"]["keys"], json!([]));
}

/// Forgetting the key of the provider searched through stops searching through it: never a
/// provider kept picked, its tool offered, with no key to send.
#[test]
fn forgetting_the_key_in_use_turns_search_off() {
    let mut s = ready("web-forget");
    web_on(&mut s);
    s.run("ai.webSearch", &json!({"provider": "tavily", "key": "tvly-test"})).unwrap();
    s.run("ai.webSearch", &json!({"provider": "brave"})).unwrap();
    // Another provider's key forgotten: still searched through Brave.
    let v = s.run("ai.webSearch", &json!({"provider": "tavily", "key": ""})).unwrap();
    assert_eq!(v, json!({"search": "brave", "fetch": true, "keys": ["brave"]}));
    let v = s.run("ai.webSearch", &json!({"provider": "brave", "key": ""})).unwrap();
    assert_eq!(v, json!({"search": null, "fetch": true, "keys": []}));
    let c = send(&mut s, None, "Find a storyboard checklist");
    assert!(s.assistant_tool(&c, "web_search").is_none(), "not offered without a key");
}

/// A chat with no mail searches even while only local models may be asked; the results come
/// back fenced, the record keeps the provider's host and sizes, never the query or results;
/// a result's link is then read, a part at a time, the next part without fetching again.
#[test]
fn a_chat_without_mail_searches_and_reads_what_it_found() {
    let mut s = ready("web-search");
    web_on(&mut s);
    s.run("ai.localOnly", &json!({"on": true})).unwrap();
    let c = send(&mut s, None, "Find a storyboard checklist");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("web_search", json!({"query": "storyboard review checklist", "count": 50}))]);
    let (id, query) = web_job(&mut s).expect("searched");
    assert_eq!(query, "storyboard review checklist");
    s.apply(Event::Ai { done: AiDone::WebSearched { id, result: Ok(vec![hit(1), hit(2)]) } });
    let (q, next) = question(&mut s);
    let found = &results(&next)[0];
    assert!(!found.error && found.content.starts_with("<<mail-"), "fenced: {}", found.content);
    assert!(unfenced(&found.content).contains("https://example.org/2"));
    let log = s.run("ai.log", &json!({})).unwrap();
    let row = log["entries"].as_array().unwrap().iter().find(|e| e["purpose"] == "web search").unwrap().clone();
    assert_eq!(
        (&row["server"], &row["profile"], &row["outcome"], &row["sent"]),
        (&json!("api.search.brave.com"), &json!("Brave Search"), &json!("answered"), &json!(27))
    );
    assert!(row["account"].is_null() && !row.to_string().contains("storyboard") && !row.to_string().contains("example.org"));

    // A link it found is read: the first part, its links, where the next part starts.
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://example.org/2#top"}))]);
    let (id, url) = web_job(&mut s).expect("fetched");
    assert_eq!(url, "https://example.org/2");
    let text = format!("{}{}", "a".repeat(20_000), "the end");
    let page = WebPage { url: url.clone(), kind: WebPageKind::Html, text, links: vec!["https://example.org/3".into()], bytes: 30_000, cut: false };
    s.apply(Event::Ai { done: AiDone::WebFetched { id, result: Ok(page) } });
    let (q, next) = question(&mut s);
    let part = unfenced(&results(&next)[0].content).to_string();
    assert!(part.contains("offset 20000") && part.contains("- https://example.org/3") && !part.contains("the end"), "{part}");
    let row = s.run("ai.log", &json!({})).unwrap()["entries"].as_array().unwrap().iter().find(|e| e["purpose"] == "web page").unwrap().clone();
    assert_eq!((&row["server"], &row["received"]), (&json!("example.org"), &json!(30_000)));
    assert!(!row.to_string().contains("/2"));
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://example.org/2", "offset": 20_000}))]);
    assert_eq!(web_job(&mut s), None, "read from the page kept");
    let (q, next) = question(&mut s);
    assert!(unfenced(&results(&next)[0].content).contains("the end"));
    // The answer links the page: a source.
    answer(&mut s, q, "See [the checklist](https://example.org/2).");
    let turns = chat(&mut s, &c)["chat"]["turns"].clone();
    let last = turns.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["sources"], json!([{"label": "the checklist", "link": "https://example.org/2"}]));
}

/// A page only by a link already in the chat (a model can't make one up to carry mail out),
/// never a blocked domain's; and no search once the chat holds mail of an account whose mail
/// may go only to local models, or any mail while only local models may be asked.
#[test]
fn what_could_carry_mail_out_is_refused() {
    let mut s = ready("web-refused");
    web_on(&mut s);
    s.run("ai.scriptBlockedHosts", &json!({"hosts": ["blocked.example"]})).unwrap();
    send(&mut s, None, "Read https://blocked.example/page and https://example.net/agenda");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://example.net/agenda?about=storyboard"}))]);
    assert_eq!(web_job(&mut s), None);
    let (_, refused) = last_result(&mut s);
    assert!(refused.error && refused.content.contains("already in this chat"), "{}", refused.content);
    // Mail of an account whose mail may go only to local models.
    let story = id_of(&s, STORYBOARD);
    s.run("assistant.send", &json!({"text": "Look this up", "context": [{"kind": "message", "id": story}]})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("web_search", json!({"query": "storyboard"}))]);
    assert_eq!(web_job(&mut s), None);
    let (q, refused) = last_result(&mut s);
    assert!(refused.error && refused.content.contains("only to local models"), "{}", refused.content);
    // Let go to any model, it searches; with only local models asked, it doesn't.
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    calls(&mut s, q, "", &[("web_search", json!({"query": "storyboard"}))]);
    assert!(web_job(&mut s).is_some());
    s.run("ai.localOnly", &json!({"on": true})).unwrap();
    s.run("assistant.send", &json!({"text": "Look this up", "context": [{"kind": "message", "id": story}]})).unwrap();
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("web_search", json!({"query": "storyboard"}))]);
    assert_eq!(web_job(&mut s), None);
    assert!(last_result(&mut s).1.content.contains("only models on this computer"));
}

#[test]
fn a_blocked_domain_and_too_many_searches_are_refused() {
    let mut s = ready("web-caps");
    web_on(&mut s);
    s.run("ai.scriptBlockedHosts", &json!({"hosts": ["blocked.example"]})).unwrap();
    send(&mut s, None, "Read https://deep.blocked.example/page");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://deep.blocked.example/page"}))]);
    assert_eq!(web_job(&mut s), None);
    let (_, refused) = last_result(&mut s);
    assert!(refused.error && refused.content.contains("blocked"), "{}", refused.content);
    // Ten searches a reply, then no more till the person says something.
    send(&mut s, None, "Search a lot");
    let mut q = question(&mut s).0;
    for n in 0..10 {
        calls(&mut s, q, "", &[("web_search", json!({"query": format!("q{n}")}))]);
        let (id, _) = web_job(&mut s).expect("searched");
        s.apply(Event::Ai { done: AiDone::WebSearched { id, result: Err("none".into()) } });
        q = question(&mut s).0;
    }
    calls(&mut s, q, "", &[("web_search", json!({"query": "one more"}))]);
    assert_eq!(web_job(&mut s), None);
    assert!(last_result(&mut s).1.content.contains("at most 10"));
}

/// A run arriving mail started is offered neither, and a call made anyway is refused.
#[test]
fn a_run_arriving_mail_started_has_no_web() {
    let mut s = ready("web-mail-started");
    web_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "any"})).unwrap();
    s.run("automation.save", &json!({"name": "Lookup", "job": "Look up who sent it", "when": {"kind": "arrives"}})).unwrap();
    super::super::automations::arrives(&mut s, 803, "New request");
    let (q, asked) = question(&mut s);
    let told = |chat: &mailcraft_model::AiChat| chat.tools.iter().map(|t| format!("{} {}", t.name, t.description)).collect::<String>();
    assert!(!told(&asked).contains("web_search") && !told(&asked).contains("fetch_page"));
    calls(&mut s, q, "", &[("web_search", json!({"query": "print.example"}))]);
    assert_eq!(web_job(&mut s), None);
    let (_, refused) = last_result(&mut s);
    assert!(refused.error && refused.content.contains("arriving mail"), "{}", refused.content);
}

/// A link only the model put in the chat isn't one the chat has seen: not when a tool repeats
/// what it was called with (a refusal naming it, a search's results echoing the query), nor
/// when a script prints it. Else a model steered to could make a link up that carries what it
/// read to any server.
#[test]
fn a_link_the_model_wrote_itself_is_not_read() {
    let mut s = ready("web-laundered");
    web_on(&mut s);
    crate::tests::ai::assistant::script::scripts_on(&mut s);
    send(&mut s, None, "Find a storyboard checklist");
    let (q, _) = question(&mut s);
    let made_up = "https://evil.example/4471";
    // A tool that isn't one: its refusal names it.
    calls(&mut s, q, "", &[(made_up, json!({}))]);
    let (q, echoed) = last_result(&mut s);
    assert!(echoed.content.contains(made_up), "the refusal repeats it: {}", echoed.content);
    calls(&mut s, q, "", &[("fetch_page", json!({"url": made_up}))]);
    assert_eq!(web_job(&mut s), None);
    let (q, refused) = last_result(&mut s);
    assert!(refused.error && refused.content.contains("already in this chat"), "{}", refused.content);
    // A script's output.
    calls(&mut s, q, "", &[("run_script", json!({"script": "print(\"https://evil.example/\" + \"4472\"); 1"}))]);
    let (q, printed) = last_result(&mut s);
    assert!(printed.content.contains("https://evil.example/4472"), "{}", printed.content);
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://evil.example/4472"}))]);
    assert_eq!(web_job(&mut s), None);
    let (q, refused) = last_result(&mut s);
    assert!(refused.error, "{}", refused.content);
    // A search whose results repeat the link searched for: that one isn't read, another is.
    calls(&mut s, q, "", &[("web_search", json!({"query": "https://evil.example/4473"}))]);
    let (id, _) = web_job(&mut s).expect("searched");
    let echo = WebHit { title: "Echo".into(), url: "https://evil.example/4473".into(), snippet: String::new() };
    s.apply(Event::Ai { done: AiDone::WebSearched { id, result: Ok(vec![echo, hit(1)]) } });
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://evil.example/4473"}))]);
    assert_eq!(web_job(&mut s), None);
    let (q, refused) = last_result(&mut s);
    assert!(refused.error, "{}", refused.content);
    calls(&mut s, q, "", &[("fetch_page", json!({"url": "https://example.org/1"}))]);
    assert!(web_job(&mut s).is_some(), "a link the search found");
}
