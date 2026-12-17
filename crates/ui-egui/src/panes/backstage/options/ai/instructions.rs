//! Options' standing instructions (AI settings › Assistant): what the person tells MailCraft's
//! AI once, for every account and for each account's mail, kept as it's left. The engine reads
//! them when first wanted (they're sealed with the chats' key): until then, this card asks it to.

use super::*;
use mailcraft_engine::STANDING_MOST;

pub(in crate::panes::backstage::options) fn instructions(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let about = tl!(
        "Told first to MailCraft's AI in every chat, automation and message it writes for you. An account's own go only to models allowed its mail"
    );
    card(ui, t, tl!("Standing instructions"), Some(about), |ui| {
        if s.standing_locked() {
            ui.label(RichText::new(tl!("Locked: their key isn't in this computer's keychain")).color(t.danger));
            return;
        }
        let Some(kept) = s.standing_read() else {
            acts.push(Action::Run("ai.instructions", json!({})));
            ui.spinner();
            return;
        };
        let every = tl!("For every account");
        text_row(ui, t, Row { first: true, label: every, id: "ai-standing", saved: &kept.everywhere, account: None }, acts);
        for a in &s.accounts {
            let id = a.config.id.as_str();
            let name = if a.config.email.is_empty() { a.config.name.as_str() } else { a.config.email.as_str() };
            let saved = kept.accounts.get(id).map_or("", String::as_str);
            text_row(ui, t, Row { first: false, label: name, id, saved, account: Some(id) }, acts);
        }
    });
}

/// One box of instructions: its label, its id among the boxes, what's kept, and the account
/// it's for (none: every account).
struct Row<'a> {
    first: bool,
    label: &'a str,
    id: &'a str,
    saved: &'a str,
    account: Option<&'a str>,
}

/// A box kept as it's left: changed, `ai.setInstructions` keeps it.
fn text_row(ui: &mut Ui, t: &Tokens, row: Row<'_>, acts: &mut Vec<Action>) {
    setting(ui, t, row.first, row.label, None, |ui| {
        let id = egui::Id::unique(("ai-standing", row.id));
        let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| row.saved.to_string());
        let edit = crate::widgets::text_area(&mut text).hint_text(tl!("None")).desired_width(320.0).desired_rows(3).char_limit(STANDING_MOST);
        let r = ui.add(edit);
        if r.lost_focus() && text.trim() != row.saved {
            let mut v = json!({"text": text.trim()});
            if let Some(a) = row.account {
                v["account"] = json!(a);
            }
            acts.push(Action::Run("ai.setInstructions", v));
        }
        // Kept while it's typed in; what's saved shows again after.
        if r.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, text));
        } else {
            ui.data_mut(|d| d.remove::<String>(id));
        }
    });
}
