//! UI tests: an agent's script draft put to the person in the window (fork issue 125). Shown
//! whole with who wrote it and who reviewed it; kept, it is a kept script with their names;
//! not, nothing changes and the draft is marked rejected. A draft from a message's content is
//! always shown before it runs.

use super::*;
use crate::AgentAnswer;

const TOKEN: &str = "00000000-0000-0000-0000-000000000001";

fn proposed(name: &str, from_mail: bool) -> serde_json::Value {
    json!({
        "id": 11, "name": name, "about": "Mail waiting on me", "params": [], "source": "let n = 41;\nn + 1",
        "baseScript": null, "baseDraft": null, "state": "proposed", "fromMail": from_mail,
        "author": {"session": 3, "agent": "Writer", "run": "Draft a script"},
        "reviews": [{"id": 1, "reviewer": {"session": 4, "agent": "Reviewer", "run": "Check it"}, "verdict": "keep", "notes": "Fine"}],
    })
}

fn kept(a: &MailApp, name: &str) -> Option<mailcraft_engine::KeptScript> {
    a.session.ai.assistant.kept_scripts().iter().find(|k| k.name == name).cloned()
}

fn agents_ask(a: &mut MailApp) {
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
}

#[test]
fn a_proposed_agent_script_is_kept_with_both_names_once_the_person_allows_it() {
    let (mut a, _) = app("agent-script-keep");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    agents_ask(&mut a);
    // Only the draft's author proposes it: the window refuses another session's.
    let other = json!({"session": 9, "credential": TOKEN, "draft": proposed("waiting_long", false)});
    assert!(matches!(a.agent_request("agents.scriptPropose", &other), AgentAnswer::Now(Err(_))));

    let request = json!({"session": 3, "credential": TOKEN, "draft": proposed("waiting_long", false)});
    let AgentAnswer::Asking(ticket) = a.agent_request("agents.scriptPropose", &request) else { panic!("asked") };
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    for said in ["An AI agent wants to: Keep a script an agent wrote", "Written by Writer", "Reviewed by Reviewer: Keep it", "n + 1"] {
        assert!(has(&texts, said), "{said}: {texts:?}");
    }
    assert!(!texts.iter().any(|t| t.contains(TOKEN)), "the credential isn't shown");
    assert!(kept(&a, "waiting_long").is_none(), "nothing is kept before the person answers");
    assert!(a.take_agent_script_settles().is_empty());

    // Allow waits a moment as a question comes to the front (a frame is a 60th of a second).
    for _ in 0..70 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Allow");
    frame(&ctx, &mut a, vec![]);
    let decided = a.agent_decisions();
    assert!(matches!(decided.as_slice(), [(t, Ok(v))] if *t == ticket && v["kept"] == "waiting_long"), "{decided:?}");
    let script = kept(&a, "waiting_long").expect("kept");
    assert_eq!(script.creator, mailcraft_engine::ScriptCreator::Agent);
    let by = script.authorship.expect("authorship");
    assert_eq!((by.author.agent.as_str(), by.reviews[0].reviewer.agent.as_str()), ("Writer", "Reviewer"));
    assert_eq!(a.take_agent_script_settles(), [(11, Some(true))]);
    assert!(a.agents_log().any(|line| line.what == "agents.scriptPropose"));
}

#[test]
fn a_proposed_agent_script_the_person_denies_changes_nothing() {
    let (mut a, _) = app("agent-script-deny");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    agents_ask(&mut a);
    let before = a.session.ai.assistant.kept_scripts().to_vec();
    let request = json!({"session": 3, "credential": TOKEN, "draft": proposed("waiting_long", true)});
    let AgentAnswer::Asking(_) = a.agent_request("agents.scriptPropose", &request) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    let texts = drawn_strings(&ctx, &mut a, egui::vec2(1280.0, 900.0));
    assert!(has(&texts, "Its text came from a message's content"), "{texts:?}");
    click_named(&ctx, &mut a, "Deny");
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Err(_))]));
    assert_eq!(a.session.ai.assistant.kept_scripts(), before.as_slice());
    assert_eq!(a.take_agent_script_settles(), [(11, Some(false))]);
    // Agents turned off while one waits: refused, neither kept nor rejected, but open again.
    let AgentAnswer::Asking(_) = a.agent_request("agents.scriptPropose", &request) else { panic!("asked") };
    a.run("options.agentsRun", json!({"on": false}));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Err(_))]));
    assert_eq!(a.take_agent_script_settles(), [(11, None)]);
    assert_eq!(a.session.ai.assistant.kept_scripts(), before.as_slice());
}

