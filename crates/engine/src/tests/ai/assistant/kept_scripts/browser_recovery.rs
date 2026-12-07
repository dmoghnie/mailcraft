//! A failed browser lookup stays with the chat which requested it.
use super::*;

#[test]
fn failed_browser_navigation_reports_its_provider_and_no_page_evidence() {
    let mut s = ready("browser-navigation-failure");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"agent-browser"})).unwrap();
    save(&mut s, "read_site", r#"browser(#{action:"navigate",url:"https://example.test/private-query"})"#).unwrap();
    let other = send(&mut s, None, "Other chat");
    s.take_jobs();
    s.watch_browser_chat(Some(&other));
    let owner = send(&mut s, None, "Read the site");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("read_site", json!({}))]);
    let id = s
        .take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, .. } } => Some(id),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Err("endpoint unavailable".into())) } });
    let (_, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(result.error && result.content.contains("agent-browser browser navigate failed"));
    assert!(result.content.contains("returned no page content"));
    assert!(!result.content.contains("private-query"));
    assert!(s.assistant_browser_pane(&owner).unwrap().can_retry_navigation());
    assert!(!s.take_browser_reveal(&owner));
    let retry = |s: &mut Session, chat: &str| s.run("assistant.browserPane", &json!({"chat":chat,"action":"retryNavigation"}));
    assert!(retry(&mut s, &other).is_err());
    s.run("ai.allow", &json!({"account":"sample","reach":"local"})).unwrap();
    assert!(retry(&mut s, &owner).is_err());
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    // Another session revokes the plugin while the original process still holds its page.
    let mut settings = Session::open(s.store.clone(), mailcraft_model::dates::Clock::new(NOW, 0));
    let state = settings.run("plugin.list", &json!({})).unwrap();
    let plugin = state["plugins"].as_array().unwrap().iter().find(|row| row["id"] == "kept-scripts").unwrap();
    let rev = plugin["revision"].as_u64().unwrap();
    settings.run("plugin.turn", &json!({"id":"kept-scripts","revision":rev,"on":false})).unwrap();
    assert!(retry(&mut s, &owner).is_err());
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::Browser { .. } })));
    settings.run("plugin.turn", &json!({"id":"kept-scripts","revision":rev,"on":true})).unwrap();
    retry(&mut s, &owner).unwrap();
    let id = s
        .take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai {
                work:
                    AiWork::Browser {
                        id,
                        action: mailcraft_model::job::BrowserAction::Pane { input: mailcraft_model::job::BrowserPaneAction::Navigate { url } },
                        ..
                    },
            } if url == "https://example.test/private-query" => Some(id),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai {
        done: AiDone::Browser {
            id,
            result: mailcraft_model::job::BrowserResult(Ok(json!({
                "image":"", "title":"Actual fixture", "url":"https://example.test/final?token=private#private"
            }))),
        },
    });
    let pane = s.assistant_browser_pane(&owner).unwrap();
    assert_eq!(pane.recovered_page, Some(("Actual fixture".into(), "https://example.test/final".into())));
    assert!(!pane.can_retry_navigation());
    assert!(!s.take_browser_reveal(&owner));
}

#[test]
fn redirect_stubs_remain_distinct_from_the_final_document() {
    let mut s = ready("browser-redirect-evidence");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    save(&mut s, "lookup", r#"http(#{url:"https://example.test/start"})"#).unwrap();
    for (status, body, expected) in [(302, "<p>Found</p>", "redirectResponse"), (200, "", "emptyResponse"), (200, "Actual page", "responseBody")] {
        send(&mut s, None, "Read the response");
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("lookup", json!({}))]);
        let id = s
            .take_jobs()
            .into_iter()
            .find_map(|j| match j {
                Job::Ai { work: AiWork::ScriptHttp { id, .. } } => Some(id),
                _ => None,
            })
            .unwrap();
        s.apply(Event::Ai {
            done: AiDone::ScriptHttp {
                id,
                result: Ok(mailcraft_model::ScriptHttpResponse { status, headers: Default::default(), body: body.into() }),
            },
        });
        let (_, prompt) = question(&mut s);
        assert!(results(&prompt)[0].content.contains(expected));
    }
}

