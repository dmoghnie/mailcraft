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

/// Fork issue 237: the store opened by itself while its backup was offered (what stopped it had
/// passed), and the offer stayed up, still saying the store can't open here. It is withdrawn, up
/// or still waiting behind another dialog, with a choice to restore the desktop hasn't taken
/// yet, and the window says the store opened.
#[test]
fn an_offer_is_withdrawn_when_the_store_opens() {
    let (mut a, _) = app("moved-in-withdrawn");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    let last = |a: &MailApp| a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    // Up.
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherMachine), Some(NOW - 3600));
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AgentStoreBackup { .. })));
    a.agent_store_opened(true);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
        assert!(a.ui.dialog.is_none(), "withdrawn, and not offered again");
    }
    assert_eq!(last(&a), "Agent storage opened after all: there's nothing to restore.");
    assert!(!a.take_agent_store_carry_on());
    // Waiting behind another dialog: it never comes up.
    a.ui.dialog = Some(Dialog::AutoArchiveDue);
    a.agent_store_unavailable(None, Some(NOW));
    frame(&ctx, &mut a, vec![]);
    a.agent_store_opened(false);
    assert!(matches!(a.ui.dialog, Some(Dialog::AutoArchiveDue)), "another dialog stays");
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    assert_eq!(last(&a), "Agent storage opened after all: there's nothing to restore.");
    // Restore chosen a moment before it opened: nothing is carried on.
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherMachine), Some(NOW));
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Restore from backup");
    frame(&ctx, &mut a, vec![]);
    a.agent_store_opened(true);
    assert!(!a.take_agent_store_carry_on(), "the open store isn't set aside for its backup");
    // No offer, only said to be off or slow to start: said to be open. Nothing said before, nothing now.
    a.agent_store_starting();
    a.agent_store_opened(true);
    assert_eq!(last(&a), "Agent storage is open now.");
    let said = a.session.notices.len();
    a.agent_store_opened(false);
    assert_eq!(a.session.notices.len(), said, "an ordinary start says nothing");
}

/// Fork issue 237: the offer names the backup there is beside the store now, the one Restore
/// would carry on from, not the one there when it first asked; with none left, it's withdrawn.
#[test]
fn the_offer_names_the_backup_there_is_now() {
    let (mut a, _) = app("moved-in-backup-now");
    let ctx = egui::Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    // As the offer says it.
    let when = |a: &MailApp, made: i64| {
        let when = crate::i18n::date(&mailcraft_engine::model::dates::when_text(made, &a.session.clock)).to_string();
        format!("a backup of agent storage, made {when}.")
    };
    let (first, second) = (NOW - 30 * 86_400, NOW - 2 * 86_400);
    assert_ne!(when(&a, first), when(&a, second));
    // Still waiting behind another dialog: it comes up naming the newer one.
    a.ui.dialog = Some(Dialog::AutoArchiveDue);
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherVersion), Some(first));
    frame(&ctx, &mut a, vec![]);
    a.agent_store_backup_now(Some(second));
    assert!(matches!(a.ui.dialog, Some(Dialog::AutoArchiveDue)), "another dialog stays as it is");
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AgentStoreBackup { refusal: Some(AgentStoreRefusal::OtherVersion), made }) if made == second));
    // Up: what it says changes with the backup.
    a.agent_store_backup_now(Some(first));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    assert!(has(&text, &when(&a, first)) && !has(&text, &when(&a, second)), "{text:?}");
    a.agent_store_backup_now(Some(second));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    assert!(has(&text, &when(&a, second)) && !has(&text, &when(&a, first)), "{text:?}");
    // No backup left: nothing to offer, up or waiting.
    a.agent_store_backup_now(None);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    a.ui.dialog = Some(Dialog::AutoArchiveDue);
    a.agent_store_unavailable(Some(AgentStoreRefusal::OtherVersion), Some(first));
    a.agent_store_backup_now(None);
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    // With no offer, it changes nothing.
    a.agent_store_backup_now(Some(second));
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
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
    a.kept_elsewhere(Vec::new(), Vec::new(), 0);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none());
    // Another dialog open first: the list waits for it.
    a.ui.dialog = Some(Dialog::AutoArchiveDue);
    a.kept_elsewhere(vec!["riley@studio.example".into()], vec!["Cloud model".into()], 0);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::AutoArchiveDue)));
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::SignInAgain { .. })));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    for line in ["Sign in again on this computer", "riley@studio.example", "Cloud model", "Accounts", "AI models and MCP servers"] {
        assert!(has(&text, line), "{line} isn't shown: {text:?}");
    }
    assert!(!has(&text, "AI chats"), "no chat locked: {text:?}");
    click_named(&ctx, &mut a, "Close");
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "said once");
}

/// Chats sealed with the other computer's key (gap 41) are said, with what's to be done: nothing
/// to give again, they open only there or are deleted. Said even when nothing else is missing.
#[test]
fn the_window_says_how_many_chats_are_locked_by_another_computers_key() {
    let (mut a, _) = app("moved-in-chats");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    frame(&ctx, &mut a, vec![]);
    a.kept_elsewhere(Vec::new(), Vec::new(), 2);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::SignInAgain { chats: 2, .. })));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    for line in ["AI chats", "Locked chats: 2", "They're encrypted with that computer's key"] {
        assert!(has(&text, line), "{line} isn't shown: {text:?}");
    }
    assert!(!has(&text, "AI models and MCP servers"), "{text:?}");
}

