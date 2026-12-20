//! A script's page handle: the page it named stays its own while the person moves between tabs,
//! and a shared Chrome tab, which is one tab only, takes no page name.
use super::*;
use mailcraft_model::job::{BrowserAction, BrowserResult};

/// The browser request a script queued: its id, the page it targets and what it asks.
fn browser_request(s: &mut Session) -> (u64, u64, BrowserAction) {
    s.take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, run, action, .. } } => Some((id, run, action)),
            _ => None,
        })
        .expect("the script queued a browser request")
}

#[test]
fn focusing_a_manual_tab_while_a_step_is_pending_keeps_the_next_step_on_the_script_page() {
    let mut s = ready("named-page-focus-pending");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "research", r#"browser(#{action:"read_title",session:"chat",page:"sources"});browser(#{action:"read_url"})"#).unwrap();
    let chat = send(&mut s, None, "Research pages");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("research", json!({}))]);
    let (request, sources, action) = browser_request(&mut s);
    assert_eq!(action, BrowserAction::ReadTitle {});
    // While the step is pending the person opens a tab of their own, looks back at the
    // script's page, and settles on their own tab.
    let manual = s.run("assistant.browserPane", &json!({"chat":chat,"action":"newTab"})).unwrap()["page"].as_u64().unwrap();
    assert_ne!(manual, sources);
    s.take_jobs();
    for page in [sources, manual] {
        s.run("assistant.browserPane", &json!({"chat":chat,"action":"focusTab","page":page})).unwrap();
        assert_eq!(s.assistant_browser_pane(&chat).unwrap().run_id(), page);
    }
    s.apply(Event::Ai { done: AiDone::Browser { id: request, result: BrowserResult(Ok(json!("Source title"))) } });
    let (next, run, action) = browser_request(&mut s);
    assert_eq!((run, action), (sources, BrowserAction::ReadUrl {}));
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().run_id(), manual);
    s.apply(Event::Ai { done: AiDone::Browser { id: next, result: BrowserResult(Ok(json!("https://sources.example/"))) } });
    let (_, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(!result.error && result.content.contains("https://sources.example/"), "{}", result.content);
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().run_id(), manual);
}

#[cfg(target_os = "macos")]
#[test]
fn a_named_page_on_a_shared_chrome_tab_says_the_grant_controls_only_its_selected_tab() {
    use mailcraft_model::job::Secret;
    let mut s = ready("chrome-named-page");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "read_named", r#"browser(#{action:"read_title", page:"x"})"#).unwrap();
    let chat =
        s.run("assistant.send", &json!({"text":"Read the named page","browserRoute":"chrome-tab"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (q, _) = question(&mut s);
    s.connect_chrome_tab(&chat, Secret(format!("{}.{}", "1".repeat(32), "2".repeat(32)))).unwrap();
    let binding = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ChromeConnect { binding, .. } } => Some(binding),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::ChromeConnection { binding, origin: Some("https://fixture.example".into()) } });
    calls(&mut s, q, "", &[("read_named", json!({}))]);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::ChromeAction { .. } | AiWork::Browser { .. } })));
    let prompt = jobs
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Ask { chat, .. } } => Some(chat),
            _ => None,
        })
        .unwrap();
    let result = &results(&prompt)[0];
    assert!(result.content.contains("A Chrome grant can control only its selected tab."), "{}", result.content);
}

/// A script `run_script` runs that asks for the browser is told to call the kept script by its
/// name as a tool: told only that a kept script may, a model took it for a setting that was off.
#[test]
fn a_browser_request_from_run_script_says_to_call_the_kept_script_as_a_tool() {
    let mut s = ready("run-script-browser");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    send(&mut s, None, "Read the page title");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("run_script", json!({"script": r#"browser(#{action:"read_title"})"#, "what": "Read the title"}))]);
    let (_, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(result.error && result.content.contains("Call the kept script by its name as a tool"), "{}", result.content);
}

/// A chat on a shared Chrome tab is told the site it's connected to, and a kept script's move
/// to another site is refused as one before it reaches Chrome (which refuses it, and whose new
/// page would end the share).
#[cfg(target_os = "macos")]
#[test]
fn a_shared_chrome_tab_is_told_by_its_site_and_another_site_is_refused() {
    use mailcraft_model::job::Secret;
    let mut s = ready("chrome-other-site");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "elsewhere", r#"browser(#{action:"navigate", url:"https://postscan.example/"})"#).unwrap();
    let chat =
        s.run("assistant.send", &json!({"text":"Go to the other site","browserRoute":"chrome-tab"})).unwrap()["chat"].as_str().unwrap().to_owned();
    let (q, first) = question(&mut s);
    assert!(first.system.contains("No tab is connected yet"), "{}", first.system);
    s.connect_chrome_tab(&chat, Secret(format!("{}.{}", "1".repeat(32), "2".repeat(32)))).unwrap();
    let binding = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ChromeConnect { binding, .. } } => Some(binding),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::ChromeConnection { binding, origin: Some("https://app.postscan.example".into()) } });
    calls(&mut s, q, "", &[("elsewhere", json!({}))]);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::ChromeAction { .. } })), "not sent to Chrome");
    let prompt = jobs
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Ask { chat, .. } } => Some(chat),
            _ => None,
        })
        .unwrap();
    assert!(prompt.system.contains("It is connected to https://app.postscan.example."), "{}", prompt.system);
    let result = &results(&prompt)[0];
    assert!(result.content.contains("navigates only on its own site"), "{}", result.content);
}
