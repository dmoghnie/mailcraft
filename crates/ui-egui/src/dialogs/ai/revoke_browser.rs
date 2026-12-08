//! Asked before the internals panel's Revoke, which can't be undone: the script's pages in the
//! chat close, with what they hold, and it may no longer browse in that chat.

use super::*;

pub(in crate::dialogs) fn draw(ui: &mut Ui, chat: &str, page: u64, script: &str, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_S);
    title(ui, t, &tf!("Revoke browser access for {name}?", name = script));
    let said = tl!(
        "Its pages in this chat close now, with their sign-ins and history, and it can't use the browser in this chat again. Its pages in other chats stay open. This can't be undone."
    );
    ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
    let (ok, cancel) = danger_buttons(ui, t, "Revoke access", true);
    if ok {
        // The page it was asked on: when another tab came to the front meanwhile, nothing is revoked.
        acts.push(Action::Run("assistant.browserPane", json!({"chat":chat,"page":page,"action":"revoke"})));
        return false;
    }
    !cancel
}
