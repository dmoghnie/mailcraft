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
pub(super) fn facts(s: &Session, c: &Commitment) -> String {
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

/// The least room a row keeps for its words beside its buttons: with less (a narrow pane, the
/// longer words of German), the buttons go on a line of their own under them, rather than cut
/// the commitment to a letter or two.
const WORDS_LEAST: f32 = 240.0;

/// What can be done with `c`, owed by `who`: each button's words and command, as they read.
pub(super) fn actions(c: &Commitment, who: Owes) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if !c.confirmed {
        out.push((tl!("Keep"), "commitment.confirm"));
    }
    if who == Owes::Them && c.loop_id.is_none() {
        out.push((tl!("Chase with an open loop"), "commitment.chase"));
    }
    out.push((tl!("Mark done"), "commitment.done"));
    out.push((tl!("Not a commitment"), "commitment.dismiss"));
    out
}

/// How wide `labels` are as a row of small buttons.
fn buttons_width(ui: &Ui, labels: &[(&str, &str)]) -> f32 {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let padding = ui.spacing().button_padding.x * 2.0;
    let gaps = ui.spacing().item_spacing.x * labels.len().saturating_sub(1) as f32;
    let words: f32 = labels
        .iter()
        .map(|(label, _)| ui.painter().layout_no_wrap((*label).to_string(), font.clone(), egui::Color32::PLACEHOLDER).size().x + padding)
        .sum();
    words + gaps
}

/// The commitment's words and whom it's with; whether they were clicked.
fn words(s: &Session, t: &Tokens, ui: &mut Ui, c: &Commitment) -> bool {
    ui.vertical(|ui| {
        let r = ui.add(egui::Label::new(RichText::new(&c.what).color(t.text)).sense(Sense::click()).truncate());
        let facts = facts(s, c);
        if !facts.is_empty() {
            ui.label(RichText::new(facts).font(theme::regular(CAPTION)).color(t.dim));
        }
        r.on_hover_text(&c.subject).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    })
    .inner
}

/// The commitments owed by `who`, each a row; nothing when there are none.
pub(super) fn list(s: &Session, t: &Tokens, ui: &mut Ui, items: &[Commitment], who: Owes, acts: &mut Vec<Action>) {
    for c in items.iter().filter(|c| c.who == who) {
        let id = json!({"commitment": c.id});
        let actions = actions(c, who);
        let pressed = |ui: &mut Ui, (label, command): &(&'static str, &'static str)| ui.small_button(*label).clicked().then_some(*command);
        let (open, act) = if ui.available_width() - buttons_width(ui, &actions) >= WORDS_LEAST {
            egui::containers::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| words(s, t, ui, c),
                // Drawn from the row's end: the last is the rightmost.
                |ui| actions.iter().rev().fold(None, |act, a| pressed(ui, a).or(act)),
            )
        } else {
            let open = words(s, t, ui, c);
            let act = ui.horizontal_wrapped(|ui| actions.iter().fold(None, |act, a| pressed(ui, a).or(act))).inner;
            (open, act)
        };
        if open && !c.key.is_empty() {
            acts.push(Action::Run("mail.goTo", json!({"key": c.key})));
        }
        if let Some(command) = act {
            acts.push(Action::Run(command, id));
        }
        ui.add_space(4.0);
    }
}
