//! Forms submitted in the person's Chrome (`tools/chrome/forms.rs`, owner decision of 21
//! December 2026): the policy each action goes with, as AI settings' Submitting forms says
//! (allowed on approved sites, ask each time, off); a form Chrome asks about becomes a card
//! naming its button and site, a form sending to a site not approved has that site approved on
//! it first, and a blocked one is refused; passwords and mail-started runs stay out. Chrome is
//! a fake: its answers are given as events.
#![cfg(target_os = "macos")]

use super::chrome::{approve, card, chrome_answers, chrome_on, connected_chat, listed, nothing_sent};
use super::*;
use mailcraft_model::AiToolResult;
use mailcraft_model::job::{ChromeFormPolicy, ChromeOp, ChromeSubmit, ChromeTarget};

/// The operations sent to Chrome since last looked, each with its action's id and form policy.
fn sent_with(s: &mut Session) -> Vec<(u64, ChromeOp, ChromeFormPolicy)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::ChromeAction { id, op, forms, .. } } => Some((id, op, forms)),
            _ => None,
        })
        .collect()
}

/// The result the model was given for its last call, and the next question.
fn told(s: &mut Session) -> (u64, AiToolResult) {
    let (q, asked) = question(s);
    (q, asked.turns.last().unwrap().results[0].clone())
}

/// A chat on Chrome, its tabs listed and the shop's site approved by a first click: the chat
/// and the next question.
fn approved(s: &mut Session, name: &str) -> (String, u64) {
    let (chat, q, _) = approved_asking(s, name);
    (chat, q)
}

/// As [`approved`], with what the next question asks.
fn approved_asking(s: &mut Session, name: &str) -> (String, u64, mailcraft_model::AiChat) {
    chrome_on(s);
    let (chat, _, q) = connected_chat(s, name);
    let (q, _) = listed(s, q);
    calls(s, q, "", &[("chrome_click", json!({"tab": 12, "ref": "e1"}))]);
    approve(s, &chat, "chrome_click");
    let (id, ..) = sent_with(s).pop().expect("approved: sent");
    chrome_answers(s, id, json!({"done": "click", "ref": "e1", "tab": 12, "host": "shop.example", "map": {"same": true}}));
    let (q, asked) = question(s);
    (chat, q, asked)
}

/// What the page says of the "Download PDF" button it didn't submit: the form sends to `site`.
fn form_asked(site: &str, ask: bool) -> Value {
    json!({"refused": "form", "site": site, "button": "Download PDF", "ask": ask})
}

/// The dialog's submit button clicked, on the shop's tab.
fn submit() -> (&'static str, Value) {
    ("chrome_click", json!({"tab": 12, "ref": "e7"}))
}

