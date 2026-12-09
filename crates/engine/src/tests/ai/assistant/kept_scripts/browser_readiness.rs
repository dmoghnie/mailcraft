//! Whether each local browser is ready: checked when a browser picker opens, through the
//! network layer, one check at a time, its findings kept for the pickers to show.
use super::*;
use mailcraft_model::job::{BrowserReadiness, BrowserTarget};

/// The browser check the session queued, by its id and the browsers it looks at.
fn queued(s: &mut Session) -> Option<(u64, Vec<BrowserTarget>)> {
    s.take_jobs().into_iter().find_map(|job| match job {
        Job::Ai { work: AiWork::CheckBrowsers { id, targets } } => Some((id, targets)),
        _ => None,
    })
}

#[test]
fn a_browser_check_goes_to_the_network_once_and_keeps_what_it_found() {
    let mut s = ready("browser-readiness");
    assert_eq!(s.browser_readiness(&BrowserTarget::Cef), None, "nothing is known before a check");
    let said = s.run("assistant.checkBrowsers", &json!({})).unwrap();
    assert_eq!(said["checking"], true);
    let (id, targets) = queued(&mut s).expect("a check is asked of the network layer");
    assert_eq!(targets, [BrowserTarget::Cef, BrowserTarget::AgentBrowser]);
    assert!(s.checking_browsers());
    // Opened again while it runs, no second check goes out.
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    assert_eq!(queued(&mut s), None);

    // An answer to a check no longer waited for is let go.
    s.apply(Event::Ai { done: AiDone::BrowsersChecked { id: id + 100, states: vec![(BrowserTarget::Cef, BrowserReadiness::Ready)] } });
    assert!(s.checking_browsers());
    assert_eq!(s.browser_readiness(&BrowserTarget::Cef), None);

    let states = vec![(BrowserTarget::Cef, BrowserReadiness::Ready), (BrowserTarget::AgentBrowser, BrowserReadiness::NotInstalled)];
    s.apply(Event::Ai { done: AiDone::BrowsersChecked { id, states } });
    assert!(!s.checking_browsers());
    assert_eq!(s.browser_readiness(&BrowserTarget::Cef), Some(BrowserReadiness::Ready));
    assert_eq!(s.browser_readiness(&BrowserTarget::AgentBrowser), Some(BrowserReadiness::NotInstalled));
    assert_eq!(s.browser_readiness(&BrowserTarget::ChromeTab), None, "a Chrome tab isn't a local browser");

    // A debugging endpoint set in AI settings is checked too; the last findings stay meanwhile.
    s.run("ai.scriptBrowser", &json!({"on": true, "endpoint": "127.0.0.1:9222"})).unwrap();
    let said = s.run("assistant.checkBrowsers", &json!({})).unwrap();
    assert_eq!(said["browsers"][1], json!({"browser": "agent-browser", "state": "notInstalled"}));
    let (id, targets) = queued(&mut s).expect("a new check once the last one came");
    let endpoint = BrowserTarget::Endpoint("127.0.0.1:9222".parse().unwrap());
    assert!(targets.contains(&endpoint) && targets.contains(&BrowserTarget::Cef), "{targets:?}");
    s.apply(Event::Ai { done: AiDone::BrowsersChecked { id, states: vec![(endpoint.clone(), BrowserReadiness::NotAnswering)] } });
    assert_eq!(s.browser_readiness(&endpoint), Some(BrowserReadiness::NotAnswering));
}

#[test]
fn a_browser_check_never_answered_is_given_up_on_and_another_can_go() {
    let mut s = ready("browser-readiness-lost");
    s.clock.now = 1_000_000;
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    let (lost, _) = queued(&mut s).expect("a check");
    s.clock.now += 5;
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    assert!(s.checking_browsers() && queued(&mut s).is_none(), "still waited for a while");

    // Past the network layer's own limit and then some, "Checking…" ends and a new check goes.
    s.clock.now += i64::try_from(mailcraft_model::job::BROWSER_CHECK_SECONDS).unwrap() + 5;
    assert!(!s.checking_browsers(), "no longer waited for");
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    let (next, _) = queued(&mut s).expect("a new check once the lost one is given up on");
    assert_ne!(next, lost);
    assert!(s.checking_browsers());
    // The lost one's answer, coming late, is let go.
    s.apply(Event::Ai { done: AiDone::BrowsersChecked { id: lost, states: vec![(BrowserTarget::Cef, BrowserReadiness::Ready)] } });
    assert_eq!(s.browser_readiness(&BrowserTarget::Cef), None);

    // A clock set back can't hold it up either.
    s.clock.now -= 3600;
    assert!(!s.checking_browsers());
}

#[test]
fn a_browser_saved_in_ai_settings_is_checked_again_even_while_a_check_runs() {
    let mut s = ready("browser-readiness-changed");
    assert!(!s.browsers_changed_since_checked(), "nothing to compare before a check");
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    let (first, _) = queued(&mut s).expect("a check");
    assert!(!s.browsers_changed_since_checked());

    // An endpoint saved while that check runs: it's checked, and the first one's answer let go.
    s.run("ai.scriptBrowser", &json!({"on": true, "endpoint": "127.0.0.1:9222"})).unwrap();
    assert!(s.browsers_changed_since_checked());
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    let (second, targets) = queued(&mut s).expect("the new browsers checked");
    let endpoint = BrowserTarget::Endpoint("127.0.0.1:9222".parse().unwrap());
    assert!(targets.contains(&endpoint), "{targets:?}");
    assert!(!s.browsers_changed_since_checked());
    s.run("assistant.checkBrowsers", &json!({})).unwrap();
    assert_eq!(queued(&mut s), None, "the same browsers aren't asked twice at once");
    s.apply(Event::Ai { done: AiDone::BrowsersChecked { id: first, states: vec![(BrowserTarget::Cef, BrowserReadiness::Ready)] } });
    assert_eq!(s.browser_readiness(&BrowserTarget::Cef), None);
    s.apply(Event::Ai { done: AiDone::BrowsersChecked { id: second, states: vec![(endpoint.clone(), BrowserReadiness::NotAnswering)] } });
    assert_eq!(s.browser_readiness(&endpoint), Some(BrowserReadiness::NotAnswering));
}
