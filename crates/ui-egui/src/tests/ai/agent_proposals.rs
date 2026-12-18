//! UI tests: an outside agent's proposals (design G, section 4), and Always allow for outside
//! agents in the window (section 5). A proposal answers at once and is read later, whatever
//! became of the connection that made it; it waits in the asking window, or, put off with Later,
//! in File › Options › AI agents.

use super::*;
use crate::AgentAnswer;
use crate::app::proposals::{KEPT_SECONDS, PROPOSALS_MOST};
use mailcraft_engine::allowing::AllowSource;
use serde_json::Value;

/// The sample let agents ask, its Inbox shown.
fn let_in(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    frame(&ctx, &mut a, vec![]);
    (a, ctx)
}

/// What `method` with `params` answered at once (a proposal never waits).
fn now(a: &mut MailApp, method: &str, params: Value) -> Result<Value, String> {
    match a.agent_request(method, &params) {
        AgentAnswer::Now(r) => r,
        AgentAnswer::Asking(t) => panic!("{method} waited, under {t}"),
    }
}

fn propose(a: &mut MailApp, command: &str, params: Value) -> String {
    let made = now(a, "engine.propose", json!({"command": command, "params": params, "client": "Claude Code"})).unwrap();
    made["proposal"].as_str().unwrap().to_string()
}

fn state(a: &mut MailApp, id: &str) -> Value {
    now(a, "engine.proposal", json!({"proposal": id})).unwrap()
}

/// A message of the Inbox shown that isn't flagged.
fn first_key(a: &MailApp) -> String {
    a.session.list.iter().find(|m| !m.flags.flagged).map(|m| m.key.to_id()).unwrap()
}

fn flagged(a: &MailApp, key: &str) -> bool {
    let key = mailcraft_engine::model::MessageKey::from_id(key).unwrap();
    a.session.summary(&key).is_some_and(|m| m.flags.flagged)
}

#[test]
fn a_proposal_answers_at_once_and_is_read_when_decided() {
    let (mut a, ctx) = let_in("proposal-allowed");
    let key = first_key(&a);
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    assert!(id.starts_with('p'), "{id}");
    assert_eq!(state(&mut a, &id)["state"], "waiting");
    assert!(!flagged(&a, &key), "nothing runs before the person allows it");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    for want in ["An AI agent asks", "Allow", "Always allow", "Later", "Deny", "Its app says it is Claude Code"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    click_named(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    // The window's control channel has no request waiting on it: its answer is the proposal's.
    assert!(a.agent_decisions().is_empty());
    let read = state(&mut a, &id);
    assert_eq!(read["state"], "ran", "{read}");
    assert!(flagged(&a, &key));
    let listed = now(&mut a, "engine.proposals", json!({})).unwrap();
    assert_eq!(listed["proposals"][0]["proposal"], json!(id), "{listed}");
    // One MailCraft doesn't know (an earlier window's, or made up): gone.
    assert_eq!(state(&mut a, "p1-1")["state"], "gone");
    assert!(now(&mut a, "engine.proposal", json!({"proposal": 7})).is_err());
}

#[test]
fn a_denied_proposal_reads_denied_and_a_withdrawn_one_withdrawn() {
    let (mut a, ctx) = let_in("proposal-denied");
    let key = first_key(&a);
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &id)["state"], "denied");
    assert!(!flagged(&a, &key));
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    let back = now(&mut a, "engine.withdraw", json!({"proposal": id})).unwrap();
    assert_eq!(back["state"], "withdrawn", "{back}");
    assert!(!a.agents_asking() && !flagged(&a, &key));
}

#[test]
fn an_account_kept_meanwhile_fails_the_proposal_and_nothing_runs() {
    let (mut a, ctx) = let_in("proposal-kept");
    let key = first_key(&a);
    let id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    frame(&ctx, &mut a, vec![]);
    let read = state(&mut a, &id);
    assert_eq!(read["state"], "failed", "{read}");
    assert!(!flagged(&a, &key));
}

#[test]
fn proposals_are_capped_and_kept_out_of_the_review_inbox() {
    let (mut a, _ctx) = let_in("proposal-cap");
    for _ in 0..PROPOSALS_MOST {
        propose(&mut a, "view.calendar", json!({}));
    }
    let refused = now(&mut a, "engine.propose", json!({"command": "view.calendar"})).unwrap_err();
    assert!(refused.contains("already wait"), "{refused}");
    // The blocking asks have their own room still.
    assert!(matches!(a.agent_request("engine.execute", &json!({"command": "view.mail"})), AgentAnswer::Asking(_)));
    // The agents' store's own changes aren't proposals.
    assert!(now(&mut a, "engine.propose", json!({"command": "agents.messageSend"})).is_err());
}