#[test]
fn each_value_of_submitting_forms_allows_asks_or_refuses_a_submit() {
    let mut s = ready("chrome-forms-settings");
    let (chat, q) = approved(&mut s, "Download the PDF");
    let shop = || vec!["shop.example".to_string()];
    // Allowed on approved sites, the default: sent so, and clicked.
    calls(&mut s, q, "", &[submit()]);
    let (id, op, forms) = sent_with(&mut s).pop().expect("sent unasked");
    assert_eq!(op, ChromeOp::Click { tab: 12, host: "shop.example".into(), target: ChromeTarget::reference("e7") });
    assert_eq!(forms, ChromeFormPolicy { submit: ChromeSubmit::Allow, sites: shop() });
    chrome_answers(&mut s, id, json!({"done": "click", "ref": "e7", "tab": 12, "host": "shop.example", "download": true}));
    let (q, result) = told(&mut s);
    assert!(!result.error && result.content.contains("Clicked e7."), "{}", result.content);
    // Ask each time: the page names the button; a card asks, and approved, it goes again allowed.
    s.run("ai.chromeForms", &json!({"mode": "ask"})).unwrap();
    calls(&mut s, q, "", &[submit()]);
    let (id, _, forms) = sent_with(&mut s).pop().unwrap();
    assert_eq!(forms, ChromeFormPolicy { submit: ChromeSubmit::Ask, sites: shop() });
    chrome_answers(&mut s, id, form_asked("shop.example", true));
    assert!(questions(&mut s).is_empty(), "it waits for the person");
    let (_, run) = card(&mut s, &chat, "chrome_click");
    assert_eq!(run["state"], "proposed");
    assert_eq!(run["what"], "Submit “Download PDF” on shop.example in Chrome");
    approve(&mut s, &chat, "chrome_click");
    let (id, op, forms) = sent_with(&mut s).pop().expect("sent again once approved");
    assert!(matches!(op, ChromeOp::Click { .. }));
    assert_eq!(forms.submit, ChromeSubmit::Allow, "that one submission allowed");
    chrome_answers(&mut s, id, json!({"done": "click", "ref": "e7", "tab": 12, "host": "shop.example"}));
    let (q, result) = told(&mut s);
    assert!(!result.error && result.content.contains("Clicked e7."), "{}", result.content);
    // Declined, nothing goes again.
    calls(&mut s, q, "", &[submit()]);
    let (id, ..) = sent_with(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, form_asked("shop.example", true));
    let (call, _) = card(&mut s, &chat, "chrome_click");
    s.run("assistant.decide", &json!({"chat": chat, "call": call, "approve": false})).unwrap();
    assert!(nothing_sent(&s));
    let (q, result) = told(&mut s);
    assert!(result.content.contains("declined"), "{}", result.content);
    // Off: sent off, so the page refuses it; a card already up fails once it's turned off.
    s.run("ai.chromeForms", &json!({"mode": "off"})).unwrap();
    calls(&mut s, q, "", &[submit(), ("chrome_key", json!({"key": "Enter", "ref": "e3"}))]);
    let (id, _, forms) = sent_with(&mut s).pop().unwrap();
    assert_eq!(forms.submit, ChromeSubmit::Off);
    s.apply(Event::Ai {
        done: AiDone::Browser { id, result: mailcraft_model::job::BrowserResult(Err("Submitting forms in Chrome is off: in AI settings".into())) },
    });
    let (id, op, forms) = sent_with(&mut s).pop().expect("the key next");
    assert!(matches!(op, ChromeOp::Key { .. }) && forms.submit == ChromeSubmit::Off, "Enter in a form too");
    chrome_answers(&mut s, id, form_asked("shop.example", false));
    let (q, asked) = question(&mut s);
    let results = &asked.turns.last().unwrap().results;
    assert!(results[0].error && results[0].content.contains("Submitting forms in Chrome is off"), "{}", results[0].content);
    assert!(results[1].error && results[1].content.contains("off in AI settings"), "{}", results[1].content);
    s.run("ai.chromeForms", &json!({"mode": "ask"})).unwrap();
    calls(&mut s, q, "", &[submit()]);
    let (id, ..) = sent_with(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, form_asked("shop.example", true));
    s.run("ai.chromeForms", &json!({"mode": "off"})).unwrap();
    approve(&mut s, &chat, "chrome_click");
    assert!(nothing_sent(&s), "off since it was asked: not sent");
    let (_, result) = told(&mut s);
    assert!(result.error && result.content.contains("off in AI settings"), "{}", result.content);
}

