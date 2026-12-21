//! A Chrome tab's page map (`tools/chrome/page.rs`, owner decision of 21 December 2026): a map
//! reads the site, so it's approved as a read is; acting by ref, by text and role or by selector;
//! what several elements match comes back named, fenced as page data, and what none matches as
//! an error; waits; what an action changed (the map's delta, new tabs, where the tab went, its
//! address only on an approved site); never in a run arriving mail started nor on a blocked
//! site; a kept script's snapshot and clicks by ref or label; the tools' size. In live use
//! (issue #229): a stale ref found again is said, what covers an element is named with its close
//! button, and a read Chrome didn't answer in time is asked once more, a click never. Chrome is
//! a fake: its answers are given as events.
#![cfg(target_os = "macos")]

use super::chrome::{approve, card, chrome_answers, chrome_on, connected_chat, listed, nothing_sent, sent};
use super::*;
use mailcraft_model::job::{BrowserResult, CHROME_NO_ANSWER, ChromeMapMode, ChromeOp, ChromeTarget, ChromeWait};
use mailcraft_model::{AiTool, AiToolResult};

/// The result the model was given for its last call, and the next question.
fn told(s: &mut Session) -> (u64, AiToolResult) {
    let (q, asked) = question(s);
    (q, asked.turns.last().unwrap().results[0].clone())
}

/// A chat on Chrome with the tabs listed and the shop's site approved by its first map: the
/// chat and the next question.
fn mapped(s: &mut Session, name: &str) -> (String, u64) {
    chrome_on(s);
    let (chat, _, q) = connected_chat(s, name);
    let (q, _) = listed(s, q);
    calls(s, q, "", &[("chrome_snapshot", json!({"tab": 12}))]);
    assert!(nothing_sent(s), "a map reads the site: approved first");
    let (_, run) = card(s, &chat, "chrome_snapshot");
    assert!(run["what"].as_str().unwrap().contains("shop.example"), "{run}");
    approve(s, &chat, "chrome_snapshot");
    let (id, op) = sent(s).pop().unwrap();
    assert_eq!(op, ChromeOp::Snapshot { tab: 12, host: "shop.example".into(), mode: ChromeMapMode::Interactive, within: None, most: None });
    chrome_answers(
        s,
        id,
        json!({"title": "Your cart", "items": [
            {"ref": "e1", "role": "row", "name": "Storyboard pads ×2"},
            {"ref": "e2", "role": "button", "name": "Remove", "disabled": true},
            {"ref": "e3", "role": "searchbox", "name": "Search", "value": "pads"},
            {"ref": "e4", "role": "textbox", "name": "Password", "type": "password", "value_hidden": true},
            {"ref": "e5", "role": "checkbox", "name": "Gift wrap", "checked": false}],
            "more": 12, "frames_skipped": 1}),
    );
    let (q, result) = told(s);
    let map = unfenced(&result.content);
    assert!(!result.error && result.content.starts_with("<<mail-"), "fenced as page data: {}", result.content);
    for line in [
        "The page map of tab 12 (shop.example): “Your cart”.",
        "e1 row \"Storyboard pads ×2\"",
        "e2 button \"Remove\" disabled",
        "e3 searchbox \"Search\" value \"pads\"",
        "e4 textbox \"Password\" type=password (a password: its value isn't shown)",
        "e5 checkbox \"Gift wrap\" not checked",
        "… 12 more not listed",
        "1 frames from other sites",
    ] {
        assert!(map.contains(line), "{line} in\n{map}");
    }
    (chat, q)
}

#[test]
fn a_page_map_is_a_read_of_its_site_approved_first() {
    let mut s = ready("chrome-map");
    let (_, q) = mapped(&mut s, "What's in my cart?");
    calls(&mut s, q, "", &[("chrome_snapshot", json!({"mode": "text", "within": "e1", "max": 900}))]);
    let (_, op) = sent(&mut s).pop().expect("approved: sent at once");
    assert_eq!(
        op,
        ChromeOp::Snapshot {
            tab: 12,
            host: "shop.example".into(),
            mode: ChromeMapMode::Text,
            within: Some(ChromeTarget::reference("e1")),
            most: Some(500)
        }
    );
    let (_, line) = s.ai.log.iter().rev().find(|(_, e)| e.purpose == "chrome tab").unwrap();
    assert_eq!(line.server, "shop.example");
    assert!(!format!("{line:?}").contains("e1"), "never what was asked of the page: {line:?}");
}

