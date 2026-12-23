//! **Memory used** under an answer, beside its sources (fork issue 190), folded: the facts the
//! answer's model was given for it, as the engine kept them with the answer (`ChatTurn::memory`:
//! those pinned in its instructions, those kept of the people its turn was about, those it
//! recalled). Each with what it's about, whose mail it came from and who wrote it, as AI
//! settings › Memory says it, and changed or forgotten from here (Undo puts a forgotten one
//! back). Said as given: the fold says that a fact given isn't thereby why the answer says what
//! it does. A fact forgotten since is counted, not shown.

use egui::{RichText, Ui};
use mailcraft_engine::memory::Fact;
use mailcraft_engine::{Chat, ChatTurn, Session};
use serde_json::json;

use crate::dialogs::{Dialog, MemoryForm};
use crate::theme::Tokens;
use crate::{Action, sizes, widgets};

/// How many, as the window writes a number.
fn count(n: usize) -> String {
    crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX))
}

/// **Memory used**, folded, for answer `turn` (turn `i` of `chat`): nothing where it was given
/// none.
pub(in crate::panes::assistant) fn show(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, (i, turn): (usize, &ChatTurn), acts: &mut Vec<Action>) {
    if turn.memory.is_empty() {
        return;
    }
    let header = RichText::new(tf!("Memory used: {n}", n = count(turn.memory.len()))).small().color(t.dim);
    egui::CollapsingHeader::new(header).id_salt(("assistant-memory-used", &chat.id, i)).show(ui, |ui| {
        let about = tl!("Given to the model with this answer. That doesn't mean the answer rests on it");
        ui.add(egui::Label::new(RichText::new(about).small().color(t.dim)).wrap());
        // Locked, or not read yet: the facts can't be named.
        let Some(book) = s.memory_shown() else {
            ui.label(RichText::new(tl!("Memory can't be read now")).small().color(t.dim));
            return;
        };
        let kept: Vec<&Fact> = turn.memory.iter().filter_map(|id| book.facts.get(id)).collect();
        let gone = turn.memory.len().saturating_sub(kept.len());
        for fact in kept {
            row(ui, s, t, fact, acts);
        }
        if gone > 0 {
            ui.add_space(sizes::GAP_S / 2.0);
            ui.label(RichText::new(tf!("Forgotten since: {n}", n = count(gone))).small().color(t.faint));
        }
    });
}

/// A fact given: what it says, where it came from, and its buttons, each named with the fact
/// for a screen reader.
fn row(ui: &mut Ui, s: &Session, t: &Tokens, fact: &Fact, acts: &mut Vec<Action>) {
    ui.add_space(sizes::GAP_S / 2.0);
    ui.add(egui::Label::new(RichText::new(&fact.text).small().color(t.text)).wrap());
    ui.add(egui::Label::new(RichText::new(crate::backstage::memory_said_of(s, fact)).small().color(t.dim)).wrap());
    ui.horizontal_wrapped(|ui| {
        let change = ui.small_button(tl!("Change…"));
        widgets::named(ui, &change, &format!("{}: {}", fact.text, tl!("Change…")), true, None);
        if change.clicked() {
            acts.push(Action::Dialog(Dialog::Memory(Box::new(MemoryForm::of(fact)))));
        }
        let forget = ui.small_button(tl!("Forget"));
        widgets::named(ui, &forget, &format!("{}: {}", fact.text, tl!("Forget")), true, None);
        if forget.clicked() {
            acts.push(Action::Run("memory.delete", json!({"id": fact.id})));
        }
    });
}
