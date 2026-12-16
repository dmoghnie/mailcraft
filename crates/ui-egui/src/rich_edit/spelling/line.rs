//! Spelling as you type in a one-line box (the subject), as in the message's text: a word the
//! dictionary doesn't know underlined in red once it's left, and on a right-click the
//! dictionary's suggestions, Ignore all and Add to dictionary, over the box's own Cut, Copy,
//! Paste and Select all (`app::text_box_menu`, which shows them: [`line_menu_items`]).

use egui::{RichText, Ui};

use super::{Marks, Offer, TYPING_SECS, ignore_all, underline};
use crate::Action;
use crate::theme::Tokens;

/// A box's misspelled words, and when it was last typed in (the word typed then waits).
#[derive(Clone, Debug, Default)]
struct Line {
    marks: Marks,
    changed_at: f64,
}

/// What was picked in a box's right-click menu for its misspelled word, done by the box as it's
/// drawn next.
#[derive(Clone, Debug)]
enum Pick {
    /// The suggestion `to` in the place of `word`, at its characters.
    Change { range: std::ops::Range<usize>, word: String, to: String },
    /// Add to dictionary.
    Add(String),
    /// Ignore all.
    Ignore(String),
}

fn line_id(id: egui::Id) -> egui::Id {
    id.with("spelling: line")
}

fn offer_id(id: egui::Id) -> egui::Id {
    id.with("spelling: offer")
}

fn pick_id(id: egui::Id) -> egui::Id {
    id.with("spelling: pick")
}

/// The one-line box drawn as `out`, of `text`: what was picked in its menu done to it, its
/// misspelled words worked out (the one being typed left until it's left) and underlined, and
/// the one right-clicked kept for its menu. Nothing changes while `enabled` is false (the
/// message being sent).
pub(crate) fn line_marked(ui: &Ui, t: &Tokens, out: &egui::text_edit::TextEditOutput, text: &mut String, enabled: bool, acts: &mut Vec<Action>) {
    let id = out.response.id;
    let pick = ui.data_mut(|d| d.get_temp::<Pick>(pick_id(id)).inspect(|_| d.remove::<Pick>(pick_id(id))));
    if let Some(pick) = pick.filter(|_| enabled) {
        match pick {
            Pick::Change { range, word, to } => {
                // Only while the word is still where it was.
                let (a, b) = (byte(text, range.start), byte(text, range.end));
                if let (Some(a), Some(b)) = (a, b)
                    && text.get(a..b) == Some(word.as_str())
                {
                    text.replace_range(a..b, &to);
                    ui.ctx().request_repaint();
                }
            }
            Pick::Add(word) => acts.push(Action::Run("spelling.addWord", serde_json::json!({ "word": word }))),
            Pick::Ignore(word) => acts.push(ignore_all(&word)),
        }
    }
    let now = ui.input(|i| i.time);
    let mut line = ui.data(|d| d.get_temp::<Line>(line_id(id))).unwrap_or_default();
    if out.response.changed() {
        line.changed_at = now;
    }
    let typing = (out.response.has_focus() && now - line.changed_at < TYPING_SECS).then(|| out.cursor_range.map(|r| r.primary.index.0)).flatten();
    if typing.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(TYPING_SECS));
    }
    line.marks.follow(text, typing);
    underline(ui.painter(), &out.galley, out.galley_pos, &line.marks.marks, out.text_clip_rect, t.danger);
    // The word under a right-click, for the menu (none when it's spelled right).
    if out.response.hovered() && ui.input(|i| i.pointer.secondary_pressed()) {
        let offer = out.response.hover_pos().and_then(|p| {
            let at = out.galley.cursor_from_pos(p - out.galley_pos).index.0;
            Offer::at(&line.marks, text, at)
        });
        ui.data_mut(|d| match offer.filter(|_| enabled) {
            Some(o) => {
                d.insert_temp(offer_id(id), o);
            }
            None => d.remove::<Offer>(offer_id(id)),
        });
    }
    ui.data_mut(|d| d.insert_temp(line_id(id), line));
}

/// The byte character `at` of `text` starts at (its end for the one past the last).
fn byte(text: &str, at: usize) -> Option<usize> {
    text.char_indices().map(|(b, _)| b).chain(std::iter::once(text.len())).nth(at)
}

/// A right-clicked misspelled word's part of text box `target`'s menu, when it has one: its
/// suggestions, Ignore all and Add to dictionary.
pub(crate) fn line_menu_items(ui: &mut Ui, target: egui::Id) {
    let Some(offer) = ui.data(|d| d.get_temp::<Offer>(offer_id(target))) else { return };
    let mut picked = None;
    if offer.suggestions.is_empty() {
        ui.add_enabled(false, egui::Button::new(tl!("No suggestions")));
    }
    for s in &offer.suggestions {
        if ui.button(RichText::new(s).strong()).clicked() {
            picked = Some(Some(Pick::Change { range: offer.range.clone(), word: offer.word.clone(), to: s.clone() }));
        }
    }
    if ui.button(tl!("Ignore all")).clicked() {
        picked = Some(Some(Pick::Ignore(offer.word.clone())));
    }
    if ui.button(tl!("Add to dictionary")).clicked() {
        picked = Some(Some(Pick::Add(offer.word.clone())));
    }
    if let Some(pick) = picked {
        ui.data_mut(|d| {
            d.remove::<Offer>(offer_id(target));
            if let Some(p) = pick {
                d.insert_temp(pick_id(target), p);
            }
        });
        ui.memory_mut(|m| m.request_focus(target));
        ui.ctx().request_repaint();
        ui.close();
    }
    ui.separator();
}
