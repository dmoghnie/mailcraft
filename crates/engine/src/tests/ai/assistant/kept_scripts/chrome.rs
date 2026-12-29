//! MailCraft's AI using the person's Chrome through the extension (`tools/chrome.rs`): its own
//! tools, told at once in a chat holding a connection; each site asked once, on a card, then used
//! unasked until the connection ends or moves; blocked sites, a skill that only reads and a chat
//! holding mail kept from local-only accounts never reach it; a kept script on approved sites
//! only. Chrome is a fake here: its answers are given as events.
#![cfg(target_os = "macos")]

use super::*;
use mailcraft_model::job::{BrowserResult, ChromeOp};

/// Chrome as the browser of every chat, with the internet for scripts on.
pub(super) fn chrome_on(s: &mut Session) {
    s.run("ai.scriptWeb", &json!({"on": true})).unwrap();
    s.run("ai.scriptBrowser", &json!({"on": true, "endpoint": "chrome-tab"})).unwrap();
}

/// Chrome asks to connect, as its extension's Connect was chosen (request `request`).
pub(super) fn chrome_asks(s: &mut Session, request: u64) {
    s.apply(Event::Ai { done: AiDone::ChromeAsked { request, profile: "Chrome".into() } });
}

/// The binding allowed for Chrome's request `request` (looked at in place: a question queued
/// stays for the test to read).
pub(super) fn accepted(s: &Session, request: u64) -> Option<u64> {
    s.jobs.iter().find_map(|j| match j {
        Job::Ai { work: AiWork::ChromeAccept { request: r, binding, .. } } if *r == request => Some(*binding),
        _ => None,
    })
}

/// Chrome connected to chat `chat`, as the person allowed its request there: the connection's
/// binding.
pub(super) fn connect(s: &mut Session, chat: &str) -> u64 {
    chrome_asks(s, 1);
    s.allow_chrome(chat).unwrap();
    let binding = accepted(s, 1).unwrap();
    s.apply(Event::Ai { done: AiDone::ChromeConnection { binding, connected: true } });
    binding
}

/// The operations sent to Chrome since last looked, each with its action's id.
pub(super) fn sent(s: &mut Session) -> Vec<(u64, ChromeOp)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::ChromeAction { id, op, .. } } => Some((id, op)),
            _ => None,
        })
        .collect()
}

/// Whether nothing was sent to Chrome since jobs were last taken.
pub(super) fn nothing_sent(s: &Session) -> bool {
    !s.jobs.iter().any(|j| matches!(j, Job::Ai { work: AiWork::ChromeAction { .. } }))
}

/// Chrome answers action `id` with `value`.
pub(super) fn chrome_answers(s: &mut Session, id: u64, value: Value) {
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Ok(value)) } });
}

/// The approval card chat `chat` shows for its latest call to `tool`: its call's id, and the run.
pub(super) fn card(s: &mut Session, chat: &str, tool: &str) -> (String, Value) {
    let v = s.run("assistant.chat", &json!({"chat": chat})).unwrap();
    let run = v["chat"]["runs"].as_array().unwrap().iter().rev().find(|r| r["tool"] == tool).unwrap().clone();
    (run["call"].as_str().unwrap().to_string(), run)
}

/// The person approves chat `chat`'s card for its latest call to `tool`.
pub(super) fn approve(s: &mut Session, chat: &str, tool: &str) {
    let (call, _) = card(s, chat, tool);
    s.run("assistant.decide", &json!({"chat": chat, "call": call, "approve": true})).unwrap();
}

/// Two tabs: 12 on the shop's site, in front, and 15 on the bank's.
pub(super) fn two_tabs() -> Value {
    json!([
        {"tab": 12, "host": "shop.example", "title": "Your cart", "active": true},
        {"tab": 15, "host": "bank.example", "title": "Private balance", "active": false},
    ])
}

/// A chat on Chrome, connected, its model asking: the chat, the binding and the question.
pub(super) fn connected_chat(s: &mut Session, text: &str) -> (String, u64, u64) {
    let chat = send(s, None, text);
    let binding = connect(s, &chat);
    let (q, _) = question(s);
    (chat, binding, q)
}