#[test]
fn later_puts_a_proposal_off_to_file_options() {
    let (mut a, ctx) = let_in("proposal-later");
    let _id = propose(&mut a, "view.calendar", json!({}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Later");
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(!texts.iter().any(|t| t == "An AI agent asks"), "out of the asking window: {texts:?}");
    let _tall = super::windows::layout::Dressed::new(egui::vec2(1280.0, 8000.0), "");
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Options));
    options_part(&mut a, crate::backstage::Section::Agents);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 8000.0));
    for want in ["Proposals waiting", "An AI agent proposes: Calendar", "Show"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    click_named(&ctx, &mut a, "An AI agent proposes: Calendar: Show");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.agents.asks.iter().all(|x| !x.later), "back in the asking window");
}

#[test]
fn a_rule_for_outside_agents_runs_a_proposal_at_once_but_never_after_new_mail() {
    let (mut a, _ctx) = let_in("proposal-ruled");
    let key = first_key(&a);
    a.run("assistant.allow", json!({"action": "flag", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    let made = now(&mut a, "engine.propose", json!({"command": "mail.flag", "params": {"keys": [key]}, "fromMail": true})).unwrap();
    assert_eq!(made["state"], "waiting", "woken by arriving mail: asked");
    let made = now(&mut a, "engine.propose", json!({"command": "mail.flag", "params": {"keys": [key]}})).unwrap();
    assert_eq!(made["state"], "ran", "{made}");
    assert!(flagged(&a, &key));
    // Nor for a delete, whatever the rules.
    a.run("assistant.allow", json!({"action": "moveMessages", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    for (command, params) in [("mail.move", json!({"keys": [key], "folder": "Trash"})), ("mail.delete", json!({"keys": [key]}))] {
        let answer = a.agent_request("engine.execute", &json!({"command": command, "params": params}));
        assert!(matches!(answer, AgentAnswer::Asking(_)), "{command}: {answer:?}");
    }
}

#[test]
fn the_hours_cap_asks_again() {
    let (mut a, _ctx) = let_in("proposal-cap-hour");
    let key = first_key(&a);
    a.run("assistant.allow", json!({"action": "markRead", "accounts": ["sample"], "source": {"kind": "outsideAgents"}}));
    let mark = json!({"command": "mail.toggleRead", "params": {"keys": [key]}});
    for _ in 0..mailcraft_engine::allowing::AUTO_CHANGES_MOST {
        assert!(matches!(a.agent_request("engine.execute", &mark), AgentAnswer::Now(Ok(_))));
    }
    assert!(matches!(a.agent_request("engine.execute", &mark), AgentAnswer::Asking(_)), "past the hour's 30");
    a.agents_refuse_all(crate::AGENTS_OFF);
    a.session.clock.now += 3600;
    assert!(matches!(a.agent_request("engine.execute", &mark), AgentAnswer::Now(Ok(_))), "an hour on");
}

#[test]
fn a_proposal_unanswered_for_a_day_expires() {
    let (mut a, ctx) = let_in("proposal-expired");
    let clock = std::sync::Arc::new(std::sync::Mutex::new(NOW));
    a.services = Box::new(Ticking(clock.clone(), std::sync::Arc::default()));
    frame(&ctx, &mut a, vec![]);
    let id = propose(&mut a, "view.calendar", json!({}));
    *clock.lock().unwrap() += KEPT_SECONDS;
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &id)["state"], "expired");
    assert!(!a.agents_asking());
    *clock.lock().unwrap() += KEPT_SECONDS;
    frame(&ctx, &mut a, vec![]);
    assert_eq!(state(&mut a, &id)["state"], "gone", "let go a day on");
}

/// The asking window with a proposal: in light, dark and German, every line in it.
#[test]
fn the_asking_window_with_later_reads_in_each_look() {
    let (mut a, ctx) = let_in("proposal-looks");
    let key = first_key(&a);
    let _id = propose(&mut a, "mail.flag", json!({"keys": [key]}));
    for (dark, lang, later) in [(false, "", "Later"), (true, "", "Later"), (false, "de", "Später")] {
        let _dressed = super::windows::layout::Dressed::new(egui::vec2(1280.0, 800.0), lang);
        a.ui.dark = Some(dark);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 800.0));
        assert!(texts.iter().any(|t| t == later), "{lang} dark {dark}: {texts:?}");
    }
    assert_eq!(a.session.prefs.ai.always.iter().filter(|r| r.source == AllowSource::OutsideAgents).count(), 0, "nothing allowed by looking");
}
