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
    // Each card says why it's asked: nothing covers the flag; no rule can cover a delete.
    let t = texts(&ctx, &mut a);
    for why in ["No Always allow rule covers this", "Always asked: no rule can cover this"] {
        assert!(has(&t, why), "{why}: {t:?}");
    }
    // Clicked: what the rule would cover is said first, and nothing is decided or allowed yet.
    click_named(&ctx, &mut a, "Always allow this");
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    for line in
        ["From now on, without asking: Flagging in riley@studio.example, in chats", "Pause or forget the rule in AI settings › Always allowed"]
    {
        assert!(has(&t, line), "{line}: {t:?}");
    }
    let proposed = |a: &MailApp| {
        a.session.ai.assistant.chat(&chat).and_then(|c| c.run("call_0")).is_some_and(|r| r.state == mailcraft_engine::RunState::Proposed)
    };
    assert!(a.session.prefs.ai.always.is_empty() && proposed(&a), "not yet");
    // Cancel: no rule, the change still waits.
    click_named(&ctx, &mut a, "Cancel");
    settle(&ctx, &mut a);
    assert!(a.session.prefs.ai.always.is_empty() && proposed(&a), "cancelled");
    assert!(!has(&texts(&ctx, &mut a), "From now on, without asking"), "put away");
    // Again, and allowed: approved, and flagging in that account made unasked from then on.
    click_named(&ctx, &mut a, "Always allow this");
    settle(&ctx, &mut a);
    click_named(&ctx, &mut a, "Allow from now on");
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
    // Which rule made it, and the way to where it's forgotten.
    for line in ["Done by Always allow", "By your rule: Flagging in chats", "Change or forget it", "1 change made", "Undo all"] {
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

/// A document filed as a message (fork issue 228) is one card: the file with its size, the
/// folder, the source and the subject, offering Always allow, in German too. Approved, the
/// message is in the folder, and open, the reading pane says MailCraft's AI filed it.
#[test]
fn a_filing_is_a_card_naming_the_file_the_folder_and_the_source() {
    let (mut a, ctx) = ready("filing-card");
    a.run("assistant.pane", json!({"on": true}));
    a.run("assistant.send", json!({"text": "File my scanned letter"}));
    let chat = a.ui.assistant.chat.clone().unwrap();
    let sheet = json!({"name": "Statement", "format": "csv", "sheets": [{"name": "Letter", "columns": ["From"], "rows": [["American Express"]]}]});
    let item = json!({"file": "f1", "subject": "American Express statement", "date": "2026-10-09", "id": "197299"});
    let filing = json!({"folder": "Archive", "source": "PostScan Mail", "items": [item]});
    answers(&mut a, &chat, "", &[("make_file", sheet)]);
    // Its next step, the call with an id of its own (`answers` numbers each answer's from 0).
    let id = a.session.ai.assistant.asking(&chat).expect("the chat waits on its model");
    let call = AiToolCall { id: "filing".into(), name: "file_as_message".into(), input: filing };
    a.session
        .apply(MailEvent::Ai { done: AiDone::Answered { id, answer: Some(AiAnswer { calls: vec![call], ..AiAnswer::default() }), error: None } });
    settle(&ctx, &mut a);
    let cards = [
        ("en", "File Statement.csv (", ") in Archive as a message from PostScan Mail: American Express statement"),
        ("de", "Statement.csv (", ") in Archiv als Nachricht von PostScan Mail ablegen: American Express statement"),
    ];
    let language = a.ui.language.clone();
    for (lang, begins, ends) in cards {
        a.ui.language = lang.into();
        crate::i18n::set_current(crate::i18n::Lang::from_code(lang).unwrap());
        frame(&ctx, &mut a, vec![]);
        let t = texts(&ctx, &mut a);
        let buttons = ["Approve", "Decline", "Always allow this"].map(|b| crate::i18n::t(b).to_string());
        a.ui.language.clone_from(&language);
        crate::i18n::set_current(crate::i18n::Lang::EN);
        assert_eq!(buttons[0] == "Approve", lang == "en", "the window's language: {buttons:?}");
        assert!(t.iter().any(|x| x.contains(begins) && x.ends_with(ends)), "{lang}: {t:?}");
        for b in buttons {
            assert!(has(&t, &b), "{lang}: {b}: {t:?}");
        }
    }
    let offer = a.ui.assistant.review.item(&chat, "filing").and_then(|i| i.offer.clone()).expect("an offer");
    assert_eq!(crate::panes::assistant::allowed_offer_said(&a.session, &offer), "Filing documents as messages in riley@studio.example, in chats");
    click_named(&ctx, &mut a, "Approve");
    settle(&ctx, &mut a);
    let filed = a.session.folder_state("sample", "Archive").messages.iter().find(|m| m.subject == "American Express statement").cloned();
    let filed = filed.expect("filed in Archive");
    a.run("folder.open", json!({"account": "sample", "folder": "Archive"}));
    a.run("list.open", json!({"key": filed.key.to_id()}));
    settle(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Filed by MailCraft's AI from PostScan Mail on "), "{t:?}");
    assert!(has(&t, "PostScan Mail"), "its source as the sender: {t:?}");
}
