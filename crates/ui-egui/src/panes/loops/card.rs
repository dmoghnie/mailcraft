//! One loop, as a card: its goal and where it stands, the account it writes from and to whom,
//! its next step (a message held in the Outbox with Cancel send beside it), what's known of its
//! last message's delivery where no report settles it (unknown, never taken as arrived), the
//! last report on its mail (shown in the Inbox with a click, `loop.reportToInbox`), what's left
//! of its approval, a message of it waiting for approval (`approval.rs`), and what can be done:
//! open its chat, pause or resume it, mark it done or reopen it. Its details fold out: whom its
//! last message went to and what's known of each, and what happened to it.

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::loops::{LoopItem, LoopState};
use serde_json::json;

use super::{approval, words};
use crate::Action;
use crate::sizes::{BODY, CAPTION, GAP_S, SURFACE_RADIUS};
use crate::theme::{self, Tokens};

/// What happened, at most, newest first, in its details.
const TIMELINE_SHOWN: usize = 20;

/// The card, drawn: what it takes up.
pub(super) fn show(s: &Session, t: &Tokens, ui: &mut Ui, l: &LoopItem, acts: &mut Vec<Action>) -> egui::Response {
    let needs = !l.state.closed() && l.state.needs_person();
    egui::Frame::new()
        .fill(t.surface)
        .stroke(Stroke::new(1.0, if needs { t.accent } else { t.border }))
        .corner_radius(SURFACE_RADIUS)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            title(t, ui, l);
            ui.label(RichText::new(facts(s, l)).font(theme::regular(CAPTION)).color(t.dim));
            next_step(s, t, ui, l, acts);
            // Whether its message went isn't known: settled here, before anything else of it.
            if mailcraft_engine::loops::send_unsettled(l) {
                super::unsettled::show(ui, t, &l.id, acts);
            }
            if let Some(known) = words::delivery(l) {
                ui.label(RichText::new(known).font(theme::regular(CAPTION)).color(t.dim));
            }
            report(s, t, ui, l, acts);
            // Its approval card says what's left itself, with what approving it would allow.
            let asked = match (&l.state, &l.asked) {
                (LoopState::AwaitingApproval { call, .. }, Some(asked)) => Some((call, asked)),
                _ => None,
            };
            if let Some(left) = words::approval_left(s, l).filter(|_| asked.is_none()) {
                ui.label(RichText::new(left).font(theme::regular(CAPTION)).color(t.dim));
            }
            if let Some((call, asked)) = asked {
                ui.add_space(GAP_S);
                approval::card(s, t, ui, l, call, asked, acts);
            }
            ui.add_space(GAP_S);
            actions(ui, l, acts);
            details(s, t, ui, l);
        })
        .response
}

/// Its goal, and where it stands at the row's end.
pub(super) fn title(t: &Tokens, ui: &mut Ui, l: &LoopItem) {
    let ink = match l.state {
        LoopState::AwaitingApproval { .. } | LoopState::Escalated { .. } => t.accent,
        LoopState::Failed { .. } => t.danger,
        LoopState::Done { .. } => t.ok,
        _ => t.dim,
    };
    egui::containers::Sides::new().shrink_left().show(
        ui,
        |ui| ui.add(egui::Label::new(RichText::new(&l.goal).font(theme::semibold(BODY)).color(t.text)).wrap()),
        |ui| ui.label(RichText::new(words::state(&l.state)).font(theme::regular(CAPTION)).color(ink)),
    );
}

/// What comes next for it, in a line; a message held in the Outbox has Cancel send beside it,
/// where the time it goes is said.
pub(super) fn next_step(s: &Session, t: &Tokens, ui: &mut Ui, l: &LoopItem, acts: &mut Vec<Action>) {
    let next = words::next_step(l, &s.clock);
    if next.is_empty() {
        return;
    }
    let ink = if matches!(l.state, LoopState::Escalated { .. } | LoopState::Failed { .. }) { t.warn } else { t.text };
    if !matches!(l.state, LoopState::Sending { .. }) {
        ui.add(egui::Label::new(RichText::new(next).font(theme::regular(BODY)).color(ink)).wrap());
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Label::new(RichText::new(next).font(theme::regular(BODY)).color(ink)).wrap());
        cancel_send(ui, l, acts);
    });
}