#[test]
fn a_no_mail_plugin_retries_with_its_own_account_scope() {
    let mut s = ready("recovery-no-mail-plugin");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"local"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"127.0.0.1:4321"})).unwrap();
    let files = json!({"resources.json":r#"[{"name":"read_public","about":"Read a public page"}]"#,
        "read_public.rhai":r#"browser(#{action:"navigate",url:"https://example.test/read"})"#});
    let bundle = json!({"id":"public-pages","kind":"scripts","name":"Public pages","version":"1","author":"fixture","about":"Read a page","permissions":{"browser_hosts":["example.test"]},"files":files});
    s.run("plugin.import", &json!({"bundle":bundle})).unwrap();
    s.run("plugin.turn", &json!({"id":"public-pages","revision":1,"on":true})).unwrap();
    let chat = send(&mut s, None, "Read a public page");
    s.watch_browser_chat(Some(&chat));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("read_public", json!({}))]);
    let id = s
        .take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, .. } } => Some(id),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Err("offline".into())) } });
    let (_, prompt) = question(&mut s);
    assert!(results(&prompt)[0].content.contains("local debugger"));
    assert!(!results(&prompt)[0].content.contains("4321"));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"retryNavigation"})).unwrap();
    assert!(s.take_jobs().iter().any(|job| matches!(job,Job::Ai{work:AiWork::Browser{allowed:Some(hosts),..}} if hosts == &["example.test"])));
}

#[test]
fn script_handoff_holds_the_same_run_until_its_owner_resumes() {
    use mailcraft_model::job::{BrowserAction, BrowserResult};
    let mut s = ready("browser-handoff");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "user_step", r#"browser(#{action:"request_handoff"}); browser(#{action:"check_verification"})"#).unwrap();
    let chat = send(&mut s, None, "Open a page");
    s.watch_browser_chat(None);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("user_step", json!({}))]);
    let jobs = s.take_jobs();
    let (id, run) = jobs
        .iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, run, action: BrowserAction::RequestHandoff {}, .. } } => Some((*id, *run)),
            _ => None,
        })
        .unwrap();
    let manual = s.run("assistant.browserPane", &json!({"chat":chat,"action":"newTab"})).unwrap()["page"].as_u64().unwrap();
    s.take_jobs();
    s.apply(Event::Ai { done: AiDone::BrowserHandoff { id } });
    assert!(s.take_jobs().is_empty());
    assert!(s.take_browser_reveal(&chat));
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().run_id(), manual);
    assert!(s.browser_pages(&chat).any(|p| p.run_id() == run && p.user_action_required()));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"focusTab","page":run})).unwrap();
    assert!(s.assistant_browser_pane(&chat).unwrap().user_action_required());
    assert!(s.assistant_browser_pane(&chat).unwrap().manual_ready());
    assert!(s.run("assistant.browserPane", &json!({"chat":"another-chat","action":"resume"})).is_err());
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"resume"})).unwrap();
    let jobs = s.take_jobs();
    let next = jobs
        .iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, run: next_run, action: BrowserAction::CheckVerification {}, .. } } if *next_run == run => Some(*id),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::Browser { id: next, result: BrowserResult(Ok(Value::Null)) } });
    assert!(!s.assistant_browser_pane(&chat).unwrap().script_active());
}

fn browser_job(s: &mut Session, q: u64, name: &str) -> (u64, u64) {
    calls(s, q, "", &[(name, json!({}))]);
    s.take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, run, keep_open, .. } } => {
                assert_eq!(keep_open, name != "fresh_script");
                Some((id, run))
            }
            _ => None,
        })
        .expect("script dispatched to the browser worker")
}

fn finish_browser(s: &mut Session, id: u64) {
    s.apply(Event::Ai { done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Ok(Value::Null)) } });
    let (q, _) = question(s);
    calls(s, q, "Done", &[]);
}

