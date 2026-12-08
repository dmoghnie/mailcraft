//! UI tests: a data folder copied from another computer (issue 128). The window offers to carry
//! the agents' store on from its backup when it was refused here, and names the accounts and
//! models whose password or key this computer's keychain doesn't have.

use super::*;
use crate::AgentStoreRefusal;

const SIZE: egui::Vec2 = egui::vec2(1280., 900.);

#[test]
fn a_refused_store_with_a_backup_is_offered_it_and_the_choice_goes_to_the_desktop() {
    let (mut a, _) = app("moved-in-store");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherMachine), Some(NOW - 3600));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AgentStoreBackup { refusal: Some(AgentStoreRefusal::OtherMachine), .. })));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    assert!(has(&text, "Its files were made on a computer with a different kind of processor."), "{text:?}");
    assert!(has(&text, "nothing in it is deleted"), "{text:?}");
    assert!(!a.take_agent_store_carry_on(), "nothing chosen yet");
    click_named(&ctx, &mut a, "Restore from backup");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    assert!(a.take_agent_store_carry_on(), "the desktop is told to carry on");
    assert!(!a.take_agent_store_carry_on(), "once");
    // Carried on, the window says so, and that what was there before is kept.
    a.agent_store_carried_on(Some(NOW - 3600), true);
    let said = a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert!(said.starts_with("Agent storage carried on from its backup of ") && said.ends_with("kept beside it, set aside."), "{said}");
}

/// The offer comes up at start, unasked, maybe while the person types in another app that the
/// window just took the keys from: Enter doesn't answer it, only a click on its buttons does.
#[test]
fn the_offer_that_comes_up_by_itself_takes_no_enter() {
    let (mut a, _) = app("moved-in-store-enter");
    let ctx = egui::Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherMachine), Some(NOW - 3600));
    frame(&ctx, &mut a, vec![]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    }
    assert!(matches!(a.ui.dialog, Some(Dialog::AgentStoreBackup { .. })), "still asking");
    assert!(!a.take_agent_store_carry_on(), "nothing carried on");
}

#[test]
fn a_store_refused_without_a_backup_or_for_a_newer_version_offers_nothing() {
    let (mut a, _) = app("moved-in-no-backup");
    let ctx = egui::Context::default();
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherVersion), None);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    let said = a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    assert!(said.contains("another version of the database"), "{said}");
    // Not now puts the offer away, and nothing is carried on.
    a.agent_store_unavailable(None, Some(NOW));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AgentStoreBackup { refusal: None, .. })));
    ctx.enable_accesskit();
    click_named(&ctx, &mut a, "Not now");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    assert!(!a.take_agent_store_carry_on());
}

#[test]
fn the_window_names_what_needs_signing_in_again_once_nothing_else_is_open() {
    let (mut a, _) = app("moved-in-sign-in");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    // Nothing missing: nothing said.
    a.kept_elsewhere(Vec::new(), Vec::new());
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    // Another dialog open first: the list waits for it.
    a.ui.dialog = Some(Dialog::AutoArchiveDue);
    a.kept_elsewhere(vec!["riley@studio.example".into()], vec!["Cloud model".into()]);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AutoArchiveDue)));
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::SignInAgain { .. })));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    for line in ["Sign in again on this computer", "riley@studio.example", "Cloud model", "Accounts", "AI models and MCP servers"] {
        assert!(has(&text, line), "{line} isn't shown: {text:?}");
    }
    click_named(&ctx, &mut a, "Close");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "said once");
}