/// Cancel send, for a loop whose message is held in the Outbox: that one message never goes
/// (its hover says so, and that the loop's later work isn't paused by it). Only while it's held:
/// a message that has gone is never offered to be taken back.
fn cancel_send(ui: &mut Ui, l: &LoopItem, acts: &mut Vec<Action>) {
    if ui.button(tl!("Cancel send")).on_hover_text(words::cancel_about()).clicked() {
        acts.push(Action::Run("loop.cancelSend", json!({"loop": l.id})));
    }
}

/// The account it writes from, and to whom.
fn facts(s: &Session, l: &LoopItem) -> String {
    let account = s.account(&l.account).map_or(l.account.as_str(), |a| a.mailbox_name());
    let mut said = vec![account.to_string()];
    if !l.people.is_empty() {
        said.push(tf!("With {names}", names = words::named(&l.people)));
    }
    said.join(" · ")
}

/// The last report on its mail (a delivery report or a read receipt), when; Show in Inbox puts
/// it back where the person reads mail.
fn report(s: &Session, t: &Tokens, ui: &mut Ui, l: &LoopItem, acts: &mut Vec<Action>) {
    let Some(e) = l.timeline.iter().rev().find(|e| words::is_report(e.kind)) else { return };
    ui.horizontal_wrapped(|ui| {
        let said = tf!("Last report: {what}, {when}", what = words::event(e.kind), when = words::when(e.at, &s.clock));
        ui.label(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim));
        if let Some(m) = &e.message
            && ui.link(RichText::new(tl!("Show in Inbox")).font(theme::regular(CAPTION))).clicked()
        {
            acts.push(Action::Run("loop.reportToInbox", json!({"loop": l.id, "message": m})));
        }
    });
}

/// What can be done to it now.
fn actions(ui: &mut Ui, l: &LoopItem, acts: &mut Vec<Action>) {
    let id = json!({"loop": l.id});
    ui.horizontal_wrapped(|ui| {
        let chat = match &l.state {
            LoopState::AwaitingApproval { chat, .. } => Some(chat),
            _ => l.chats.last(),
        };
        if let Some(chat) = chat
            && ui.button(tl!("Open the chat")).clicked()
        {
            acts.push(Action::OpenChat(chat.clone()));
        }
        if l.state.closed() {
            if ui.button(tl!("Reopen")).clicked() {
                acts.push(Action::Run("loop.reopen", id.clone()));
            }
            return;
        }
        let (pause, label) = if l.paused { ("loop.resume", tl!("Resume")) } else { ("loop.pause", tl!("Pause")) };
        // Pause is for what comes later: said, so it isn't taken for cancelling a held message.
        let pressed = ui.button(label);
        let pressed = if l.paused { pressed } else { pressed.on_hover_text(words::pause_about()) };
        if pressed.clicked() {
            acts.push(Action::Run(pause, id.clone()));
        }
        if ui.button(tl!("Mark done")).clicked() {
            acts.push(Action::Run("loop.done", id));
        }
    });
}

/// Folded out: whom its last message went to and what's known of each, and what happened to it,
/// newest first.
fn details(s: &Session, t: &Tokens, ui: &mut Ui, l: &LoopItem) {
    let header = RichText::new(tl!("Details")).font(theme::regular(CAPTION)).color(t.dim);
    egui::CollapsingHeader::new(header).id_salt(("open-loop-details", &l.id)).show(ui, |ui| {
        if let Some(send) = l.sends.last() {
            let at = tf!("Last message, {when}", when = words::when(send.at, &s.clock));
            ui.label(RichText::new(at).font(theme::semibold(CAPTION)).color(t.text));
            for r in &send.recipients {
                let line = format!("{} · {}", r.addr, words::recipient(r, &s.clock));
                ui.add(egui::Label::new(RichText::new(line).font(theme::regular(CAPTION)).color(t.text)).wrap());
            }
            ui.add_space(GAP_S);
        }
        for e in l.timeline.iter().rev().take(TIMELINE_SHOWN) {
            let mut line = format!("{} · {}", words::when(e.at, &s.clock), words::event(e.kind));
            if !e.text.trim().is_empty() {
                line = format!("{line}: {}", words::reason(&e.text));
            }
            ui.add(egui::Label::new(RichText::new(line).font(theme::regular(CAPTION)).color(t.dim)).wrap());
        }
    });
}
