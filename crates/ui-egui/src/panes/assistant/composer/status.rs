//! The one line that says a reply is under way, over the box to say something in: what it's
//! doing now (summing up the chat's start, thinking, answering, or the step its tools are on),
//! then its steps against its chat's own limit, how long it has worked, what it has cost where
//! its model's prices are known and how much is queued after it; and Stop. The answer as it comes
//! and the reply's trail stay in the chat: nothing there says it's working again (it said so
//! twice, a spinner in each place).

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
