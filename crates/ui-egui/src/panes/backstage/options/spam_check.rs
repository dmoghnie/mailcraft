//! The spam check in Options › AI: the mail already in the Inboxes looked through by the model
//! for quick decisions, for spam that got past the server. Begun, paused, gone on with and
//! stopped here; what it found is reviewed in a dialog of its own, and nothing is moved until
//! the person chooses.

use super::ai::button;
use super::*;
use crate::dialogs::SpamCheckForm;
use mailcraft_engine::{SpamCheck, SpamCheckState};

/// The spam check's row: where it is, and what can be done with it.
pub(super) fn row(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let c = s.spam_check();
    let about = said(c);
    setting(ui, t, false, tl!("Look for spam I missed"), Some(&about), |ui| {
        let whose = tl!("Look for spam I missed");
        match c.state {
            SpamCheckState::Running => {
                if button(ui, whose, tl!("Pause"), true).clicked() {
                    acts.push(Action::Run("ai.spamCheckPause", json!({"pause": true})));
                }
                stop(ui, whose, acts);
            }
            SpamCheckState::Paused => {
                if button(ui, whose, tl!("Go on"), true).clicked() {
                    acts.push(Action::Run("ai.spamCheckPause", json!({"pause": false})));
                }
                stop(ui, whose, acts);
            }
            SpamCheckState::Off | SpamCheckState::Done | SpamCheckState::Stopped => {
                if button(ui, whose, tl!("Start looking…"), true).clicked() {
                    acts.push(Action::Dialog(Dialog::SpamCheck(Box::new(SpamCheckForm::of(s)))));
                }
            }
        }
        if !c.found.is_empty() && button(ui, whose, tl!("Review…"), true).clicked() {
            acts.push(Action::Dialog(Dialog::SpamFound(Box::default())));
        }
    });
}

fn stop(ui: &mut Ui, whose: &str, acts: &mut Vec<Action>) {
    if button(ui, whose, tl!("Stop"), true).clicked() {
        acts.push(Action::Run("ai.spamCheckStop", json!({})));
    }
}

/// Where the check is, in a line: what it does before it begins; then how many it checked,
/// how many look like spam, and why it paused.
fn said(c: &SpamCheck) -> String {
    let checked = c.passed.saturating_add(c.asked);
    let found = c.found.len();
    match c.state {
        SpamCheckState::Off => tl!(
            "The mail in your Inboxes on this computer, newest first, read by the model for quick decisions where its account's mail may go. What looks like spam waits for you; nothing is moved"
        )
        .to_string(),
        SpamCheckState::Running => tf!("Looking: {checked} checked, {found} look like spam", checked = checked, found = found),
        SpamCheckState::Paused => match &c.why {
            Some(why) => tf!("Paused after {checked} checked: {why}", checked = checked, why = why),
            None => tf!("Paused after {checked} checked", checked = checked),
        },
        SpamCheckState::Done => tf!("Done: {checked} checked, {found} look like spam", checked = checked, found = found),
        SpamCheckState::Stopped => tf!("Stopped after {checked} checked, {found} look like spam", checked = checked, found = found),
    }
}