#[test]
fn a_draft_from_mail_is_shown_before_it_runs_even_when_scripts_run_unasked() {
    let (mut a, _) = app("agent-script-run");
    agents_ask(&mut a);
    let run = |a: &mut MailApp, from_mail| {
        a.agent_request("agents.scriptRun", &json!({"session": 4, "credential": TOKEN, "draft": proposed("sum", from_mail), "params": {}}))
    };
    // script.run can't be always allowed (it isn't marked safe, GHSA-j6hp-9m89-5m2c): one that
    // didn't come from mail is asked about as script.run is, and runs once allowed.
    assert!(a.session.run("options.agentsAlways", &json!({"allow": "script.run"})).is_err());
    let AgentAnswer::Asking(first) = run(&mut a, false) else { panic!("asked") };
    a.agent_decide(first, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(v))] if v["value"] == 42));
    let AgentAnswer::Asking(ticket) = run(&mut a, true) else { panic!("shown first") };
    let ask = a.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert!(ask.open && ask.shown.contains("n + 1") && ask.command == "script.run");
    a.agent_decide(ticket, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(v))] if v["value"] == 42));
}

#[test]
fn agent_script_writes_reviews_and_shares_wait_for_the_person() {
    let (mut a, _) = app("agent-script-store");
    agents_ask(&mut a);
    let write = json!({"session": 3, "credential": TOKEN, "name": "sum", "about": "Adds", "source": "1 + 1", "fromMail": false});
    let AgentAnswer::Asking(ticket) = a.agent_request("agents.scriptWrite", &write) else { panic!("asked") };
    let ask = a.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert!(!ask.shown.contains(TOKEN) && !ask.params.to_string().contains(TOKEN));
    a.agent_decide(ticket, true, false);
    assert_eq!(a.agent_decisions(), vec![(ticket, Ok(json!({"baseRevision": null})))]);
    let review = json!({"session": 4, "credential": TOKEN, "draft": 1, "verdict": "keep", "notes": "Fine"});
    assert!(matches!(a.agent_request("agents.scriptReview", &review), AgentAnswer::Asking(_)));
    let share = json!({"session": 3, "credential": TOKEN, "draft": 1, "withSession": 4});
    assert!(matches!(a.agent_request("agents.scriptShare", &share), AgentAnswer::Asking(_)));
    for invalid in [
        ("agents.scriptWrite", json!({"session": 3, "credential": TOKEN, "name": "sum", "about": "Adds", "source": "1"})),
        ("agents.scriptReview", json!({"session": 4, "credential": TOKEN, "draft": 1, "verdict": "fine"})),
        ("agents.scriptShare", json!({"session": 3, "credential": TOKEN, "draft": 1, "withSession": 3})),
        ("agents.scriptShare", json!({"session": 3, "credential": TOKEN, "draft": 1, "withSession": 4, "withConversation": 2})),
        ("agents.scriptPropose", json!({"session": 3, "credential": "short", "draft": proposed("sum", false)})),
    ] {
        assert!(matches!(a.agent_request(invalid.0, &invalid.1), AgentAnswer::Now(Err(_))), "{invalid:?}");
    }
    // Store actions are the dedicated tools': never run as commands.
    let AgentAnswer::Now(Err(_)) = a.agent_request("engine.execute", &json!({"command": "agents.scriptPropose"})) else { panic!("refused") };
}