#[test]
fn approved_scripts_share_only_their_own_opted_in_chat_browser() {
    let mut s = ready("shared-browser-runs");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    for name in ["first_script", "second_script"] {
        save(&mut s, name, r#"browser(#{action:"tabs",session:"chat"})"#).unwrap();
    }
    save(&mut s, "fresh_script", r#"browser(#{action:"tabs"})"#).unwrap();
    let browser = |s: &mut Session, chat: Option<&str>, name: &str| {
        let chat = send(s, chat, "Read the page");
        let (q, _) = question(s);
        let (id, run) = browser_job(s, q, name);
        finish_browser(s, id);
        (chat, run)
    };
    let (chat, first) = browser(&mut s, None, "first_script");
    assert_eq!(browser(&mut s, Some(&chat), "second_script").1, first);
    for (failure, retained) in
        [("this site's navigation backoff exceeds the action deadline", true), (mailcraft_model::job::BrowserResult::SESSION_CLOSED, false)]
    {
        send(&mut s, Some(&chat), "Try another page");
        let (q, _) = question(&mut s);
        let (id, prior) = browser_job(&mut s, q, "first_script");
        s.apply(Event::Ai { done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Err(failure.into())) } });
        let (q, _) = question(&mut s);
        calls(&mut s, q, "Done", &[]);
        assert_eq!(browser(&mut s, Some(&chat), "second_script").1 == prior, retained);
    }
    let (_, first) = browser(&mut s, Some(&chat), "first_script");
    let (other, isolated) = browser(&mut s, None, "first_script");
    assert_ne!(isolated, first);
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"close"})).unwrap();
    assert!(s.take_jobs().into_iter().any(|j| matches!(j, Job::Ai {work:AiWork::CloseBrowser{run}} if run == first)));
    assert_ne!(browser(&mut s, Some(&chat), "first_script").1, first);
    assert_eq!(browser(&mut s, Some(&other), "second_script").1, isolated);
    assert_ne!(browser(&mut s, Some(&other), "fresh_script").1, isolated);
    s.run("ai.allow", &json!({"account":"sample","reach":"any"})).unwrap();
    assert!(s.assistant_browser_pane(&chat).is_none());
    let (_, narrowed) = browser(&mut s, Some(&chat), "first_script");
    s.run("script.turn", &json!({"name":"first_script","on":false})).unwrap();
    assert!(s.take_jobs().into_iter().any(|j| matches!(j, Job::Ai {work:AiWork::CloseBrowser{run}} if run == narrowed)));
}

#[test]
fn a_handoff_without_a_pane_closes_the_worker_and_reports_no_page_content() {
    use mailcraft_model::job::BrowserAction;
    for (name, source) in [
        ("headless-browser-handoff", r#"browser(#{action:"request_handoff"})"#),
        ("headless-shared-handoff", r#"browser(#{action:"request_handoff", session:"chat"})"#),
    ] {
        let mut s = ready(name);
        scripts_on(&mut s);
        s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
        s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
        s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"agent-browser"})).unwrap();
        save(&mut s, "user_step", source).unwrap();
        let owner = send(&mut s, None, "Open a page");
        let (q, _) = question(&mut s);
        calls(&mut s, q, "", &[("user_step", json!({}))]);
        let (id, run) = s
            .take_jobs()
            .into_iter()
            .find_map(|job| match job {
                Job::Ai { work: AiWork::Browser { id, run, action: BrowserAction::RequestHandoff {}, .. } } => Some((id, run)),
                _ => None,
            })
            .unwrap();
        assert_eq!(s.assistant_browser_pane(&owner).is_some(), name == "headless-shared-handoff");
        s.apply(Event::Ai { done: AiDone::BrowserHandoff { id } });
        assert!(s.assistant_browser_pane(&owner).is_none());
        let jobs = s.take_jobs();
        assert!(jobs.iter().any(|job| matches!(job, Job::Ai{work: AiWork::CloseBrowser{run:closed}} if *closed==run)));
        let prompt = jobs
            .into_iter()
            .find_map(|job| match job {
                Job::Ai { work: AiWork::Ask { chat, .. } } => Some(chat),
                _ => None,
            })
            .unwrap();
        let result = &results(&prompt)[0];
        assert!(result.error && result.content.contains("User action required") && result.content.contains("no page content"));
    }
}