#[test]
fn acting_by_ref_text_role_or_selector_and_what_changed_after() {
    let mut s = ready("chrome-act");
    let (chat, q) = mapped(&mut s, "Remove the pads");
    calls(&mut s, q, "", &[("chrome_click", json!({"ref": "e1"}))]);
    let (id, op) = sent(&mut s).pop().unwrap();
    assert_eq!(op, ChromeOp::Click { tab: 12, host: "shop.example".into(), target: ChromeTarget::reference("e1") });
    chrome_answers(
        &mut s,
        id,
        json!({"done": "click", "ref": "e1", "tab": 12, "host": "shop.example", "url": "https://shop.example/cart/pads", "title": "Pads",
            "tabs": [{"tab": 31, "host": "files.example"}, {"tab": 32, "host": null}], "download": true,
            "map": {"added": [{"ref": "e9", "role": "button", "name": "Undo"}], "changed": [{"ref": "e5", "role": "checkbox", "name": "Gift wrap", "checked": true}], "removed": ["e1"]}}),
    );
    let (q, result) = told(&mut s);
    let said = unfenced(&result.content);
    for line in [
        "Clicked e1.",
        "The address is now https://shop.example/cart/pads.",
        "The title is now “Pads”.",
        "New tabs opened: tab 31 (files.example), tab 32 (not one MailCraft can use).",
        "A download started in Chrome",
        "e9 button \"Undo\"",
        "e5 checkbox \"Gift wrap\" checked",
        "Gone from the page (their refs are stale now): e1.",
    ] {
        assert!(said.contains(line), "{line} in\n{said}");
    }
    calls(
        &mut s,
        q,
        "",
        &[
            ("chrome_click", json!({"text": "Remove", "role": "Button"})),
            ("chrome_type", json!({"field": "Search", "text": "storyboard"})),
            ("chrome_select", json!({"selector": "select#size", "option": "A4"})),
            ("chrome_key", json!({"key": "Enter", "ref": "@e3"})),
        ],
    );
    let mut ops = Vec::new();
    for _ in 0..4 {
        let (id, op) = sent(&mut s).pop().expect("one at a time, each after the last");
        ops.push(op);
        chrome_answers(&mut s, id, json!({"done": "x", "tab": 12, "host": "shop.example", "map": {"same": true}}));
    }
    let target = |op: &ChromeOp| match op {
        ChromeOp::Click { target, tab: 12, .. } | ChromeOp::Type { target, tab: 12, .. } | ChromeOp::Select { target, tab: 12, .. } => {
            Some(target.clone())
        }
        ChromeOp::Key { target, tab: 12, .. } => target.clone(),
        _ => None,
    };
    assert_eq!(
        ops.iter().map(target).collect::<Vec<_>>(),
        [
            Some(ChromeTarget::text("Remove", Some("button"))),
            Some(ChromeTarget::text("Search", None)),
            Some(ChromeTarget::selector("select#size")),
            Some(ChromeTarget::reference("e3")),
        ],
        "the tab acted in stays the one used, not the one it opened"
    );
    let (q, _) = question(&mut s);
    calls(&mut s, q, "", &[("chrome_snapshot", json!({"tab": 31}))]);
    assert!(nothing_sent(&s));
    let (_, run) = card(&mut s, &chat, "chrome_snapshot");
    assert!(run["what"].as_str().unwrap().contains("files.example"), "a tab it opened is known by its site: {run}");
    // A call that names an element twice, or none, isn't made.
    for (input, says) in [
        (json!({"ref": "e1", "selector": "a"}), "give one of `ref`"),
        (json!({}), "give one of `ref`"),
        (json!({"ref": "row 1"}), "a ref from chrome_snapshot"),
    ] {
        let mut t = ready("chrome-bad-target");
        let (_, q) = mapped(&mut t, "Bad");
        calls(&mut t, q, "", &[("chrome_click", input)]);
        assert!(nothing_sent(&t));
        let (_, result) = told(&mut t);
        assert!(result.error && result.content.contains(says), "{}", result.content);
    }
}