#[test]
fn a_draft_that_changes_a_kept_script_records_its_revision_when_written() {
    let (mut a, _) = app("agent-script-base");
    agents_ask(&mut a);
    let write = |base: &str| json!({"session": 3, "credential": TOKEN, "name": "tidy", "about": "Tidies", "source": "1", "baseScript": base, "fromMail": false});
    // One naming no kept script is refused before the person is asked.
    assert!(matches!(a.agent_request("agents.scriptWrite", &write("not_kept")), AgentAnswer::Now(Err(_))));
    let AgentAnswer::Asking(ticket) = a.agent_request("agents.scriptWrite", &write("tidy")) else { panic!("asked") };
    let ask = a.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
    assert!(ask.about.iter().any(|line| line == "Replaces the kept script tidy"), "{:?}", ask.about);
    a.agent_decide(ticket, true, false);
    let revision = a.session.kept_script_revision("tidy").expect("tidy is kept");
    assert_eq!(a.agent_decisions(), vec![(ticket, Ok(json!({"baseRevision": revision})))]);
}

#[test]
fn every_review_against_keeping_a_draft_is_shown_and_the_rest_counted() {
    let (mut a, _) = app("agent-script-reviews");
    agents_ask(&mut a);
    let mut draft = proposed("waiting_long", false);
    let review = |n: i64, verdict: &str| json!({"id": n, "reviewer": {"session": 10 + n, "agent": format!("Reviewer {n}"), "run": ""}, "verdict": verdict, "notes": ""});
    draft["reviews"] = json!((1..=9).map(|n| review(n, if n == 9 { "reject" } else { "keep" })).collect::<Vec<_>>());
    let request = json!({"session": 3, "credential": TOKEN, "draft": draft});
    let AgentAnswer::Asking(ticket) = a.agent_request("agents.scriptPropose", &request) else { panic!("asked") };
    let about = &a.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap().about;
    let reviews: Vec<&String> = about.iter().filter(|line| line.starts_with("Reviewed by")).collect();
    assert_eq!(reviews.len(), 8, "{about:?}");
    assert_eq!(reviews[0], "Reviewed by Reviewer 9: Don't keep it");
    assert!(about.iter().any(|line| line == "More reviews: 1"), "{about:?}");
}

#[test]
fn a_proposed_draft_the_person_never_answers_is_opened_again() {
    let (mut a, _) = app("agent-script-unanswered");
    agents_ask(&mut a);
    let request = |name: &str| json!({"session": 3, "credential": TOKEN, "draft": proposed(name, false)});
    // Put twice, one withdrawn: the other still waits, so nothing is said yet; both, it's open.
    let AgentAnswer::Asking(first) = a.agent_request("agents.scriptPropose", &request("waiting_long")) else { panic!("asked") };
    let AgentAnswer::Asking(second) = a.agent_request("agents.scriptPropose", &request("waiting_long")) else { panic!("asked") };
    assert!(a.agent_withdraw(first));
    assert!(a.take_agent_script_settles().is_empty());
    assert!(a.agent_withdraw(second));
    assert_eq!(a.take_agent_script_settles(), [(11, None)]);

    // Allowed, but it can't be kept (a kept script has its name): open again, nothing replaced.
    let before = a.session.kept_script_revision("tidy");
    assert!(before.is_some());
    let AgentAnswer::Asking(ticket) = a.agent_request("agents.scriptPropose", &request("tidy")) else { panic!("asked") };
    a.agent_decide(ticket, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(_, Err(e))] if e.contains("kept already")));
    assert_eq!(a.take_agent_script_settles(), [(11, None)]);
    assert_eq!(a.session.kept_script_revision("tidy"), before);

    // Too many asks waiting: refused at once, and open again.
    for _ in 0..8 {
        let AgentAnswer::Asking(_) = a.agent_request(
            "agents.scriptWrite",
            &json!({"session": 3, "credential": TOKEN, "name": "sum", "about": "Adds", "source": "1", "fromMail": false}),
        ) else {
            panic!("asked")
        };
    }
    assert!(matches!(a.agent_request("agents.scriptPropose", &request("waiting_long")), AgentAnswer::Now(Err(_))));
    assert_eq!(a.take_agent_script_settles(), [(11, None)]);
}