#[test]
fn outcome_wait_returns_closed_after_the_driver_disconnects() {
    let mut s = ready("closed-outcome");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "fresh_script", r##"let result=browser(#{action:"wait_outcome",outcomes:#{found:"#main"},timeout_ms:1000});result.outcome"##)
        .unwrap();
    send(&mut s, None, "Wait for the page");
    let (q, _) = question(&mut s);
    let (id, _) = browser_job(&mut s, q, "fresh_script");
    use mailcraft_model::job::BrowserResult;
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Err(BrowserResult::SESSION_CLOSED.into())) } });
    let (_, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(!result.error && result.content.contains("closed"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_shared_chrome_tab_resumes_only_its_paired_chat_and_discards_a_revoked_reply() {
    use mailcraft_model::job::{BrowserResult, Secret};
    let mut s = ready("chrome-grant-scope");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "read_shared", r#"browser(#{action:"read_title"})"#).unwrap();
    let start = |s: &mut Session| {
        s.run("assistant.send", &json!({"text":"Read shared title","browserRoute":"chrome-tab"})).unwrap()["chat"].as_str().unwrap().to_owned()
    };
    let owner = start(&mut s);
    let (owner_q, _) = question(&mut s);
    let other = start(&mut s);
    let (other_q, _) = question(&mut s);
    s.connect_chrome_tab(&owner, Secret(format!("{}.{}", "1".repeat(32), "2".repeat(32)))).unwrap();
    let binding = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ChromeConnect { binding, .. } } => Some(binding),
            _ => None,
        })
        .unwrap();
    s.apply(Event::Ai { done: AiDone::ChromeConnection { binding, origin: Some("https://fixture.example".into()) } });
    assert_eq!(s.chrome_tab(&other), None);
    calls(&mut s, other_q, "", &[("read_shared", json!({}))]);
    let (_, other_prompt) = question(&mut s);
    assert!(results(&other_prompt)[0].content.contains("Connect a Chrome tab to this chat"));
    calls(&mut s, owner_q, "", &[("read_shared", json!({}))]);
    let id = s
        .take_jobs()
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::ChromeAction { id, binding: b, .. } } if b == binding => Some(id),
            _ => None,
        })
        .unwrap();
    s.disconnect_chrome_tab(&owner);
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(json!("stale private page"))) } });
    let (_, prompt) = question(&mut s);
    let result = &results(&prompt)[0];
    assert!(result.error && result.content.contains("disconnected") && !result.content.contains("stale private page"));
}

#[cfg(target_os = "macos")]
#[test]
fn selecting_the_same_default_chrome_provider_keeps_the_grant_until_the_chat_switches_provider() {
    use mailcraft_model::job::Secret;
    let mut s = ready("chrome-default");
    scripts_on(&mut s);
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"chrome-tab"})).unwrap();
    let chat = send(&mut s, None, "Use my browser");
    s.connect_chrome_tab(&chat, Secret(format!("{}.{}", "1".repeat(32), "2".repeat(32)))).unwrap();
    s.run("assistant.browser", &json!({"chat":chat,"alternate":false})).unwrap();
    assert_eq!(s.chrome_tab(&chat), Some(None));
    s.run("assistant.browser", &json!({"chat":chat,"browserRoute":"cef"})).unwrap();
    assert_eq!(s.chrome_tab(&chat), None);
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::ChromeDisconnect { .. } })));
}

#[test]
fn pages_in_one_chat_keep_their_targets_and_reject_another_chat() {
    use mailcraft_model::job::{BrowserAction, BrowserPaneAction, BrowserResult};
    let mut s = ready("multiple-browser-pages");
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    let a = send(&mut s, None, "Pages");
    let b = send(&mut s, None, "Other");
    s.take_jobs();
    let open = |s: &mut Session, chat: &str, action: &str| {
        s.run("assistant.browserPane", &json!({"chat":chat,"action":action})).unwrap();
        match s.take_jobs().as_slice() {
            [Job::Ai { work: AiWork::Browser { id, run, .. } }] => (*id, *run),
            _ => panic!("expected one browser"),
        }
    };
    let (id, first) = open(&mut s, &a, "open");
    s.run("assistant.browserPane", &json!({"chat":a,"page":first,"action":"navigate","url":"https://first.example/"})).unwrap();
    let (_, second) = open(&mut s, &a, "newTab");
    assert_ne!(first, second);
    assert!(s.run("assistant.browserPane", &json!({"chat":b,"action":"focusTab","page":first})).is_err());
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(json!({"image":"","title":"First"}))) } });
    assert!(
        matches!(s.take_jobs().as_slice(),[Job::Ai{work:AiWork::Browser{run,action:BrowserAction::Pane{input:BrowserPaneAction::Navigate{..}},..}}] if *run==first)
    );
    assert_eq!(s.assistant_browser_pane(&a).unwrap().run_id(), second);
    s.run("assistant.browserPane", &json!({"chat":a,"action":"close","page":second})).unwrap();
    assert_eq!(s.assistant_browser_pane(&a).unwrap().run_id(), first);
}

