//! UI tests: the business hub's deals. Tasks lists the open ones (Deals, in its side pane) where
//! the agents' store keeps them, each opening the conversation and the task it links to; an
//! agent's change to one waits for the person, its credential kept out of what's shown, and one
//! naming an account kept from agents is refused.

use super::*;
use crate::AgentAnswer;
use mailcraft_engine::hub::{Deal, Link, LinkKind, Stage};

const TOKEN: &str = "00000000-0000-0000-0000-000000000002";
const STORYBOARD: &str = "Storyboard review on Thursday";

/// The store answers the window's batch with `deals`.
fn store_has(a: &mut MailApp, deals: Vec<Deal>) {
    if let Some(request) = a.take_hub_request() {
        request.reply.send(Ok(deals)).ok().unwrap();
    }
    assert!(a.take_hub_request().is_none(), "answered, nothing more to send");
}

#[test]
fn open_deals_are_listed_in_tasks_and_open_their_conversation_and_task() {
    let (mut a, _) = app("hub-deals");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    a.run("view.tasks", json!({}));
    frame(&ctx, &mut a, vec![]);
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    assert!(!has(&drawn_strings(&ctx, &mut a, size), "Deals"), "no store, no hub");

    let story = a.session.list.iter().find(|m| m.subject == STORYBOARD).map(|m| m.key.to_id()).expect("in the Inbox");
    let deal = Deal {
        uid: "deal-1".into(),
        title: "Storyboard revisions".into(),
        organisation: "Northwind Films".into(),
        stage: Stage::Proposal,
        value: Some("4800".into()),
        currency: Some("EUR".into()),
        links: vec![
            Link { kind: LinkKind::Message, account: "sample".into(), item: story.clone() },
            Link { kind: LinkKind::Task, account: "sample".into(), item: "task-stage@sample.mailcraft".into() },
        ],
        ..Deal::default()
    };
    let closed = Deal { uid: "deal-2".into(), title: "Last year's trailer".into(), stage: Stage::Won, ..Deal::default() };
    store_has(&mut a, vec![deal, closed]);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deals");
    frame(&ctx, &mut a, vec![]);
    let shown = drawn_strings(&ctx, &mut a, size);
    assert!(has(&shown, "Open deals") && has(&shown, "Storyboard revisions"), "{shown:?}");
    assert!(has(&shown, "Northwind Films · Proposal · 4800 EUR"), "{shown:?}");
    assert!(!has(&shown, "Last year's trailer"), "a won deal is closed");

    // Its conversation opens in the mail, its task in its form.
    click_named(&ctx, &mut a, &format!("Conversation: {STORYBOARD}"));
    assert_eq!(a.session.module, mailcraft_engine::Module::Mail);
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.to_id()), Some(story));
    a.run("view.tasks", json!({}));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Task: Book the sound stage");
    assert!(matches!(&a.ui.dialog, Some(Dialog::Task(f)) if f.title == "Book the sound stage"), "the task opens");

    // A view of the tasks shows the tasks again.
    a.ui.dialog = None;
    click_named(&ctx, &mut a, "All tasks");
    frame(&ctx, &mut a, vec![]);
    assert!(!has(&drawn_strings(&ctx, &mut a, size), "Open deals"));
}

#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
#[test]
fn an_agents_change_to_a_deal_waits_for_the_person_and_never_names_a_kept_account() {
    let (mut a, _) = app("hub-deal-asks");
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let save = json!({"session":1,"credential":TOKEN,"deal":{"title":"Studio rebrand","stage":"lead",
        "contact":{"account":"sample","uid":"card-zoe"},"value":"12500","currency":"EUR"}});
    let link = json!({"session":1,"credential":TOKEN,"deal":"deal-1","kind":"message","account":"sample","item":"sample:1:4:INBOX"});
    for (method, params) in [("agents.dealSave", &save), ("agents.dealLink", &link)] {
        let AgentAnswer::Asking(ticket) = a.agent_request(method, params) else { panic!("{method}: expected approval") };
        let ask = a.ui.agents.asks.iter().find(|ask| ask.ticket == ticket).unwrap();
        assert!(!ask.shown.contains(TOKEN) && ask.params.get("credential").is_none(), "{method}: the credential is shown");
        a.agent_decide(ticket, true, false);
        assert_eq!(a.agent_decisions(), vec![(ticket, Ok(serde_json::Value::Null))], "{method}");
    }
    for (method, params) in [
        ("agents.dealSave", json!({"session":1,"credential":TOKEN,"deal":{"stage":"lead"}})),
        ("agents.dealSave", json!({"session":1,"credential":"short","deal":{"title":"Rebrand"}})),
        ("agents.dealLink", json!({"session":1,"credential":TOKEN,"deal":"deal-1","kind":"note","account":"sample","item":"n"})),
    ] {
        assert!(matches!(a.agent_request(method, &params), AgentAnswer::Now(Err(_))), "{method} {params}");
    }
    // An account kept from agents: a change naming it is refused, and one waiting is taken back.
    let AgentAnswer::Asking(waiting) = a.agent_request("agents.dealLink", &link) else { panic!("expected approval") };
    a.run("options.agentsAccount", json!({"account": "sample", "on": false}));
    for (method, params) in [("agents.dealSave", &save), ("agents.dealLink", &link)] {
        assert!(matches!(a.agent_request(method, params), AgentAnswer::Now(Err(_))), "{method}");
    }
    a.agents_recheck();
    let decided = a.agent_decisions();
    assert!(matches!(&decided[..], [(t, Err(_))] if *t == waiting), "{decided:?}");
    // Not a command either.
    let AgentAnswer::Now(Err(_)) = a.agent_request("engine.execute", &json!({"command":"agents.dealSave","params":{}})) else {
        panic!("ran as a command")
    };
}

/// A deal naming an account kept from agents is unavailable to them: a change to it by its uid
/// is refused before the person is asked, though the change itself names no kept account.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
#[test]
fn an_agents_change_to_a_deal_naming_a_kept_account_is_refused_by_its_uid() {
    let (mut a, _) = app("hub-deal-kept");
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    let gallery = Deal {
        uid: "deal-gallery".into(),
        title: "Opening night".into(),
        contact: Some(mailcraft_engine::hub::Contact { account: "gallery".into(), uid: "card-1".into() }),
        ..Deal::default()
    };
    let linked = Deal {
        uid: "deal-linked".into(),
        title: "Catalogue".into(),
        links: vec![Link { kind: LinkKind::Message, account: "gallery".into(), item: "gallery:1:2:INBOX".into() }],
        ..Deal::default()
    };
    store_has(&mut a, vec![gallery, linked]);
    a.session.prefs.agents_hidden = vec!["gallery".into()];
    for uid in ["deal-gallery", "deal-linked"] {
        let save = json!({"session":1,"credential":TOKEN,"deal":{"uid":uid,"title":"Lost","stage":"lost"}});
        let link = json!({"session":1,"credential":TOKEN,"deal":uid,"kind":"task","account":"sample","item":"task-1"});
        for (method, params) in [("agents.dealSave", save), ("agents.dealLink", link)] {
            let refused = matches!(a.agent_request(method, &params), AgentAnswer::Now(Err(e)) if e == "deal unavailable");
            assert!(refused, "{method} {uid}");
        }
    }
    assert!(a.ui.agents.asks.is_empty(), "nothing asked");
    // A deal naming no kept account is asked about as before.
    let open = json!({"session":1,"credential":TOKEN,"deal":"deal-other","kind":"task","account":"sample","item":"task-1"});
    assert!(matches!(a.agent_request("agents.dealLink", &open), AgentAnswer::Asking(_)));
}
