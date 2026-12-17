//! The open commitments MailCraft's AI found in mail (`loops/commitments.rs` in the engine): what
//! the person promised, and what others owe them, each with whom it's with and when it's due.
//! A click on one shows the message it was found in. Each is kept (confirmed), marked done, or
//! said not to be one (`commitment.dismiss`, opened again from `commitment.list`); what someone
//! else owes is chased with an open loop that waits for their answer.

use egui::{RichText, Sense, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::loops::{Commitment, Owes, due_days};
use mailcraft_engine::model::dates;
use serde_json::json;

use crate::Action;
use crate::sizes::CAPTION;
use crate::theme::{self, Tokens};

/// The people named on a row, at most.
const PEOPLE_SHOWN: usize = 3;

/// Whom it's with, and when it's due: the row's second line.
fn facts(s: &Session, c: &Commitment) -> String {
    let mut said = Vec::new();
    let named = c.person.clone().filter(|p| !p.trim().is_empty());
    let people = named.unwrap_or_else(|| c.people.iter().take(PEOPLE_SHOWN).map(String::as_str).collect::<Vec<_>>().join(", "));
    if !people.is_empty() {
        said.push(tf!("With {names}", names = people));
    }
    if let Some(day) = c.due.as_deref().and_then(due_days) {
        said.push(tf!("Due {day}", day = crate::i18n::date(&dates::day_short(day, &s.clock))));
    }
    if c.loop_id.is_some() {
        said.push(tl!("Chased in an open loop").to_string());
    }
    said.join(" · ")
}

/// The commitments owed by `who`, each a row; nothing when there are none.
pub(super) fn list(s: &Session, t: &Tokens, ui: &mut Ui, items: &[Commitment], who: Owes, acts: &mut Vec<Action>) {
    for c in items.iter().filter(|c| c.who == who) {
        let id = json!({"commitment": c.id});
        let (open, act) = egui::containers::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    let r = ui.add(egui::Label::new(RichText::new(&c.what).color(t.text)).sense(Sense::click()).truncate());
                    let facts = facts(s, c);
                    if !facts.is_empty() {
                        ui.label(RichText::new(facts).font(theme::regular(CAPTION)).color(t.dim));
                    }
                    r.on_hover_text(&c.subject).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                })
                .inner
            },
            |ui| {
                // Drawn from the row's end: the first is the rightmost.
                let mut act = None;
                if ui.small_button(tl!("Not a commitment")).clicked() {
                    act = Some("commitment.dismiss");
                }
                if ui.small_button(tl!("Mark done")).clicked() {
                    act = Some("commitment.done");
                }
                if who == Owes::Them && c.loop_id.is_none() && ui.small_button(tl!("Chase with an open loop")).clicked() {
                    act = Some("commitment.chase");
                }
                if !c.confirmed && ui.small_button(tl!("Keep")).clicked() {
                    act = Some("commitment.confirm");
                }
                act
            },
        );
        if open && !c.key.is_empty() {
            acts.push(Action::Run("mail.goTo", json!({"key": c.key})));
        }
        if let Some(command) = act {
            acts.push(Action::Run(command, id));
        }
        ui.add_space(4.0);
    }
}