/// The chat lists the tabs: Chrome's answer given, the model asked again.
pub(super) fn listed(s: &mut Session, q: u64) -> (u64, AiChat) {
    calls(s, q, "", &[("chrome_tabs", json!({}))]);
    let (id, op) = sent(s).pop().unwrap();
    assert_eq!(op, ChromeOp::ListTabs {}, "a listing reaches no site, so it isn't asked");
    chrome_answers(s, id, two_tabs());
    question(s)
}

#[test]
fn a_chat_connected_to_chrome_is_told_its_tools_at_once_and_titles_wait_for_the_site() {
    let mut s = ready("chrome-told");
    chrome_on(&mut s);
    let chat = send(&mut s, None, "What's in my cart?");
    let (q, first) = question(&mut s);
    assert!(first.system.contains("isn't connected") && !first.tools.iter().any(|t| t.name.starts_with("chrome_")), "{}", first.system);
    calls(&mut s, q, "Connect Chrome first.", &[]);
    connect(&mut s, &chat);
    send(&mut s, Some(&chat), "Done");
    let (q, asked) = question(&mut s);
    let names: Vec<&str> = asked.tools.iter().map(|t| t.name.as_str()).collect();
    for tool in ["chrome_tabs", "chrome_open", "chrome_read", "chrome_click", "chrome_navigate"] {
        assert!(names.contains(&tool), "{tool} told at once, not loaded: {names:?}");
    }
    assert!(asked.system.contains("connected their Chrome to this chat"), "{}", asked.system);
    let (_, asked) = listed(&mut s, q);
    let said = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(said.contains("tab 12 (in front), shop.example") && said.contains("tab 15, bank.example"), "{said}");
    assert!(!said.contains("Private balance") && !said.contains("Your cart"), "no title before its site is approved: {said}");
}

#[test]
fn a_site_is_asked_once_then_used_unasked_until_chrome_moves_to_another_chat() {
    let mut s = ready("chrome-sites");
    chrome_on(&mut s);
    let (chat, _, q) = connected_chat(&mut s, "Read my cart");
    let (q, _) = listed(&mut s, q);
    calls(&mut s, q, "", &[("chrome_read", json!({"tab": 12, "selector": "main"}))]);
    assert!(sent(&mut s).is_empty(), "nothing reaches Chrome before the person approves the site");
    let (call, run) = card(&mut s, &chat, "chrome_read");
    assert_eq!(run["state"], "proposed");
    assert!(run["what"].as_str().unwrap().contains("shop.example"), "{run}");
    // A site holds for this connection alone: never an Always allow rule.
    assert!(s.run("assistant.decide", &json!({"chat": chat, "call": call, "approve": true, "always": true})).is_err());
    approve(&mut s, &chat, "chrome_read");
    let (id, op) = sent(&mut s).pop().unwrap();
    assert_eq!(op, ChromeOp::ReadText { tab: 12, host: "shop.example".into(), selector: "main".into() });
    assert_eq!(s.chrome_share(&chat).unwrap().sites, ["shop.example"]);
    chrome_answers(&mut s, id, json!("Two storyboard pads"));
    let (q, asked) = question(&mut s);
    let result = &asked.turns.last().unwrap().results[0];
    assert!(
        !result.error && result.content.starts_with("<<mail-") && unfenced(&result.content) == "Two storyboard pads",
        "fenced as data: {}",
        result.content
    );
    calls(&mut s, q, "", &[("chrome_click", json!({"selector": "button.checkout"}))]);
    let (_, op) = sent(&mut s).pop().expect("an approved site is used unasked");
    assert_eq!(
        op,
        ChromeOp::Click { tab: 12, host: "shop.example".into(), target: mailcraft_model::job::ChromeTarget::selector("button.checkout") },
        "the tab used last"
    );
    // Moved: the other chat holds it, with no site approved, and this one no longer.
    let other = send(&mut s, None, "Use Chrome here");
    s.run("assistant.moveChrome", &json!({"chat": other, "from": chat})).unwrap();
    assert!(s.chrome_share(&chat).is_none());
    assert_eq!(s.chrome_share(&other).unwrap().sites, Vec::<String>::new());
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::Ai { work: AiWork::ChromeLabel { .. } })), "Chrome names the chat now holding it");
}

