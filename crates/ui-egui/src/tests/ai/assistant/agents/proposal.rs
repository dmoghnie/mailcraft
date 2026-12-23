//! The card of an agent MailCraft's AI proposes in a chat (issue #236, design 6.5): a card of
//! its own, saying the agent part by part (its name, what it's for, when it runs and the model
//! it asks, what it reads and that nothing is granted, its instructions folded), in the
//! window's language, with Approve, Decline and Review first, and never "Always allow this".
//! Approved, the agent is made with nothing granted; Review first opens its editor filled in,
//! and saving there makes it with what the person changed and granted, and settles the card.

use super::*;
use crate::Dialog;
use mailcraft_engine::blueprints::{AgentOrigin, Grants};

/// A window tall enough for the whole editor.
fn tall() {
    windows::layout::SIZE.with(|s| s.set(egui::vec2(1280.0, 1400.0)));
}

/// A chat whose model proposed the agent "Invoices", with a schedule: the chat.
fn proposed(ctx: &egui::Context, a: &mut MailApp) -> String {
    a.run("assistant.send", json!({"text": "Make me an agent that files invoices each weekday morning"}));
    let chat = a.ui.assistant.chat.clone().expect("the chat begun");
    let invoices = json!({"name": "Invoices", "about": "Files invoices, says which are unpaid", "instructions": "File each invoice by its sender.",
        "schedule": {"cron": "0 9 * * 1-5", "job": "File the invoices that came in"}});
    answers(a, &chat, "", &[("propose_agent", invoices)]);
    settle(ctx, a);
    chat
}

#[test]
fn a_proposed_agent_has_a_card_of_its_own_and_approve_makes_it_with_nothing_granted() {
    let (mut a, ctx) = ready_agents("agents-proposal-card");
    proposed(&ctx, &mut a);
    let t = texts(&ctx, &mut a);
    // Each part on a line of its own, never the one long line.
    for said in [
        "Create the agent “Invoices”",
        "Needs your approval",
        "Files invoices, says which are unpaid",
        "Runs: At 09:00 on weekdays, to do “File the invoices that came in” · Local · local",
        "Reads no mail · No grants yet",
        "Instructions",
    ] {
        assert!(t.iter().any(|x| x == said), "{said}: {t:?}");
    }
    assert!(!has(&t, "Its instructions: ") && !has(&t, "File each invoice by its sender."), "its instructions are folded: {t:?}");
    for button in ["Approve", "Decline", "Review first"] {
        assert!(has(&t, button), "{button}: {t:?}");
    }
    assert!(!has(&t, "Always allow this"), "never made unasked: {t:?}");
    // Unfolded, they're read whole.
    click_named(&ctx, &mut a, "Instructions");
    settle(&ctx, &mut a);
    assert!(has(&texts(&ctx, &mut a), "File each invoice by its sender."));
    // In German, its words and its schedule's are German; what the model wrote stays as written.
    a.ui.language = "de".into();
    settle(&ctx, &mut a);
    let german = texts(&ctx, &mut a);
    a.ui.language = "en".into();
    settle(&ctx, &mut a);
    for said in [
        "Den Agenten „Invoices“ erstellen",
        "Um 09:00, montags bis freitags",
        "Noch nichts freigegeben",
        "Erst prüfen",
        "File each invoice by its sender.",
    ] {
        assert!(has(&german, said), "{said}: {german:?}");
    }
    assert_eq!(a.session.agents().len(), 2, "nothing made before it's approved: the Assistant and the automation's");
    click_named(&ctx, &mut a, "Approve");
    settle(&ctx, &mut a);
    let made = a.session.agents().into_iter().find(|x| x.name == "Invoices").expect("made once approved");
    assert_eq!(made.grants, Grants::default(), "with nothing granted");
    assert!(
        a.session.ai.assistant.automations().iter().any(|x| x.name == "Invoices" && x.agent.as_deref() == Some(made.id.as_str())),
        "its schedule is its trigger"
    );
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Create the agent “Invoices”") && !has(&t, "Review first") && !has(&t, "Approve"), "decided: its buttons are gone: {t:?}");
}