#[test]
fn a_form_sending_to_a_site_not_approved_asks_for_that_site_first_and_a_blocked_one_is_refused() {
    let mut s = ready("chrome-forms-sites");
    s.run("ai.scriptBlockedHosts", &json!({"hosts": ["bank.example"]})).unwrap();
    let (chat, q) = approved(&mut s, "Download the PDF");
    calls(&mut s, q, "", &[("chrome_download", json!({"tab": 12, "selector": "button.pdf"}))]);
    let (id, op, forms) = sent_with(&mut s).pop().unwrap();
    assert!(matches!(op, ChromeOp::Download { .. }) && forms.submit == ChromeSubmit::Allow);
    chrome_answers(&mut s, id, form_asked("files.example", false));
    let (_, run) = card(&mut s, &chat, "chrome_download");
    assert_eq!(run["state"], "proposed");
    assert_eq!(run["what"], "Let MailCraft's AI use files.example in Chrome: Submit “Download PDF” on shop.example in Chrome");
    approve(&mut s, &chat, "chrome_download");
    assert_eq!(s.chrome_share(&chat).unwrap().sites, ["shop.example", "files.example"]);
    let (id, _, forms) = sent_with(&mut s).pop().expect("sent again once approved");
    assert_eq!(forms, ChromeFormPolicy { submit: ChromeSubmit::Allow, sites: vec!["shop.example".into(), "files.example".into()] });
    chrome_answers(&mut s, id, json!({"name": "doc.pdf", "mime": "application/pdf", "size": 12, "data": "JVBERiBmaXh0dXJl", "left": false}));
    let (q, result) = told(&mut s);
    assert!(!result.error && result.content.contains("doc.pdf"), "{}", result.content);
    // To a blocked domain: refused, nothing asked.
    calls(&mut s, q, "", &[submit()]);
    let (id, ..) = sent_with(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, form_asked("bank.example", false));
    let (q, result) = told(&mut s);
    assert!(result.error && result.content.contains("bank.example, which is blocked"), "{}", result.content);
    // Where it sends must be a site, as Chrome writes one.
    calls(&mut s, q, "", &[submit()]);
    let (id, ..) = sent_with(&mut s).pop().unwrap();
    chrome_answers(&mut s, id, form_asked("evil.example/@shop.example", false));
    let (_, result) = told(&mut s);
    assert!(result.error && result.content.contains("didn't say where the form sends"), "{}", result.content);
    assert!(!s.chrome_share(&chat).unwrap().sites.iter().any(|x| x.contains("evil")));
}

#[test]
fn typing_a_password_stays_refused_and_the_policy_reaches_no_password() {
    let mut s = ready("chrome-forms-password");
    let (_, q, asked) = approved_asking(&mut s, "Log in");
    let typing = asked.tools.iter().find(|t| t.name == "chrome_type").unwrap();
    assert!(typing.description.contains("Never a password field"), "{}", typing.description);
    calls(&mut s, q, "", &[("chrome_type", json!({"ref": "e4", "text": "hunter2"}))]);
    let (id, _, forms) = sent_with(&mut s).pop().unwrap();
    let said = serde_json::to_value(&forms).unwrap();
    assert_eq!(said.as_object().unwrap().keys().collect::<Vec<_>>(), ["sites", "submit"], "a policy carries nothing about passwords");
    s.apply(Event::Ai {
        done: AiDone::Browser {
            id,
            result: mailcraft_model::job::BrowserResult(Err("That element is one left to the person: a password or file field".into())),
        },
    });
    let (_, result) = told(&mut s);
    assert!(result.error && result.content.contains("left to the person"), "{}", result.content);
}

#[test]
fn a_run_arriving_mail_started_never_submits_a_form() {
    let mut s = ready("chrome-forms-by-mail");
    chrome_on(&mut s);
    s.assistant_begin("A reply came", &[], "l1", "sample", true).unwrap();
    let (q, asked) = question(&mut s);
    assert!(!asked.tools.iter().any(|t| t.name.starts_with("chrome_")), "not offered");
    assert!(asked.system.contains(&format!("at most {} steps", crate::STEPS_MOST)), "its own steps: {}", asked.system);
    calls(&mut s, q, "", &[submit(), ("chrome_key", json!({"tab": 12, "key": "Enter"}))]);
    assert!(nothing_sent(&s), "named anyway, neither is made");
}

#[test]
fn submitting_forms_is_validated_and_the_persons_alone() {
    let mut s = ready("chrome-forms-command");
    assert_eq!(s.prefs.ai.chrome_forms, crate::ChromeFiles::Approved, "allowed on approved sites at first");
    for mode in ["approved", "ask", "off"] {
        assert_eq!(s.run("ai.chromeForms", &json!({"mode": mode})).unwrap()["forms"], mode);
    }
    for junk in [json!({}), json!({"mode": "always"}), json!({"mode": 1})] {
        assert!(s.run("ai.chromeForms", &junk).is_err(), "{junk}");
    }
    assert!(s.agent_command("ai.chromeForms").is_err(), "the person's alone");
}