fn afresh_text(aside: &str) -> String {
    format!(
        "Agent storage couldn't open its files and had no backup to carry on from, so it started again, empty. Its old folder is kept at {aside}."
    )
}

/// A window drawn, a screen reader's view of it on, for the bar's buttons to be clicked.
fn drawn_window(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    // The first frame only takes the fonts.
    frame(&ctx, &mut a, vec![]);
    (a, ctx)
}

/// Fork issue 79: where a store set aside for a new one is kept is said in a bar over the panes
/// that stays until dismissed. A notice in the corner was replaced by the next one, maybe before
/// it was read, and the store had been told it was seen: the folder was never said again.
#[test]
fn a_folder_set_aside_stays_on_screen_whatever_notices_come_until_dismissed() {
    let (mut a, ctx) = drawn_window("moved-in-afresh");
    // Told while the window isn't drawn, the same folder twice, with the store's carrying on.
    a.agent_store_started_afresh("/data/agent-store-set-aside-1");
    a.agent_store_started_afresh("/data/agent-store-set-aside-2");
    a.agent_store_started_afresh("/data/agent-store-set-aside-1");
    a.agent_store_carried_on(None, false);
    assert!(a.take_agent_store_afresh_dismissed().is_empty(), "nothing dismissed");
    let first = afresh_text("/data/agent-store-set-aside-1");
    // Another notice comes right after: it takes the corner, and the bar stays.
    a.session.notice("Sent.", false);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.ui.toast.as_ref().map(|toast| toast.0.as_str()), Some("Sent."));
    let text = drawn_strings(&ctx, &mut a, SIZE);
    assert!(has(&text, &first), "{text:?}");
    assert!(!has(&text, &afresh_text("/data/agent-store-set-aside-2")), "one at a time: {text:?}");
    assert!(a.take_agent_store_afresh_dismissed().is_empty(), "on screen isn't dismissed");
    // Nor is the folder opened.
    click_named(&ctx, &mut a, "Open folder");
    frame(&ctx, &mut a, vec![]);
    assert!(a.take_agent_store_afresh_dismissed().is_empty());
    assert!(has(&drawn_strings(&ctx, &mut a, SIZE), &first));

    // Dismissed: the store is told once, and the next folder takes the bar.
    click_named(&ctx, &mut a, "Dismiss");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.take_agent_store_afresh_dismissed(), vec!["/data/agent-store-set-aside-1".to_owned()]);
    assert!(a.take_agent_store_afresh_dismissed().is_empty(), "once");
    let text = drawn_strings(&ctx, &mut a, SIZE);
    assert!(!has(&text, &first), "{text:?}");
    let second = afresh_text("/data/agent-store-set-aside-2");
    assert!(has(&text, &second), "{text:?}");
    // The store says the first again before it has heard (its connection made again): it
    // isn't put back up.
    a.agent_store_started_afresh("/data/agent-store-set-aside-1");
    assert_eq!(a.agent_store_afresh_owed(), ["/data/agent-store-set-aside-2".to_owned()]);
    click_named(&ctx, &mut a, "Dismiss");
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.take_agent_store_afresh_dismissed(), vec!["/data/agent-store-set-aside-2".to_owned()]);
    assert!(a.agent_store_afresh_owed().is_empty());
    assert!(!has(&drawn_strings(&ctx, &mut a, SIZE), &second), "gone once dismissed");
}

/// Not dismissed, a folder is owed still: the store says it again at the next start, and the
/// bar is back.
#[test]
fn a_folder_set_aside_not_dismissed_is_back_after_a_restart() {
    let (mut a, ctx) = drawn_window("moved-in-afresh-restart");
    a.agent_store_started_afresh("/data/agent-store-set-aside-1");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(has(&drawn_strings(&ctx, &mut a, SIZE), &afresh_text("/data/agent-store-set-aside-1")));
    assert!(a.take_agent_store_afresh_dismissed().is_empty());
    drop(a);

    let (mut a, ctx) = drawn_window("moved-in-afresh-restarted");
    a.agent_store_started_afresh("/data/agent-store-set-aside-1");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, SIZE), &afresh_text("/data/agent-store-set-aside-1")));
    assert!(a.take_agent_store_afresh_dismissed().is_empty());
}

/// With the activity list full, the bar still says it.
#[test]
fn a_folder_set_aside_is_said_with_the_activity_list_full() {
    let (mut a, ctx) = drawn_window("moved-in-afresh-full");
    for n in 0..60 {
        a.session.notice(format!("Notice {n}."), false);
    }
    frame(&ctx, &mut a, vec![]);
    a.agent_store_started_afresh("/data/agent-store-set-aside-1");
    frame(&ctx, &mut a, vec![]);
    assert!(has(&drawn_strings(&ctx, &mut a, SIZE), &afresh_text("/data/agent-store-set-aside-1")));
}