#[test]
fn blocked_sites_and_chats_holding_local_only_mail_never_reach_chrome() {
    let mut s = ready("chrome-refused");
    s.run("ai.scriptBlockedHosts", &json!({"hosts": ["blocked.example"]})).unwrap();
    chrome_on(&mut s);
    let (_, _, q) = connected_chat(&mut s, "Open the blocked site");
    calls(&mut s, q, "", &[("chrome_open", json!({"url": "https://www.blocked.example/"}))]);
    assert!(nothing_sent(&s));
    let (q, asked) = question(&mut s);
    let result = &asked.turns.last().unwrap().results[0];
    assert!(result.error && result.content.contains("blocked"), "{}", result.content);
    // Mail of an account let go only to local models, read in the chat: Chrome isn't used in it.
    calls(&mut s, q, "", &[("find_messages", json!({"query": "storyboard"}))]);
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("chrome_tabs", json!({}))]);
    assert!(nothing_sent(&s));
    let (_, asked) = question(&mut s);
    let result = &asked.turns.last().unwrap().results[0];
    assert!(result.error && result.content.contains("local models"), "{}", result.content);
}

/// Owner decision 5: a chat under a skill that can't use the browser (the shipped Catch up only
/// reads) isn't told Chrome is there, and isn't given its tools, though Chrome is connected.
#[test]
fn a_skill_that_only_reads_is_neither_told_of_chrome_nor_given_its_tools() {
    let mut s = ready("chrome-skill");
    chrome_on(&mut s);
    s.run("skill.list", &json!({})).unwrap();
    let chat = s.run("assistant.send", &json!({"skill": "Catch up", "text": "What came in?"})).unwrap()["chat"].as_str().unwrap().to_string();
    connect(&mut s, &chat);
    let (q, asked) = question(&mut s);
    assert!(!asked.system.contains("Chrome"), "{}", asked.system);
    assert!(!asked.tools.iter().any(|t| t.name.starts_with("chrome_")));
    calls(&mut s, q, "", &[("chrome_tabs", json!({}))]);
    assert!(nothing_sent(&s), "named anyway, it isn't made");
}

#[test]
fn a_kept_script_uses_chrome_only_on_sites_approved_in_its_chat_and_stop_keeps_the_connection() {
    let mut s = ready("chrome-script");
    scripts_on(&mut s);
    // A kept script reaching the web reads no account let go to local models only.
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    chrome_on(&mut s);
    save(&mut s, "cart_title", r#"browser(#{action:"read_title", tab: 12})"#).unwrap();
    let (chat, _, q) = connected_chat(&mut s, "Read the cart's title");
    let (q, _) = listed(&mut s, q);
    calls(&mut s, q, "", &[("cart_title", json!({}))]);
    assert!(nothing_sent(&s));
    let (q, asked) = question(&mut s);
    assert!(results(&asked)[0].content.contains("only on sites the person approved"), "{}", results(&asked)[0].content);
    calls(&mut s, q, "", &[("chrome_read", json!({"tab": 12, "what": "title"}))]);
    approve(&mut s, &chat, "chrome_read");
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, json!("Your cart"));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("cart_title", json!({}))]);
    let (_, op) = sent(&mut s).pop().expect("approved: the script's action reaches Chrome");
    assert_eq!(op, ChromeOp::ReadTitle { tab: 12, host: "shop.example".into() });
    s.run("assistant.stop", &json!({"chat": chat})).unwrap();
    assert_eq!(s.chrome_share(&chat).unwrap().sites, ["shop.example"], "stopping a reply leaves Chrome connected");
}

