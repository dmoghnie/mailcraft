//! UI tests: the business hub's deals. Tasks lists the open ones (Deals, in its side pane) where
//! the agents' store keeps them, each opening the conversation and the task it links to; a deal
//! is made, changed and closed in its form; an agent's change to one waits for the person, its
//! credential kept out of what's shown, and one naming an account kept from agents is refused.

use super::*;
use crate::AgentAnswer;
use mailcraft_engine::hub::{Deal, HubWrite, Link, LinkKind, Stage};

const TOKEN: &str = "00000000-0000-0000-0000-000000000002";
const STORYBOARD: &str = "Storyboard review on Thursday";

/// The store answers the window's batch with `deals`, and keeps what the window sends after it
/// (a conversation's Message-ID learnt as they come).
fn store_has(a: &mut MailApp, deals: Vec<Deal>) {
    if let Some(request) = a.take_hub_request() {
        request.reply.send(Ok(deals)).ok().unwrap();
    }
    for _ in 0..3 {
        let Some(request) = a.take_hub_request() else { return };
        assert!(request.writes.iter().all(|w| matches!(w, HubWrite::Follow { .. })), "only what's followed: {:?}", request.writes);
        request.reply.send(Ok(a.session.hub.deals().to_vec())).ok().unwrap();
    }
    panic!("answered, still more to send");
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
            Link { kind: LinkKind::Message, account: "sample".into(), item: story.clone(), message_id: None },
            Link::task("sample", "task-stage@sample.mailcraft"),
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
        links: vec![Link { kind: LinkKind::Message, account: "gallery".into(), item: "gallery:1:2:INBOX".into(), message_id: None }],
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

/// The deal form (gap 43): New deal opens it in Tasks › Deals, offering the newest messages to
/// link; it's drawn in light, dark and German; Save makes the deal through `hub.save`, the
/// change the AI's are on their way to the store; a deal's title opens it again, and closing it
/// as won moves it to Closed deals, with Undo that opens it again.
#[test]
fn a_deal_is_made_changed_and_closed_in_its_form() {
    use crate::pim_dialogs::DealForm;
    let (mut a, _) = app("hub-deal-form");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    a.run("view.tasks", json!({}));
    store_has(&mut a, Vec::new());
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deals");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, size), "No open deals. Add one with New deal"));
    click_named(&ctx, &mut a, "New deal");
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::Deal(form)) = &a.ui.dialog else { panic!("the form opens: {:?}", a.ui.dialog.is_some()) };
    assert!(form.uid.is_none() && form.offered.iter().any(|m| m.subject == STORYBOARD), "the newest messages offered");

    // Filled in as a person fills it in: the person, a task and the conversation picked.
    let story = form.offered.iter().find(|m| m.subject == STORYBOARD).cloned().unwrap();
    let zoe = a.session.people("Zoe").first().map(|p| (p.account.to_string(), p.card.uid.clone())).unwrap();
    if let Some(Dialog::Deal(f)) = a.ui.dialog.as_mut() {
        f.title = "Storyboard revisions".into();
        f.contact = Some(zoe.clone());
        f.stage = Stage::Proposal;
        f.value = "4800".into();
        f.currency = "eur".into();
        f.next_step = "2026-12-20".into();
        f.links.push(Link::task("sample", "task-stage@sample.mailcraft"));
        f.links.push(Link { kind: LinkKind::Message, account: story.account.clone(), item: story.item.clone(), message_id: None });
    }
    // Light, dark and German: its labels, the person, what it links to.
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let shown = drawn_strings(&ctx, &mut a, size);
        let labels = ["Organisation", "Stage", "Next step", "Link a task", "Link a conversation", "Proposal"].map(|l| crate::i18n::t(l).to_string());
        crate::i18n::set_current(crate::i18n::Lang::EN);
        a.ui.language = "en".into();
        for label in labels {
            assert!(has(&shown, &label), "{lang} dark={dark}: {label}: {shown:?}");
        }
        assert!(has(&shown, "Zoe Park") && has(&shown, "Book the sound stage") && has(&shown, STORYBOARD), "{lang} dark={dark}: {shown:?}");
        if lang == "de" {
            assert!(has(&shown, "Nächster Schritt") && !has(&shown, "Next step"), "translated: {shown:?}");
        }
    }
    a.ui.dark = Some(false);
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "saved and closed: {:?}", a.ui.dialog.as_ref().map(|d| d.window_title()));
    let made = a.session.hub.deals().first().cloned().expect("made");
    assert_eq!((made.title.as_str(), made.stage, made.currency.as_deref()), ("Storyboard revisions", Stage::Proposal, Some("EUR")));
    assert_eq!(made.contact.as_ref().map(|c| (c.account.clone(), c.uid.clone())), Some(zoe));
    assert_eq!(made.links.len(), 2);
    assert!(made.links[1].message_id.is_some(), "the conversation kept with its Message-ID");
    assert!(a.session.notices.last().is_some_and(|n| n.text == "Deal added"));
    let request = a.take_hub_request().expect("on its way to the store");
    assert!(matches!(&request.writes[..], [HubWrite::Save { .. }, HubWrite::Link { .. }, HubWrite::Link { .. }]), "{:?}", request.writes);
    request.reply.send(Ok(a.session.hub.deals().to_vec())).ok().unwrap();
    frame(&ctx, &mut a, vec![]);

    // Its title opens it again; won, it's closed, and Undo opens it again.
    click_named(&ctx, &mut a, "Storyboard revisions");
    frame(&ctx, &mut a, vec![]);
    match a.ui.dialog.as_mut() {
        Some(Dialog::Deal(f)) if f.uid.as_deref() == Some(made.uid.as_str()) => f.stage = Stage::Won,
        _ => panic!("its form opens"),
    }
    click_named(&ctx, &mut a, "Save");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.hub.deal(&made.uid).map(|d| d.stage), Some(Stage::Won));
    assert!(a.session.notices.last().is_some_and(|n| n.text == "Deal closed as won") && a.ui.toast_undo.is_some(), "said, with Undo");
    let shown = drawn_strings(&ctx, &mut a, size);
    assert!(!has(&shown, "Storyboard revisions"), "not open any more");
    click_named(&ctx, &mut a, "Closed deals");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, size), "Storyboard revisions"), "kept, closed");
    a.run("edit.undo", json!({}));
    assert_eq!(a.session.hub.deal(&made.uid).map(|d| d.stage), Some(Stage::Proposal), "opened again");
    assert!(matches!(DealForm::open(&a.session, &made.uid), Some(f) if f.stage == Stage::Proposal));
}

/// A conversation whose message is nowhere in its account (its folder read again under another
/// UIDVALIDITY since, and no Message-ID to find it by) is said to be gone, and doesn't open.
#[test]
fn a_conversation_whose_message_is_gone_is_said_so() {
    let (mut a, _) = app("hub-deal-gone");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = windows::layout::SIZE.with(std::cell::Cell::get);
    a.run("view.tasks", json!({}));
    let gone = Deal {
        uid: "deal-1".into(),
        title: "Poster print run".into(),
        links: vec![Link { kind: LinkKind::Message, account: "sample".into(), item: "sample:7:3:INBOX".into(), message_id: None }],
        ..Deal::default()
    };
    store_has(&mut a, vec![gone]);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Deals");
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.hub.gone("sample:7:3:INBOX"), "followed as the deals came");
    let shown = drawn_strings(&ctx, &mut a, size);
    assert!(has(&shown, "A conversation no longer there"), "{shown:?}");
    assert!(named(&ctx, &mut a, size).iter().any(|n| n.label.as_deref() == Some("A conversation no longer there") && n.disabled), "it doesn't open");
}
