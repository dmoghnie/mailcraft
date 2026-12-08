//! A page's internals: the steps its script took, and its requests and console while the
//! panel is open, kept in memory for the page alone and never given to the model.
use super::*;
use crate::browser_internals::{Capture, StepOutcome, StepTarget, StepWait};
use mailcraft_model::job::{BrowserAction, BrowserPaneAction, BrowserResult};

/// The browser job the session queued last for `want`, by its id.
fn queued(s: &mut Session, want: impl Fn(&BrowserAction) -> bool) -> u64 {
    s.take_jobs()
        .into_iter()
        .find_map(|job| match job {
            Job::Ai { work: AiWork::Browser { id, action, .. } } if want(&action) => Some(id),
            _ => None,
        })
        .expect("a browser job")
}

fn reply(s: &mut Session, id: u64, result: Result<Value, String>) {
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(result) } });
}

#[test]
fn a_scripts_steps_and_the_watched_page_stay_with_the_page() {
    let mut s = ready("browser-internals");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true})).unwrap();
    let code = r#"browser(#{action:"navigate",url:"https://proofs.example/list?token=private"});
browser(#{action:"click_role",role:"button",name:"Approve proof"});
1"#;
    save(&mut s, "check_proof", code).unwrap();
    let chat = send(&mut s, None, "Check the proof");
    s.watch_browser_chat(Some(&chat));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("check_proof", json!({}))]);
    let navigate = queued(&mut s, |a| a.name() == "navigate");
    let pane = s.assistant_browser_pane(&chat).expect("the script's page shows in its chat");
    let step = pane.internals().current().unwrap();
    assert_eq!((step.index, step.kind, &step.script), (1, "navigate", &"check_proof".to_owned()));
    assert_eq!(step.target, StepTarget::Address("proofs.example/list".into()));

    // Open the panel: the page's requests and console are watched from now on.
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect","on":true})).unwrap();
    let inspect = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Inspect { on: true } }));
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().internals().capture(), Capture::Starting);
    // Asked again while it starts, nothing more goes to the browser.
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect","on":true})).unwrap();
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::Browser { .. } })));
    let watched = json!({"image":"/9j/","url":"https://proofs.example/list","title":"Proofs","inspect":{"on":true,
        "network":[{"seq":1,"method":"GET","host":"proofs.example","path":"/list","status":200,"size":512},
                   {"seq":2,"method":"GET","host":"tracker.example","path":"/t","failed":true,"blocked":true}],
        "console":[{"level":"error","text":"console-secret from the page"}]}});
    reply(&mut s, inspect, Ok(watched));
    let pane = s.assistant_browser_pane(&chat).unwrap();
    assert_eq!(pane.internals().capture(), Capture::On);
    assert!(pane.frame.as_ref().unwrap().get("inspect").is_none(), "the frame keeps none of it");
    assert_eq!(pane.internals().network().len(), 2);
    assert!(pane.internals().network().any(|e| e.host == "tracker.example" && e.blocked));
    assert_eq!(pane.internals().console().next().unwrap().text, "console-secret from the page");
    assert_eq!(pane.secure(), Some(true));

    // The script's steps go on: the click waits for its button, then fails after 3 seconds.
    reply(&mut s, navigate, Ok(json!(false)));
    let click = queued(&mut s, |a| a.name() == "click_role");
    let step = s.assistant_browser_pane(&chat).unwrap().internals().current().unwrap().clone();
    assert_eq!((step.index, step.wait), (2, Some(StepWait::Clickable)));
    assert_eq!(step.target, StepTarget::Role { role: "button".into(), name: "Approve proof".into() });
    assert!(step.until > s.clock.now);
    s.clock.now += 3;
    reply(&mut s, click, Err("missing element".into()));
    let pane = s.assistant_browser_pane(&chat).unwrap();
    let steps: Vec<_> = pane.internals().steps().map(|s| (s.kind, s.outcome.clone(), s.took)).collect();
    assert_eq!(steps, [("navigate", StepOutcome::Done, Some(0)), ("click_role", StepOutcome::Failed("missing element".into()), Some(3))]);
    // The model hears the script's outcome, never what the page's console said.
    let (_, prompt) = question(&mut s);
    assert!(!format!("{prompt:?}").contains("console-secret"));

    // Closing the panel stops the watching and forgets what was watched.
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect","on":false})).unwrap();
    queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Inspect { on: false } }));
    let pane = s.assistant_browser_pane(&chat).unwrap();
    assert_eq!((pane.internals().capture(), pane.internals().network().len(), pane.internals().console().len()), (Capture::Off, 0, 0));
    assert_eq!(pane.internals().steps().len(), 2, "the steps stay with the page");

    // Revoke ends the script's pages.
    let run = pane.run_id();
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"revoke"})).unwrap();
    assert!(s.assistant_browser_pane(&chat).is_none());
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::CloseBrowser { run: r } } if *r == run)));
    assert!(s.run("assistant.browserPane", &json!({"chat":chat,"action":"revoke"})).is_err());
}