#[test]
fn chrome_answers_only_the_chat_holding_it_and_an_answer_after_it_disconnects_is_let_go() {
    let mut s = ready("chrome-scope");
    scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    chrome_on(&mut s);
    save(&mut s, "cart_title", r#"browser(#{action:"read_title", tab: 12})"#).unwrap();
    let (owner, _, q) = connected_chat(&mut s, "Read the cart's title");
    let other = send(&mut s, None, "Read it here");
    let (other_q, _) = question(&mut s);
    calls(&mut s, other_q, "", &[("chrome_tabs", json!({})), ("cart_title", json!({}))]);
    assert!(nothing_sent(&s), "another chat can't use this chat's Chrome");
    let (_, asked) = question(&mut s);
    assert!(
        results(&asked).iter().all(|r| r.error && r.content.to_lowercase().contains("connect")),
        "{:?}",
        results(&asked).iter().map(|r| r.content.clone()).collect::<Vec<_>>()
    );
    let (q, _) = listed(&mut s, q);
    calls(&mut s, q, "", &[("chrome_read", json!({"tab": 12, "what": "title"}))]);
    approve(&mut s, &owner, "chrome_read");
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, json!("Your cart"));
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("chrome_read", json!({"what": "text"})), ("cart_title", json!({}))]);
    let ids: Vec<u64> = s
        .jobs
        .iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::ChromeAction { id, .. } } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 2, "the chat's read, and the script's");
    s.take_jobs();
    s.disconnect_chrome(&owner);
    for id in ids {
        chrome_answers(&mut s, id, json!("stale private page"));
    }
    let (_, asked) = question(&mut s);
    let said = results(&asked);
    assert!(said.iter().all(|r| r.error && r.content.contains("disconnected") && !r.content.contains("stale")), "{said:?}");
    assert!(s.chrome_share(&owner).is_none() && s.chrome_share(&other).is_none());
}

/// Chrome's Connect asks in the chat on Chrome (and in Activity): allowed there, the connection
/// is the chat's and its tools are offered; asked again, it's the newer request the chat takes.
#[test]
fn chrome_asking_is_allowed_in_a_chat_on_chrome_the_newest_request_taken() {
    let mut s = ready("chrome-asks");
    chrome_on(&mut s);
    let chat = send(&mut s, None, "Use my Chrome");
    let (q, _) = question(&mut s);
    calls(&mut s, q, "Connect Chrome first.", &[]);
    assert!(s.allow_chrome(&chat).is_err(), "nothing asks yet");
    chrome_asks(&mut s, 4);
    assert_eq!(s.chrome_asking(), Some("Chrome"));
    assert!(s.notices.last().is_some_and(|n| n.text.contains("Chrome wants to connect")), "said in Activity");
    assert!(s.chrome_may_allow(&chat));
    chrome_asks(&mut s, 5);
    s.allow_chrome(&chat).unwrap();
    assert_eq!(accepted(&s, 4), None, "the request replaced isn't the one taken");
    let binding = accepted(&s, 5).expect("the newest request taken");
    assert_eq!(s.chrome_asking(), None, "answered");
    assert!(!s.chrome_may_allow(&chat), "it holds Chrome now");
    assert_eq!(s.chrome_share(&chat).map(|c| c.connected), Some(false), "until Chrome hears so");
    s.apply(Event::Ai { done: AiDone::ChromeConnection { binding, connected: true } });
    send(&mut s, Some(&chat), "Connected");
    let (_, asked) = question(&mut s);
    assert!(asked.tools.iter().any(|t| t.name == "chrome_tabs"), "Chrome's tools offered");
}

/// Denied, or ended in Chrome or by time, the request is gone and can't be allowed.
#[test]
fn chrome_asking_denied_or_ended_is_gone() {
    let mut s = ready("chrome-denied");
    chrome_on(&mut s);
    let chat = send(&mut s, None, "Use my Chrome");
    s.take_jobs();
    chrome_asks(&mut s, 7);
    s.deny_chrome();
    let refused = s.take_jobs().into_iter().any(|j| matches!(j, Job::Ai { work: AiWork::ChromeRefuse { request: 7 } }));
    assert!(refused, "Chrome is told");
    assert_eq!(s.chrome_asking(), None);
    assert!(s.allow_chrome(&chat).is_err());
    chrome_asks(&mut s, 8);
    s.apply(Event::Ai { done: AiDone::ChromeAskEnded { request: 7 } });
    assert_eq!(s.chrome_asking(), Some("Chrome"), "an older request's end leaves the newer");
    s.apply(Event::Ai { done: AiDone::ChromeAskEnded { request: 8 } });
    assert_eq!(s.chrome_asking(), None, "two minutes unanswered, or withdrawn in Chrome");
    assert!(s.allow_chrome(&chat).is_err());
    assert!(s.chrome_share(&chat).is_none());
}