/// Review first opens the agent's editor filled in with what was proposed, its schedule said
/// where its triggers go. Saved there, with what the person changed and granted, the agent is
/// made from that card, its schedule kept as its trigger, and the card is settled.
#[test]
fn review_first_opens_the_editor_filled_in_and_saving_settles_the_card() {
    let (mut a, ctx) = ready_agents("agents-proposal-review");
    tall();
    a.run("ai.webFetch", json!({"on": true}));
    let chat = proposed(&ctx, &mut a);
    click_named(&ctx, &mut a, "Review first");
    settle(&ctx, &mut a);
    let Some(Dialog::Agent(f)) = a.ui.dialog.as_mut() else { panic!("the agent's editor: {:?}", a.ui.dialog) };
    assert_eq!((f.id.as_deref(), f.name.as_str(), f.about.as_str()), (None, "Invoices", "Files invoices, says which are unpaid"));
    assert_eq!(f.instructions, "File each invoice by its sender.");
    assert!(f.proposal.as_ref().is_some_and(|(c, _)| *c == chat) && !f.web && f.accounts.these.is_empty(), "nothing granted, nothing ticked");
    let t = drawn_strings(&ctx, &mut a, size());
    assert!(has(&t, "New agent") && has(&t, "Runs: At 09:00 on weekdays, to do “File the invoices that came in”"), "{t:?}");
    assert_eq!(a.session.agents().len(), 2, "nothing made by opening it");
    // The person changes it and grants the web, then saves.
    let Some(Dialog::Agent(f)) = a.ui.dialog.as_mut() else { panic!("the agent's editor") };
    f.name = "Invoice filer".into();
    f.web = true;
    f.accounts.these.insert("sample".into());
    click_named(&ctx, &mut a, "Save");
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "saved: {:?}", a.ui.dialog);
    let made = a.session.agents().into_iter().find(|x| x.name == "Invoice filer").expect("made as changed");
    assert_eq!(made.origin, AgentOrigin::Card { chat: chat.clone() });
    assert!(made.grants.web && made.accounts.has(&"sample".to_string()), "what the person granted in the editor");
    let triggers = a.session.ai.assistant.automations();
    assert!(triggers.iter().any(|x| x.name == "Invoice filer" && x.agent.as_deref() == Some(made.id.as_str())), "its schedule is its trigger");
    // The card is settled: nothing waits, and its buttons are gone.
    assert!(a.session.review_waiting().is_empty(), "nothing waits");
    let t = texts(&ctx, &mut a);
    assert!(has(&t, "Create the agent “Invoices”") && has(&t, "Done") && !has(&t, "Review first"), "{t:?}");
}

/// In Waiting for you, with another chat shown, a proposed agent is a row saying its name that
/// opens its chat: read on its card, never allowed or ticked from the list.
#[test]
fn in_waiting_for_you_a_proposed_agent_is_opened_on_its_card() {
    let (mut a, ctx) = ready_agents("agents-proposal-rail");
    let chat = proposed(&ctx, &mut a);
    a.ui.assistant.expanded = true;
    a.run("assistant.send", json!({"text": "Read the agenda"}));
    settle(&ctx, &mut a);
    assert_ne!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "another chat is shown");
    let t = texts(&ctx, &mut a);
    assert!(t.iter().any(|x| x == "Create the agent “Invoices”"), "its row, by its name: {t:?}");
    assert!(!has(&t, "Its instructions: ") && !has(&t, "No grants yet"), "the rest is on its card: {t:?}");
    let all = named(&ctx, &mut a, size());
    let is = |n: &str| all.iter().any(|x| x.name() == Some(n));
    assert!(is("Open the chat") && !is("Allow") && !is("Approve"), "opened, never allowed from the list");
    assert!(!all.iter().any(|x| x.role == Role::CheckBox && x.name().is_some_and(|n| n.contains("Invoices"))), "never ticked with others");
    click_named(&ctx, &mut a, "Open the chat");
    settle(&ctx, &mut a);
    assert_eq!(a.ui.assistant.chat.as_deref(), Some(chat.as_str()), "its chat, where its card is");
    assert!(has(&texts(&ctx, &mut a), "Review first"));
}
