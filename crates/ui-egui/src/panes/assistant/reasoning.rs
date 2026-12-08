//! What the model thought before it answered: as it comes, the end of it in a box of its own
//! that keeps its place, with how long it has been thinking; once answered, folded under how
//! long the step took. An answer that is all thinking says so, with its model's settings a
//! click away, since the generic note about the longest answer doesn't say what to change.

use egui::{RichText, Ui};
use mailcraft_engine::{AiProfile, Chat, ChatTurn};

use crate::app::importing::duration;
use crate::dialogs::{AiModelForm, Dialog};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The most of the thinking shown while it comes, in characters: its end.
const COMING_SHOWN: usize = 4000;
/// The tallest the thinking's box grows as it comes, and once answered, in points.
const COMING_HEIGHT: f32 = 140.0;
const FOLDED_HEIGHT: f32 = 280.0;

/// Whether `turn` is an answer that is all thinking: cut short at its longest answer, with
/// nothing said and no tool called.
pub(super) fn all_thinking(turn: &ChatTurn) -> bool {
    turn.cut && turn.turn.text.trim().is_empty() && turn.turn.calls.is_empty() && !turn.thinking.trim().is_empty()
}

/// How long answer `i` of `chat` took: from the turn before it to it, when both say when.
fn took(chat: &Chat, i: usize) -> Option<i64> {
    let before = chat.turns.get(i.checked_sub(1)?)?.at;
    let at = chat.turns.get(i)?.at;
    (before > 0 && at >= before).then(|| at.saturating_sub(before))
}

/// Seconds as a time taken ("42 s", "3 min").
pub(super) fn said(seconds: i64) -> String {
    duration(u64::try_from(seconds).unwrap_or(0).saturating_mul(1000))
}

/// Answer `i`'s thinking, folded under how long the step took: open, and its trouble said,
/// when the answer is all thinking (`model`: the chat's, whose settings fix it).
pub(super) fn finished(ui: &mut Ui, t: &Tokens, chat: &Chat, i: usize, turn: &ChatTurn, model: Option<&AiProfile>, acts: &mut Vec<Action>) {
    let thinking = turn.thinking.trim();
    if thinking.is_empty() {
        return;
    }
    let all = all_thinking(turn);
    let head = match took(chat, i) {
        Some(s) => tf!("Reasoning · {time}", time = said(s)),
        None => tl!("Reasoning").to_string(),
    };
    egui::CollapsingHeader::new(RichText::new(head).small().color(t.dim)).id_salt(("assistant-thought", &chat.id, i)).default_open(all).show(
        ui,
        |ui| {
            boxed(ui, t, ("assistant-thought-box", &chat.id, i), FOLDED_HEIGHT, false, thinking);
        },
    );
    if all {
        spent_thinking(ui, t, model, acts);
    }
}

/// The thinking as it comes, with how long it has been going (`since`, the turn it answers;
/// `now`, the session's time).
pub(super) fn coming(ui: &mut Ui, t: &Tokens, chat: &Chat, thinking: &str, now: i64) {
    let since = chat.turns.last().map_or(0, |turn| turn.at);
    ui.horizontal(|ui| {
        ui.spinner();
        let doing = match since {
            s if s > 0 && now >= s => tf!("Thinking… {time}", time = said(now.saturating_sub(s))),
            _ => tl!("Thinking…").to_string(),
        };
        ui.label(RichText::new(doing).small().color(t.dim));
    });
    let thinking = thinking.trim();
    let from = thinking.char_indices().rev().nth(COMING_SHOWN).map_or(0, |(i, _)| i);
    boxed(ui, t, ("assistant-thinking-box", &chat.id), COMING_HEIGHT, true, thinking.get(from..).unwrap_or_default());
}

/// `text` in a faint box at most `height` tall, scrolled, kept at its end when `follow`.
fn boxed(ui: &mut Ui, t: &Tokens, id: impl std::hash::Hash + std::fmt::Debug, height: f32, follow: bool, text: &str) {
    egui::Frame::new().fill(t.hover).corner_radius(4).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(id).max_height(height).auto_shrink([false, true]).stick_to_bottom(follow).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).small().color(t.dim)).wrap().selectable(true));
        });
    });
}

/// An answer that is all thinking: what happened, what fixes it, and the model's settings.
fn spent_thinking(ui: &mut Ui, t: &Tokens, model: Option<&AiProfile>, acts: &mut Vec<Action>) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        icons::paint(ui.painter(), r, Icon::Warning, t.warn);
        let note = tl!("It spent its whole answer thinking, and wrote nothing. In its settings, set Thinking to Low, or raise its longest answer.");
        ui.label(RichText::new(note).small().color(t.dim));
    });
    if let Some(p) = model
        && widgets::tool_button(ui, Icon::Gear, tf!("Change {model}", model = p.name).as_str(), t, true).clicked()
    {
        acts.push(Action::Dialog(Dialog::AiModel(Box::new(AiModelForm::of(p)))));
    }
}
