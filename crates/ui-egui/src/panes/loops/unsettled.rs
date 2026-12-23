//! A loop whose message may or may not have gone (fork issue 191): what's said of it, and the
//! three things the person can do, wherever the loop shows (its card, its conversation's mail,
//! the chat it works in). **Check sending status** looks in Sent Items again; where no copy is
//! there, **It went** and **It didn't go** take the person's word (`loop.checkSend`). Until one
//! of them settles it, nothing more is sent for the loop.

use egui::{RichText, Ui};
use serde_json::json;

use crate::Action;
use crate::sizes::CAPTION;
use crate::theme::{self, Tokens};

/// Why nothing more happens, then the buttons that settle it, for loop `id`.
pub(crate) fn show(ui: &mut Ui, t: &Tokens, id: &str, acts: &mut Vec<Action>) {
    let said = tl!("It isn't known whether its message went. Nothing more is sent, and MailCraft's AI isn't asked again here, until that's settled");
    ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.warn)).wrap());
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Check sending status")).on_hover_text(tl!("Looks for its copy in Sent Items again")).clicked() {
            acts.push(Action::Run("loop.checkSend", json!({"loop": id})));
        }
        if ui.button(tl!("It went")).on_hover_text(tl!("The loop waits for a reply, and the message counts as sent")).clicked() {
            acts.push(Action::Run("loop.checkSend", json!({"loop": id, "went": true})));
        }
        if ui.button(tl!("It didn't go")).on_hover_text(tl!("The send is forgotten, and the loop goes back to work")).clicked() {
            acts.push(Action::Run("loop.checkSend", json!({"loop": id, "went": false})));
        }
    });
}