#[test]
fn a_page_without_a_script_cannot_be_revoked_and_says_when_the_browser_gives_nothing() {
    let mut s = ready("browser-internals-manual");
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"agent-browser"})).unwrap();
    let chat = send(&mut s, None, "Browse");
    s.watch_browser_chat(Some(&chat));
    s.take_jobs();
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"open"})).unwrap();
    let open = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Open }));
    // The panel asks while the page is still opening: the request waits its turn.
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect","on":true})).unwrap();
    assert!(s.take_jobs().is_empty());
    reply(&mut s, open, Ok(json!({"image":"/9j/","url":"about:blank","title":""})));
    let inspect = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Inspect { on: true } }));
    reply(&mut s, inspect, Ok(json!({"image":"/9j/","url":"http://plain.example/","title":"Plain"})));
    let pane = s.assistant_browser_pane(&chat).unwrap();
    assert_eq!(pane.internals().capture(), Capture::Unavailable);
    assert_eq!(pane.secure(), Some(false));
    assert!(s.run("assistant.browserPane", &json!({"chat":chat,"action":"revoke"})).is_err());
    assert!(s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect"})).is_err());
}

/// A kept script that keeps its page for the chat and takes two steps on it.
const KEPT_PAGE: &str = r#"browser(#{action:"navigate",url:"https://proofs.example/list",session:"chat"});
browser(#{action:"click_role",role:"button",name:"Approve proof"});
1"#;

fn kept_page_session(name: &str) -> Session {
    let mut s = ready(name);
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account":"sample","reach":"off"})).unwrap();
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"cef"})).unwrap();
    save(&mut s, "check_proof", KEPT_PAGE).unwrap();
    s
}

/// Say `text` in `chat` (none: a new one), the model calls check_proof, and its navigation is
/// answered: the chat, and the id of the click it then waits on.
fn check_proof(s: &mut Session, chat: Option<&str>, text: &str) -> (String, u64) {
    let chat = send(s, chat, text);
    let (q, _) = question(s);
    calls(s, q, "", &[("check_proof", json!({}))]);
    let navigate = queued(s, |a| a.name() == "navigate");
    reply(s, navigate, Ok(json!(false)));
    (chat, queued(s, |a| a.name() == "click_role"))
}

