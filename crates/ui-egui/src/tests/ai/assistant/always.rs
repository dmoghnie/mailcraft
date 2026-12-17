//! Always allow on a chat's cards (design C): a change Undo puts back offers "Always allow this",
//! its tooltip naming what it allows from then on, and a delete never does; one made under a rule
//! says so, with Undo, and the reply's changes are undone all at once. A run arriving mail
//! started says each of its changes is asked, and offers none. Light, dark and German.

use super::chat::nodes;
use super::*;

/// The sample's first message, by its id.
fn first_id(a: &MailApp) -> String {
    a.session.list.first().map(|m| m.key.to_id()).expect("the sample's mail")
}

/// A few frames, for what was decided to show.
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

#[test]
fn a_reversible_change_offers_always_allow_this_and_a_delete_does_not() {
    let (mut a, ctx) = ready("always-card-offer");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Tidy up"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let id = first_id(&a);
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true})), ("delete_messages", json!({"ids": [id]}))]);
    settle(&ctx, &mut a);
    for (dark, lang) in [(false, "en"), (true, "en"), (false, "de")] {
        a.ui.dark = Some(dark);
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let offered = crate::i18n::t("Always allow this").to_string();
        let all = nodes(&ctx, &mut a);
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let offers: Vec<_> = all.iter().filter(|n| n.name() == Some(offered.as_str())).collect();
        assert_eq!(
            offers.len(),
            1,
            "{lang} dark={dark}: the flag's alone, not the delete's: {:?}",
            all.iter().filter_map(Named::name).collect::<Vec<_>>()
        );
    }
    a.ui.dark = Some(false);
    // What it would allow, as its tooltip and a screen reader say it.
    let offer = a.ui.assistant.review.item(&chat, "call_0").and_then(|i| i.offer.clone()).expect("an offer");
    assert_eq!(crate::panes::assistant::allowed_offer_said(&a.session, &offer), "Flagging in riley@studio.example, in chats");
    // Clicked: approved, and flagging in that account made unasked from then on.
    click_named(&ctx, &mut a, "Always allow this");
    settle(&ctx, &mut a);
    let rules = &a.session.prefs.ai.always;
    assert!(rules.iter().any(|r| r.action == mailcraft_engine::allowing::Allowable::Flag), "a rule: {rules:?}");
    let run = a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).cloned().expect("its run");
    assert_eq!(run.state, mailcraft_engine::RunState::Done);
    assert!(a.session.notices.iter().any(|n| n.text.contains("Always allowed from now on")), "said where it's listed");
}

#[test]
fn a_change_made_under_always_allow_says_so_and_the_replys_changes_are_undone_all_at_once() {
    let (mut a, ctx) = ready("always-card-made");
    a.run("assistant.pane", json!({"on": true}));
    a.session.run("assistant.allow", &json!({"action": "flag", "accounts": "all"})).unwrap();
    a.run("assistant.send", json!({"text": "Flag what matters"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let id = first_id(&a);
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    answers(&mut a, &chat, "Flagged it.", &[]);
    settle(&ctx, &mut a);
    let run = a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).cloned().expect("its run");
    assert!(run.by_always && run.state == mailcraft_engine::RunState::Done, "made unasked");
    super::chat::open_trail(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    for line in ["Done by Always allow", "1 change made", "Undo all"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    let undo = format!("Undo: {}", run.what);
    assert!(nodes(&ctx, &mut a).iter().any(|n| n.name() == Some(undo.as_str())), "its own Undo");
    click_named(&ctx, &mut a, "Undo all");
    settle(&ctx, &mut a);
    let run = a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).cloned().expect("its run");
    assert!(run.undone, "undone");
    assert!(a.session.notices.iter().any(|n| n.text == "1 change undone"), "said");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Undone") && !has(&t, "1 change made"), "{t:?}");
}

#[test]
fn a_run_arriving_mail_started_says_each_change_is_asked_and_offers_none() {
    let (mut a, ctx) = ready("always-card-mail");
    a.session.run("automation.save", &json!({"name": "Bills", "job": "File the bills", "when": {"kind": "arrives"}})).unwrap();
    let raw = b"From: Print Shop <billing@print.example>\r\nTo: riley@studio.example\r\nSubject: Invoice 42\r\nMessage-ID: <inv42@print.example>\r\n\r\nPlease pay invoice 42.\r\n";
    crate::tests::arrive(&mut a, 9_001, raw);
    a.session.tick();
    let chat = a.session.assistant_heads().first().map(|h| h.id.clone()).expect("the automation's chat");
    let id = first_id(&a);
    let write = json!({"to": "someone@elsewhere.example", "subject": "Invoice", "body": "Forwarded."});
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true})), ("write_message", write)]);
    a.act(crate::Action::OpenChat(chat.clone()));
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    for line in ["Started by an arriving message: each change is asked", "To people not on the arriving message"] {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    assert!(!has(&t, "Always allow this"), "never offered: {t:?}");
}

/// While Always allow is paused, every change is asked: no card offers "Always allow this",
/// which would add a rule that makes nothing unasked.
#[test]
fn nothing_offers_always_allow_this_while_its_paused() {
    let (mut a, ctx) = ready("always-card-paused");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.allowPause", json!({"on": true}));
    a.run("assistant.send", json!({"text": "Flag it"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let id = first_id(&a);
    answers(&mut a, &chat, "", &[("mark_messages", json!({"ids": [id], "flagged": true}))]);
    settle(&ctx, &mut a);
    assert!(a.ui.assistant.review.item(&chat, "call_0").is_some_and(|i| i.offer.is_some()), "it could be offered");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Approve") && !has(&t, "Always allow this"), "{t:?}");
    a.run("assistant.allowPause", json!({"on": false}));
    settle(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), "Always allow this"), "offered again");
}
