//! Helpers for MailCraft's AI (owner decision 13), once there's a model: whether the assistant may
//! hand parts of its work to them, on until turned off here (`ai.helpers`).

use super::*;

/// Whether the assistant may hand parts of its work to helpers (on until turned off).
pub(super) fn helpers(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let label = tl!("Helpers");
    let about = tl!(
        "The assistant may hand a part of its work to a helper, a chat of its own that answers it. Helpers read only what the chat may, can't send or approve anything, and count in the chat's reply"
    );
    setting_by(s, "ai.helpers", ui, t, false, label, Some(about), |ui| {
        let mut on = !s.prefs.ai.helpers_off;
        if crate::widgets::switch(ui, t, &mut on, label).changed() {
            acts.push(Action::Run("ai.helpers", json!({"on": on})));
        }
    });
}
