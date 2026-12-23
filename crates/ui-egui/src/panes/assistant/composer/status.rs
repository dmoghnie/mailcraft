//! The one line that says a reply is under way, over the box to say something in: what it's
//! doing now (summing up the chat's start, thinking, answering, or the step its tools are on),
//! then its steps against its chat's own limit, how long it has worked, what it has cost where
//! its model's prices are known and how much is queued after it; and Stop. The answer as it comes
//! and the reply's trail stay in the chat: nothing there says it's working again (it said so
//! twice, a spinner in each place). The line is gone once the reply stops working, so what it
//! came to is said to a screen reader then, once ([`said_as_it_ends`]).

use egui::{Align, RichText, Ui};
use mailcraft_engine::{Chat, RunState, Session};
use serde_json::json;

use super::super::{reasoning, trail, turns};
use crate::theme::Tokens;
use crate::widgets::{self, ButtonKind};
use crate::{Action, bidi, sizes};

/// How often the time it has worked is drawn again.
const TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// The status of chat `chat`'s reply while it works (nothing once it doesn't), with Stop where
/// `stoppable` (a helper's chat answers the chat that started it: stopped from there).
pub(in crate::panes::assistant) fn show(ui: &mut Ui, s: &Session, t: &Tokens, chat: &Chat, stoppable: bool, acts: &mut Vec<Action>) {
    if !s.assistant_busy(&chat.id) {
        return;
    }
    let doing = doing(s, chat);
    let details = details(s, chat);
    let size = egui::vec2(ui.available_width(), sizes::PANE_CONTROL_H);
    ui.allocate_ui_with_layout(size, bidi::row_from_end(Align::Center), |ui| {
        if stoppable && widgets::pane_button(ui, ButtonKind::Secondary, tl!("Stop"), t, true).clicked() {
            acts.push(Action::Run("assistant.stop", json!({"chat": chat.id})));
        }
        ui.with_layout(bidi::row_from_start(Align::Center), |ui| {
            crate::progress::busy(ui, t.dim);
            let shown = ui.add(egui::Label::new(RichText::new(&doing).color(t.text)).truncate());
            // Said to a screen reader as it changes, once: not each time the clock moves.
            ui.ctx().accesskit_node_builder(shown.id, |node| {
                node.set_role(egui::accesskit::Role::Status);
                node.set_live(egui::accesskit::Live::Polite);
                node.set_label(doing.as_str());
            });
        });
    });
    if !details.is_empty() {
        ui.add(egui::Label::new(RichText::new(&details).small().color(t.dim)).truncate()).on_hover_text(&details);
    }
    ui.add_space(sizes::GAP_S / 2.0);
    ui.ctx().request_repaint_after(TICK);
}

/// How a chat's reply stands, for what's said of it as that changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::panes::assistant) enum Stood {
    Working,
    /// It proposed changes that wait for the person.
    Waits,
    Answered,
    Stopped,
    Failed,
}

impl Stood {
    fn of(s: &Session, chat: &Chat) -> Stood {
        if s.assistant_busy(&chat.id) {
            Stood::Working
        } else if chat.waits_on_person() {
            Stood::Waits
        } else if chat.error.is_some() {
            Stood::Failed
        } else if chat.turns.last().is_some_and(|turn| turn.stopped) {
            Stood::Stopped
        } else {
            Stood::Answered
        }
    }
}

/// As the reply of the chat shown stops working, what it came to is said to a screen reader,
/// once, without moving the keyboard: it waits for the person's approval, it answered, it was
/// stopped, or it couldn't be done (said at once, over what's being read). While it works the
/// status line says each step as it changes; nothing is said of a chat as it's opened, nor
/// again while it stands as it did. `was`: the chat last shown and how it stood.
pub(in crate::panes::assistant) fn said_as_it_ends(ui: &Ui, s: &Session, was: &mut Option<(String, Stood)>, chat: &Chat) {
    let now = Stood::of(s, chat);
    let worked = was.as_ref().is_some_and(|(id, stood)| *id == chat.id && *stood == Stood::Working);
    if worked && now != Stood::Working {
        let words = match now {
            Stood::Waits => tl!("Needs your approval"),
            Stood::Stopped => tl!("Stopped"),
            Stood::Failed => tl!("Couldn't be done"),
            Stood::Answered | Stood::Working => tl!("Answered"),
        };
        crate::a11y::announce(ui.ctx(), words, now == Stood::Failed);
    }
    if was.as_ref().is_none_or(|(id, stood)| *id != chat.id || *stood != now) {
        *was = Some((chat.id.clone(), now));
    }
}

/// What the reply is doing now, as far as the window knows: summing up the chat's start, its
/// model thinking or writing its answer, or the step its tools are on (what that step does, or
/// what it waits for).
fn doing(s: &Session, chat: &Chat) -> String {
    let a = &s.ai.assistant;
    if a.summarising(&chat.id).is_some() {
        return tl!("Summing up the start of the chat…").to_string();
    }
    if let Some(q) = a.asking(&chat.id) {
        let (text, _) = s.ai.part(q).unwrap_or_default();
        return if text.trim().is_empty() { tl!("Thinking…") } else { tl!("Answering…") }.to_string();
    }
    match trail::latest_step(chat) {
        Some(run) if run.state == RunState::Waiting => {
            let line = turns::run_line(run);
            if line.trim().is_empty() { turns::waiting_for(chat, run).to_string() } else { line }
        }
        _ => tl!("Working on it").to_string(),
    }
}

/// Its steps of the most its chat takes, how long it has worked, what it has cost so far where
/// that's known, and how many messages wait to be said after it.
fn details(s: &Session, chat: &Chat) -> String {
    let mut parts = Vec::new();
    if let Some(p) = s.reply_progress(&chat.id) {
        parts.push(tf!("{n} of {most} steps", n = crate::i18n::number(u64::from(p.steps)), most = crate::i18n::number(u64::from(p.steps_most))));
        let began = if p.began > 0 { p.began } else { chat.turns.last().map_or(0, |turn| turn.at) };
        if began > 0 && s.clock.now >= began {
            parts.push(reasoning::said(s.clock.now.saturating_sub(began)));
        }
        if let Some(cost) = p.cost {
            parts.push(tf!("Cost: {cost}", cost = mailcraft_engine::money_said(cost)));
        }
    }
    let queued = chat.pending.iter().filter(|p| p.queued).count();
    if queued > 0 {
        parts.push(tf!("Queued: {n}", n = queued));
    }
    parts.join(" · ")
}