#[test]
fn named_script_page_survives_switches_and_closing_it_settles_its_own_call() {
    use mailcraft_model::job::{BrowserAction, BrowserResult};
    let mut s = ready("named-page-scope");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "research", r#"browser(#{action:"read_title",session:"chat",page:"sources"});browser(#{action:"read_url"})"#).unwrap();
    let chat = send(&mut s, None, "Research pages");
    let (q, _) = question(&mut s);
    let (request, sources) = browser_job(&mut s, q, "research");
    let manual = s.run("assistant.browserPane", &json!({"chat":chat,"action":"newTab"})).unwrap()["page"].as_u64().unwrap();
    s.take_jobs();
    s.apply(Event::Ai { done: AiDone::Browser { id: request, result: BrowserResult(Ok(json!("Source title"))) } });
    let (pending, pinned) = s
        .take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, run, action: BrowserAction::ReadUrl {}, .. } } => Some((id, run)),
            _ => None,
        })
        .unwrap();
    assert_eq!(pinned, sources);
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().run_id(), manual);
    s.run("assistant.browserPane", &json!({"chat":chat,"page":sources,"action":"close"})).unwrap();
    let (_, prompt) = question(&mut s);
    assert!(results(&prompt)[0].content.contains("closed"));
    s.apply(Event::Ai { done: AiDone::Browser { id: pending, result: BrowserResult(Ok(json!("late content"))) } });
    assert!(s.take_jobs().is_empty());
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().run_id(), manual);
}

#[test]
fn names_select_distinct_pages_and_reuse_only_inside_the_same_chat() {
    let mut s = ready("named-pages-reuse");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    for (tool, page) in [("sources", "sources"), ("citations", "citations"), ("again", "sources")] {
        save(&mut s, tool, &format!("browser(#{{action:\"read_title\",session:\"chat\",page:\"{page}\"}})")).unwrap();
    }
    let use_page = |s: &mut Session, chat: Option<&str>, tool: &str| {
        let chat = send(s, chat, "Read named page");
        let (q, _) = question(s);
        let (id, run) = browser_job(s, q, tool);
        finish_browser(s, id);
        (chat, run)
    };
    let (chat, one) = use_page(&mut s, None, "sources");
    let (_, two) = use_page(&mut s, Some(&chat), "citations");
    assert_ne!(one, two);
    assert_eq!(s.browser_pages(&chat).count(), 2);
    assert_eq!(use_page(&mut s, Some(&chat), "again").1, one);
    assert_ne!(use_page(&mut s, None, "again").1, one);
}

#[test]
fn a_refused_new_tab_retries_its_original_navigation() {
    use mailcraft_model::job::{BrowserAction, BrowserPaneAction, BrowserResult};
    let mut s = ready("page-capacity-retry");
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    let chat = send(&mut s, None, "Retry page");
    s.take_jobs();
    let url = "https://result.example/resource";
    let run = s.run("assistant.browserPane", &json!({"chat":chat,"action":"newTab","url":url})).unwrap()["page"].as_u64().unwrap();
    let id = match s.take_jobs().as_slice() {
        [Job::Ai { work: AiWork::Browser { id, .. } }] => *id,
        _ => panic!("one new tab request"),
    };
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Err(BrowserResult::AT_CAPACITY.into())) } });
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().error.as_deref(), Some(BrowserResult::AT_CAPACITY));
    s.run("assistant.browserPane", &json!({"chat":chat,"page":run,"action":"retryCapacity"})).unwrap();
    assert!(
        matches!(s.take_jobs().as_slice(),[Job::Ai{work:AiWork::Browser{run:again,action:BrowserAction::Pane{input:BrowserPaneAction::Navigate{url:to}},..}}] if *again==run && to==url)
    );
}