#[test]
fn several_matches_are_named_as_page_data_and_none_is_an_error() {
    let mut s = ready("chrome-several");
    let (_, q) = mapped(&mut s, "Open Zoe's mail");
    calls(&mut s, q, "", &[("chrome_click", json!({"text": "Zoe"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(
        &mut s,
        id,
        json!({"refused": "several", "count": 3, "matches": [{"ref": "e4", "role": "row", "name": "Zoe: invoice"}, {"ref": "e6", "role": "row", "name": "Zoe: notes"}]}),
    );
    let (q, result) = told(&mut s);
    assert!(!result.error && result.content.starts_with("<<mail-"), "names from the page come fenced: {}", result.content);
    let said = unfenced(&result.content);
    assert!(said.starts_with("Nothing was done: 3 elements matched.") && said.contains("e4 row \"Zoe: invoice\"\ne6 row \"Zoe: notes\""), "{said}");
    calls(&mut s, q, "", &[("chrome_click", json!({"text": "Nobody"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    s.apply(Event::Ai {
        done: AiDone::Browser { id, result: BrowserResult(Err("No element matched. Take a new page map with chrome_snapshot.".into())) },
    });
    let (_, result) = told(&mut s);
    assert!(result.error && result.content.contains("No element matched"), "{}", result.content);
}

#[test]
fn a_wait_is_for_one_thing_within_thirty_seconds() {
    let mut s = ready("chrome-wait");
    let (_, q) = mapped(&mut s, "Wait for it");
    calls(&mut s, q, "", &[("chrome_wait", json!({"gone": "PLEASE WAIT", "seconds": 90}))]);
    let (id, op) = sent(&mut s).pop().unwrap();
    assert_eq!(
        op,
        ChromeOp::Wait { tab: 12, host: "shop.example".into(), until: ChromeWait::Gone { text: "PLEASE WAIT".into() }, timeout_ms: 30_000 }
    );
    chrome_answers(&mut s, id, json!({"met": true, "waited_ms": 1200}));
    let (q, result) = told(&mut s);
    assert_eq!(unfenced(&result.content), "It came after 1.2 s.");
    calls(&mut s, q, "", &[("chrome_wait", json!({"text": "Done", "load": true}))]);
    assert!(nothing_sent(&s));
    let (q, result) = told(&mut s);
    assert!(result.error && result.content.contains("wait for one thing"), "{}", result.content);
    calls(&mut s, q, "", &[("chrome_wait", json!({"url_changes": true}))]);
    let (id, op) = sent(&mut s).pop().unwrap();
    assert!(matches!(op, ChromeOp::Wait { until: ChromeWait::UrlChanges {}, timeout_ms: 10_000, .. }), "ten seconds when not said");
    chrome_answers(&mut s, id, json!({"met": true, "waited_ms": 300, "host": "bank.example"}));
    let (_, result) = told(&mut s);
    assert!(unfenced(&result.content).contains("on bank.example now, not approved"), "{}", result.content);
}

/// An action that took the tab to another site: its address isn't said, and the next action
/// there asks the person for that site first.
#[test]
fn a_tab_an_action_took_elsewhere_needs_that_site_approved() {
    let mut s = ready("chrome-elsewhere");
    let (chat, q) = mapped(&mut s, "Pay");
    calls(&mut s, q, "", &[("chrome_click", json!({"ref": "e2"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(
        &mut s,
        id,
        json!({"done": "click", "ref": "e2", "tab": 12, "host": "pay.example", "url": "https://pay.example/private-value", "title": "Private"}),
    );
    let (q, result) = told(&mut s);
    let said = unfenced(&result.content);
    assert!(said.contains("went to pay.example, not approved") && !said.contains("private-value") && !said.contains("Private"), "{said}");
    calls(&mut s, q, "", &[("chrome_snapshot", json!({}))]);
    assert!(nothing_sent(&s), "the new site is asked first");
    let (_, run) = card(&mut s, &chat, "chrome_snapshot");
    assert!(run["what"].as_str().unwrap().contains("pay.example"), "{run}");
}

#[test]
fn never_in_a_run_arriving_mail_started_nor_on_a_blocked_site() {
    let mut s = ready("chrome-map-refused");
    s.run("ai.scriptBlockedHosts", &json!({"hosts": ["bank.example"]})).unwrap();
    chrome_on(&mut s);
    let (_, _, q) = connected_chat(&mut s, "Look at the bank");
    let (q, _) = listed(&mut s, q);
    calls(
        &mut s,
        q,
        "",
        &[
            ("chrome_snapshot", json!({"tab": 15})),
            ("chrome_click", json!({"tab": 15, "ref": "e1"})),
            ("chrome_wait", json!({"tab": 15, "load": true})),
        ],
    );
    assert!(nothing_sent(&s));
    let (_, asked) = question(&mut s);
    let said: Vec<String> = asked.turns.last().unwrap().results.iter().map(|r| r.content.clone()).collect();
    assert!(asked.turns.last().unwrap().results.iter().all(|r| r.error && r.content.contains("bank.example is blocked")), "{said:?}");
    let mut s = ready("chrome-map-by-mail");
    chrome_on(&mut s);
    let by_mail = s.assistant_begin("A reply came", &[], "l1", "sample", true).unwrap();
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name.starts_with("chrome_")), "never offered");
    calls(&mut s, q, "", &[("chrome_snapshot", json!({"tab": 12})), ("chrome_click", json!({"text": "Pay"}))]);
    assert!(nothing_sent(&s), "named anyway, nothing reaches Chrome");
    assert!(s.chrome_share(&by_mail).is_none());
}

#[test]
fn a_kept_script_takes_the_map_and_clicks_by_ref_or_label() {
    let mut s = ready("chrome-map-script");
    super::script::scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    super::save(&mut s, "map_and_click", r#"let m = browser(#{action:"snapshot", tab: 12}); browser(#{action:"click", selector: m.items[0].ref, tab: 12}); browser(#{action:"click_label", label: "Remove", tab: 12})"#).unwrap();
    let (_, q) = mapped(&mut s, "Run it");
    calls(&mut s, q, "", &[("map_and_click", json!({}))]);
    let (id, op) = sent(&mut s).pop().expect("a map of an approved site");
    assert!(matches!(op, ChromeOp::Snapshot { .. }));
    chrome_answers(&mut s, id, json!({"items": [{"ref": "e7", "role": "row", "name": "Pads"}]}));
    let (id, op) = sent(&mut s).pop().expect("then the click by its ref");
    assert_eq!(op, ChromeOp::Click { tab: 12, host: "shop.example".into(), target: ChromeTarget::reference("e7") });
    chrome_answers(&mut s, id, json!({"done": "click", "ref": "e7", "tab": 12, "host": "shop.example", "map": {"same": true}}));
    let (id, op) = sent(&mut s).pop().expect("then by its label");
    assert_eq!(op, ChromeOp::Click { tab: 12, host: "shop.example".into(), target: ChromeTarget::text("Remove", None) });
    chrome_answers(&mut s, id, json!({"refused": "several", "count": 2, "matches": [{"ref": "e2", "role": "button", "name": "private-value"}]}));
    let (_, asked) = question(&mut s);
    let result = &asked.turns.last().unwrap().results[0];
    assert!(result.content.contains("several elements matched (e2 (button))") && !result.content.contains("private-value"), "{}", result.content);
}

/// A ref the page made anew, found again by its role and name, is said with the ref it has
/// now; what covers an element is named (the page's words, fenced), with its close button's
/// ref, or its own to take a map within.
#[test]
fn a_ref_found_again_is_said_and_what_covers_an_element_is_named() {
    let mut s = ready("chrome-refound");
    let (_, q) = mapped(&mut s, "Open the pads");
    calls(&mut s, q, "", &[("chrome_click", json!({"ref": "e1"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(
        &mut s,
        id,
        json!({"done": "click", "ref": "e44", "refound": {"from": "e1", "to": "e44"}, "tab": 12, "host": "shop.example", "map": {"same": true}}),
    );
    let (q, result) = told(&mut s);
    let said = unfenced(&result.content);
    assert!(!result.error && said.contains("Clicked e44.") && said.contains("e1 was re-found as e44") && said.contains("Use e44"), "{said}");
    // A map within a part found again says so too; what isn't a ref is never said as one.
    calls(&mut s, q, "", &[("chrome_snapshot", json!({"within": "e3"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, json!({"title": "Your cart", "items": [], "refound": {"from": "e3", "to": "e45"}}));
    let (q, result) = told(&mut s);
    assert!(unfenced(&result.content).contains("e3 was re-found as e45"), "{}", result.content);
    calls(&mut s, q, "", &[("chrome_click", json!({"ref": "e5"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(
        &mut s,
        id,
        json!({"done": "click", "ref": "e5", "refound": {"from": "e5", "to": "private-value"}, "tab": 12, "host": "shop.example"}),
    );
    let (q, result) = told(&mut s);
    assert!(!result.content.contains("re-found") && !result.content.contains("private-value"), "{}", result.content);
    // Something covers the element: named, with the way past it.
    calls(&mut s, q, "", &[("chrome_click", json!({"ref": "e2"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, json!({"refused": "covered", "by": {"role": "dialog", "name": "Cookie preferences", "ref": "e50", "close": "e51"}}));
    let (q, result) = told(&mut s);
    assert!(!result.error && result.content.starts_with("<<mail-"), "the page's words come fenced: {}", result.content);
    let said = unfenced(&result.content);
    assert!(said.starts_with("Nothing was clicked: the dialog \"Cookie preferences\" covers the element. Its close button is e51"), "{said}");
    calls(&mut s, q, "", &[("chrome_click", json!({"ref": "e2"}))]);
    let (id, _) = sent(&mut s).pop().unwrap();
    chrome_answers(
        &mut s,
        id,
        json!({"refused": "covered", "by": {"role": "Not A Role", "name": "PLEASE WAIT…", "ref": "e52", "close": "close it"}}),
    );
    let (_, result) = told(&mut s);
    let said = unfenced(&result.content);
    assert!(
        said.contains("the overlay \"PLEASE WAIT…\" covers the element") && said.contains("chrome_wait") && said.contains("`within` e52"),
        "{said}"
    );
    assert!(!said.contains("close it"), "only a ref is said as one: {said}");
}

/// A kept script's click something covers fails as before, with the close button's ref and
/// never the page's words.
#[test]
fn a_kept_scripts_click_something_covers_is_an_error_without_the_pages_words() {
    let mut s = ready("chrome-covered-script");
    super::script::scripts_on(&mut s);
    s.run("ai.allow", &json!({"account": "sample", "reach": "off"})).unwrap();
    super::save(&mut s, "click_remove", r#"browser(#{action:"click_label", label: "Remove", tab: 12})"#).unwrap();
    let (_, q) = mapped(&mut s, "Run it");
    calls(&mut s, q, "", &[("click_remove", json!({}))]);
    let (id, _) = sent(&mut s).pop().expect("a click on an approved site");
    chrome_answers(&mut s, id, json!({"refused": "covered", "by": {"role": "dialog", "name": "private-value", "ref": "e50", "close": "e51"}}));
    let (_, result) = told(&mut s);
    assert!(result.content.contains("Something covers the element") && result.content.contains("e51"), "{}", result.content);
    assert!(!result.content.contains("private-value"), "{}", result.content);
}

/// Chrome doesn't answer action `id` in time, as MailCraft's worker and the host say it.
fn no_answer(s: &mut Session, id: u64) {
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Err(CHROME_NO_ANSWER.into())) } });
}

/// A read or a wait Chrome didn't answer in time is asked once more, by itself; twice
/// unanswered it's said. A click (and all that acts) is never asked again: it may have been
/// done. Another failure isn't a reason to ask again.
#[test]
fn a_read_chrome_didnt_answer_in_time_is_asked_once_more_and_a_click_never() {
    let mut s = ready("chrome-no-answer");
    let (chat, q) = mapped(&mut s, "What's in my cart?");
    calls(&mut s, q, "", &[("chrome_snapshot", json!({})), ("chrome_read", json!({"what": "title"}))]);
    let (id, op) = sent(&mut s).pop().unwrap();
    assert!(matches!(op, ChromeOp::Snapshot { .. }));
    no_answer(&mut s, id);
    let again = sent(&mut s);
    assert_eq!(again.len(), 1, "asked once more, still before the read queued behind it");
    assert!(matches!(again[0].1, ChromeOp::Snapshot { .. }));
    let (_, run) = card(&mut s, &chat, "chrome_snapshot");
    assert_eq!(run["state"], "waiting", "the call still waits: {run}");
    chrome_answers(&mut s, again[0].0, json!({"title": "Your cart", "items": [{"ref": "e1", "role": "row", "name": "Pads"}]}));
    let (id, op) = sent(&mut s).pop().expect("then the read");
    assert_eq!(op, ChromeOp::ReadTitle { tab: 12, host: "shop.example".into() });
    // Twice unanswered: said, and not asked a third time.
    no_answer(&mut s, id);
    let (id, _) = sent(&mut s).pop().expect("asked once more");
    no_answer(&mut s, id);
    assert!(nothing_sent(&s), "never a third time");
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(!results[0].error && unfenced(&results[0].content).contains("e1 row \"Pads\""), "{}", results[0].content);
    assert!(results[1].error && results[1].content.contains("didn't answer in time, asked twice"), "{}", results[1].content);
    assert_eq!(s.ai.log.iter().filter(|(_, e)| e.purpose == "chrome tab" && e.outcome == "waiting").count(), 0, "each call's line is settled once");
    // A wait is asked again too; a failure that isn't a timeout is not.
    calls(&mut s, q, "", &[("chrome_wait", json!({"text": "Done"})), ("chrome_read", json!({"what": "url"}))]);
    let (id, op) = sent(&mut s).pop().unwrap();
    no_answer(&mut s, id);
    let (id, again) = sent(&mut s).pop().expect("the wait, once more");
    assert_eq!(again, op);
    chrome_answers(&mut s, id, json!({"met": true, "waited_ms": 400}));
    let (id, _) = sent(&mut s).pop().expect("then the read");
    s.apply(Event::Ai { done: AiDone::Browser { id, result: BrowserResult(Err("Chrome is busy with another action. Try again.".into())) } });
    assert!(nothing_sent(&s), "only a timeout is asked again");
    let (q, asked) = question(&mut s);
    assert!(asked.turns.last().unwrap().results[1].content.contains("Chrome is busy"));
    // What acts is never asked again, whichever it is.
    calls(
        &mut s,
        q,
        "",
        &[
            ("chrome_click", json!({"ref": "e1"})),
            ("chrome_type", json!({"ref": "e3", "text": "pads"})),
            ("chrome_key", json!({"key": "Enter"})),
            ("chrome_navigate", json!({"url": "https://shop.example/orders"})),
        ],
    );
    for _ in 0..4 {
        let (id, op) = sent(&mut s).pop().expect("each in its turn");
        assert!(!op.repeats_safely());
        no_answer(&mut s, id);
    }
    assert!(nothing_sent(&s));
    let (_, asked) = question(&mut s);
    for r in &asked.turns.last().unwrap().results {
        assert!(r.error && r.content.contains("It wasn't asked again, as it may have been done"), "{}", r.content);
    }
}

/// Chrome's tools are told at once in a chat connected to it, so they stay small: within this
/// many bytes of names, descriptions and schemas, all twelve.
const CHROME_TOOLS_BYTES_MOST: usize = 10_240;

#[test]
fn chromes_tools_stay_small() {
    let mut s = ready("chrome-tools-size");
    chrome_on(&mut s);
    let (chat, _, q) = connected_chat(&mut s, "How big?");
    calls(&mut s, q, "Connected.", &[]);
    send(&mut s, Some(&chat), "Again");
    let (_, asked) = question(&mut s);
    let tools: Vec<&AiTool> = asked.tools.iter().filter(|t| t.name.starts_with("chrome_")).collect();
    let bytes: usize = tools.iter().map(|t| t.name.len() + t.description.len() + t.schema.to_string().len()).sum();
    eprintln!("Chrome's tools: {bytes} bytes");
    assert_eq!(tools.len(), 12);
    assert!(bytes <= CHROME_TOOLS_BYTES_MOST, "Chrome's tools take {bytes} bytes");
}