#[test]
fn revoke_ends_the_scripts_browsing_in_its_own_chat_alone() {
    let mut s = kept_page_session("browser-revoke-one-chat");
    let (a, _) = check_proof(&mut s, None, "Check the proof here");
    let (b, click_b) = check_proof(&mut s, None, "And check it there");
    let run_a = s.assistant_browser_pane(&a).unwrap().run_id();
    let run_b = s.assistant_browser_pane(&b).unwrap().run_id();
    assert_ne!(run_a, run_b);

    s.run("assistant.browserPane", &json!({"chat":a,"action":"revoke"})).unwrap();
    let jobs = s.take_jobs();
    let closed: Vec<u64> = jobs
        .iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::CloseBrowser { run } } => Some(*run),
            _ => None,
        })
        .collect();
    assert!(closed.contains(&run_a) && !closed.contains(&run_b), "{closed:?}");
    assert!(s.assistant_browser_pane(&a).is_none());
    // Only chat A's run heard its page close: chat B's script still waits on its click.
    let asked: Vec<u64> = jobs
        .iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Ask { id, .. } } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 1);
    calls(&mut s, asked[0], "The page was closed", &[]);
    assert_eq!(s.assistant_browser_pane(&b).map(|p| p.run_id()), Some(run_b));
    let step = s.assistant_browser_pane(&b).unwrap().internals().current().unwrap().clone();
    assert_eq!((step.kind, step.outcome), ("click_role", StepOutcome::Running));
    reply(&mut s, click_b, Ok(Value::Null));
    let (q, prompt) = question(&mut s);
    assert!(!format!("{prompt:?}").contains("closed"), "chat B's script finished");
    calls(&mut s, q, "Done", &[]);

    // The script may no longer browse in chat A, kept with the chat; in chat B it still may.
    send(&mut s, Some(&a), "Check it once more");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("check_proof", json!({}))]);
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::Browser { .. } })));
    let refused = jobs
        .into_iter()
        .find_map(|j| match j {
            Job::Ai { work: AiWork::Ask { chat, .. } } => Some(chat),
            _ => None,
        })
        .unwrap();
    let said = super::super::script::results(&refused);
    assert!(said.iter().any(|r| r.content.contains("revoked this script's browser access in this chat")), "{said:?}");
    assert_eq!(chat(&mut s, &a)["chat"]["browserRevoked"], json!(["check_proof"]));
    check_proof(&mut s, Some(&b), "Check it again");
    assert_eq!(s.assistant_browser_pane(&b).unwrap().run_id(), run_b, "chat B's page is used again");
}

#[test]
fn a_later_run_on_a_page_kept_for_the_chat_numbers_its_own_steps() {
    let mut s = kept_page_session("browser-steps-per-run");
    let (chat, click) = check_proof(&mut s, None, "Check the proof");
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().internals().current().unwrap().index, 2);
    reply(&mut s, click, Ok(Value::Null));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Done", &[]);
    let run = s.assistant_browser_pane(&chat).unwrap().run_id();

    let chat = send(&mut s, Some(&chat), "Check the next proof");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("check_proof", json!({}))]);
    queued(&mut s, |a| a.name() == "navigate");
    let pane = s.assistant_browser_pane(&chat).unwrap();
    assert_eq!(pane.run_id(), run, "the second run uses the page kept for the chat");
    assert_eq!(pane.internals().steps().len(), 3, "the first run's steps stay with the page");
    let step = pane.internals().current().unwrap();
    assert_eq!((step.index, step.kind), (1, "navigate"), "the second run's first step is its step 1");
}

#[test]
fn the_panels_switch_waits_behind_an_action_that_fails_and_is_never_dropped() {
    let mut s = ready("browser-internals-queued-switch");
    s.run("ai.scriptWeb", &json!({"on":true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on":true,"endpoint":"agent-browser"})).unwrap();
    let chat = send(&mut s, None, "Browse");
    s.watch_browser_chat(Some(&chat));
    s.take_jobs();
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"open"})).unwrap();
    let open = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Open }));
    reply(&mut s, open, Ok(json!({"image":"/9j/","url":"about:blank","title":""})));

    // The panel opens while an address that doesn't resolve is on its way: it fails.
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"navigate","url":"https://nowhere.example/"})).unwrap();
    let navigate = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Navigate { .. } }));
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect","on":true})).unwrap();
    assert!(s.take_jobs().is_empty());
    reply(&mut s, navigate, Err("net::ERR_NAME_NOT_RESOLVED".into()));
    let inspect = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Inspect { on: true } }));
    reply(&mut s, inspect, Ok(json!({"image":"/9j/","url":"about:blank","title":"","inspect":{"on":true}})));
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().internals().capture(), Capture::On);

    // Closed behind a full queue and an action that fails, Chromium is still told to stop.
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"reload"})).unwrap();
    let reload = queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Reload }));
    while s.run("assistant.browserPane", &json!({"chat":chat,"action":"reload"})).is_ok() {}
    s.run("assistant.browserPane", &json!({"chat":chat,"action":"inspect","on":false})).unwrap();
    reply(&mut s, reload, Err("net::ERR_CONNECTION_RESET".into()));
    queued(&mut s, |a| matches!(a, BrowserAction::Pane { input: BrowserPaneAction::Inspect { on: false } }));
    assert_eq!(s.assistant_browser_pane(&chat).unwrap().internals().capture(), Capture::Off);
}
