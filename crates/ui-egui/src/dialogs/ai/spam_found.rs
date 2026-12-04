//! What the spam check took for spam, newest first, each with the model's reason, for the
//! person to move to Junk or say isn't spam: each one chosen until they leave it out. Nothing
//! is moved until they choose; the list is the engine's, as it stands each frame.

use std::collections::HashSet;

use mailcraft_engine::model::dates;

use super::*;

/// The list's height at most: past it, it scrolls.
const LIST_HEIGHT: f32 = 360.0;
/// The longest subject and reason shown, in characters.
const SUBJECT_SHOWN: usize = 80;
const REASON_SHOWN: usize = 200;

/// What the dialog holds while it's open.
#[derive(Clone, Debug, Default)]
pub struct SpamFoundForm {
    /// The messages (their keys) left out of what's moved or said not to be spam.
    pub left_out: HashSet<String>,
}

pub(crate) fn draw(ui: &mut Ui, f: &mut SpamFoundForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(560.0);
    title(ui, t, tl!("Looks like spam"));
    let found = &s.spam_check().found;
    let note = if found.is_empty() {
        tl!("Nothing is waiting")
    } else {
        tl!("MailCraft's AI took these for spam. Nothing has been moved: choose what goes to Junk.")
    };
    ui.add(egui::Label::new(RichText::new(note).color(t.faint)).wrap());
    ui.add_space(6.0);
    egui::ScrollArea::vertical().max_height(LIST_HEIGHT).show(ui, |ui| {
        for m in found {
            let mut on = !f.left_out.contains(&m.id);
            let subject: String = m.subject.chars().take(SUBJECT_SHOWN).collect();
            let who = if m.from.trim().is_empty() { m.sender.as_str() } else { m.from.as_str() };
            if ui.checkbox(&mut on, RichText::new(format!("{who} · {subject}")).color(t.text)).changed() {
                if on {
                    f.left_out.remove(&m.id);
                } else {
                    f.left_out.insert(m.id.clone());
                }
            }
            let when = crate::i18n::date(&dates::list_time(m.date, &s.clock));
            let reason: String = m.reason.chars().take(REASON_SHOWN).collect();
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.add(egui::Label::new(RichText::new(format!("{} · {when} · {reason}", m.sender)).color(t.faint).small()).wrap());
            });
            ui.add_space(4.0);
        }
    });
    let chosen: Vec<&str> = found.iter().filter(|m| !f.left_out.contains(&m.id)).map(|m| m.id.as_str()).collect();
    let mut open = true;
    ui.add_space(10.0);
    button_row(ui, |ui| {
        if widgets::primary_button(ui, tl!("Move to Junk Email"), t, !chosen.is_empty()).clicked() {
            acts.push(Action::Run("ai.spamFound", json!({"ids": chosen, "junk": true})));
        }
        if ui.add_enabled(!chosen.is_empty(), egui::Button::new(tl!("Not junk"))).clicked() {
            acts.push(Action::Run("ai.spamFound", json!({"ids": chosen, "junk": false})));
        }
        if ui.button(tl!("Close")).clicked() {
            open = false;
        }
    });
    open
}