/// A run arriving mail started, or a chat whose browser isn't Chrome, never takes Chrome.
#[test]
fn a_mail_started_chat_never_takes_chromes_request() {
    let mut s = ready("chrome-by-mail");
    chrome_on(&mut s);
    let by_mail = s.assistant_begin("A reply came", &[], "l1", "sample", true).unwrap();
    chrome_asks(&mut s, 2);
    assert!(!s.chrome_may_allow(&by_mail));
    assert!(s.allow_chrome(&by_mail).is_err());
    let other = send(&mut s, None, "Elsewhere");
    s.run("assistant.browser", &json!({"chat": other, "browserRoute": "cef"})).unwrap();
    assert!(!s.chrome_may_allow(&other) && s.allow_chrome(&other).is_err(), "its browser isn't Chrome");
    assert_eq!(s.chrome_asking(), Some("Chrome"), "still waiting for a chat that may take it");
    assert_eq!(accepted(&s, 2), None);
}

/// A tab opened on a site where the chat already knew of one says which, and to go on there
/// (fork issue 239: a model opened a tab for each page of one task); on a site it knew no tab
/// of, nothing more is said. The tools say it too: a new tab is for when no open one will do.
/// One Chrome didn't answer for in time may have opened: the tabs are listed, and the page isn't
/// opened again blind.
#[test]
fn a_tab_opened_where_one_is_already_says_to_go_on_there() {
    let mut s = ready("chrome-tabs-beside");
    chrome_on(&mut s);
    let (chat, _, q) = connected_chat(&mut s, "Check my order");
    let (q, asked) = listed(&mut s, q);
    let told = |name: &str| asked.tools.iter().find(|t| t.name == name).map(|t| t.description.clone()).unwrap_or_default();
    assert!(told("chrome_open").contains("use chrome_navigate or chrome_click in that tab instead"), "{}", told("chrome_open"));
    assert!(told("chrome_navigate").contains("in place of opening new tabs"), "{}", told("chrome_navigate"));
    // The shop has tab 12 open: a second tab there is opened, and said to be a second.
    calls(&mut s, q, "", &[("chrome_open", json!({"url": "https://shop.example/orders"}))]);
    approve(&mut s, &chat, "chrome_open");
    let (id, op) = sent(&mut s).pop().unwrap();
    assert!(matches!(op, ChromeOp::OpenTab { .. }), "{op:?}");
    chrome_answers(&mut s, id, json!({"tab": 20, "host": "shop.example", "url": "https://shop.example/orders", "title": "Orders"}));
    let (q, asked) = question(&mut s);
    let said = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(said.contains("Tab 20 is on shop.example now") && said.contains("Tab 12 was on shop.example already when last seen"), "{said}");
    assert!(said.contains("use chrome_navigate or chrome_click there"), "{said}");
    // A site it knew no tab of: opened, with nothing to go back to.
    calls(&mut s, q, "", &[("chrome_open", json!({"url": "https://print.example/"}))]);
    approve(&mut s, &chat, "chrome_open");
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, json!({"tab": 21, "host": "print.example", "url": "https://print.example/", "title": "Print"}));
    let (q, asked) = question(&mut s);
    let said = unfenced(&asked.turns.last().unwrap().results[0].content).to_string();
    assert!(said.contains("Tab 21 is on print.example now") && !said.contains("already"), "{said}");
    // Not answered in time: it may have opened, so it isn't opened again blind.
    calls(&mut s, q, "", &[("chrome_open", json!({"url": "https://print.example/prices"}))]);
    let (id, _) = sent(&mut s).pop().expect("an approved site is used unasked");
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Err(mailcraft_model::job::CHROME_NO_ANSWER.into())) } });
    assert!(nothing_sent(&s), "never asked again: it may have been done");
    let (_, asked) = question(&mut s);
    let r = &asked.turns.last().unwrap().results[0];
    assert!(r.error && r.content.contains("list the tabs with chrome_tabs") && !r.content.contains("chrome_snapshot"), "{}", r.content);
}
