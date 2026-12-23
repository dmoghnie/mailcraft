//! Where the work on a conversation stands, over its mail in the reading pane (fork issue 189):
//! the loop that follows it, with its goal, where it stands as its events say, who acts next,
//! its next check or deadline, what's known of its last message's delivery, and whether the work
//! goes on with MailCraft closed. From there it's shown in Open loops or its chat is opened, a
//! held message is cancelled, and the loop is paused, resumed, marked done or reopened. The plan
//! its chat's model wrote is under it, each step said to be proposed until what happened bears
//! it out. Commitments found in the conversation that no loop chases yet are listed with what
//! Open loops offers for them, turning one someone else owes into a loop among it.
//!
//! The reading pane isn't the place to approve a message: one that waits says so, and Show the
//! open loop leads to its card.

use egui::{Margin, RichText, Stroke, Ui};
use mailcraft_engine::loops::{Commitment, CreatedBy, LoopItem, LoopState, OnThread, Owes};
use mailcraft_engine::{Chat, PlanState, Session};
use serde_json::json;

use super::{card, commitments, words};
use crate::icons::{self, Icon};
use crate::sizes::{BODY, CAPTION, GAP_S, SURFACE_RADIUS};
use crate::theme::{self, Tokens};
use crate::{Action, UiState};

/// A plan step's mark, in points: as the chat's plan draws its own.
const MARK: f32 = 14.0;

/// What's kept of the open message's conversation, `here`: nothing drawn when nothing is.
pub(crate) fn show(s: &Session, st: &UiState, ui: &mut Ui, here: &OnThread, acts: &mut Vec<Action>) {
    if here.is_empty() {
        return;
    }
    let t = &st.tokens;
    let (fill, line) = t.card();
    egui::Frame::new().fill(fill).stroke(line).corner_radius(SURFACE_RADIUS).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(l) = &here.item {
            status(s, st, ui, l, acts);
        }
        for (i, c) in here.commitments.iter().enumerate() {
            if i > 0 || here.item.is_some() {
                ui.add_space(GAP_S);
            }
            commitment(s, t, ui, c, acts);
        }
    });
    ui.add_space(GAP_S);
}

/// The loop: what it's for and where it stands, who acts next and when it's looked at again,
/// what closing the window changes, its plan, and what can be done from here.
fn status(s: &Session, st: &UiState, ui: &mut Ui, l: &LoopItem, acts: &mut Vec<Action>) {
    let t = &st.tokens;
    ui.label(RichText::new(tl!("Open loop")).font(theme::regular(CAPTION)).color(t.dim));
    card::title(t, ui, l);
    if let Some(who) = words::next_actor(l) {
        ui.label(RichText::new(who).font(theme::semibold(CAPTION)).color(t.text));
    }
    card::next_step(s, t, ui, l, acts);
    if mailcraft_engine::loops::send_unsettled(l) {
        super::unsettled::show(ui, t, &l.id, acts);
    }
    let known = [words::delivery(l).map(str::to_string), words::approval_left(s, l)];
    for said in known.into_iter().flatten() {
        ui.label(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim));
    }
    if let Some(said) = words::background(st.background_work).filter(|_| !l.state.closed()) {
        ui.add(egui::Label::new(RichText::new(said).font(theme::regular(CAPTION)).color(t.dim)).wrap());
    }
    let chat = chat_of(l);
    if let Some(c) = chat.and_then(|id| s.ai.assistant.chat(id)) {
        plan(t, ui, &l.id, c);
    }
    ui.add_space(GAP_S);
    actions(ui, l, chat, acts);
}

/// The chat the loop's work is in: the one its message waits in, else the last it woke the agent
/// in, else the one it was started from.
fn chat_of(l: &LoopItem) -> Option<&str> {
    match (&l.state, &l.created_by) {
        (LoopState::AwaitingApproval { chat, .. }, _) => Some(chat.as_str()),
        (_, CreatedBy::Chat { id }) => l.chats.last().or(Some(id)).map(String::as_str),
        _ => l.chats.last().map(String::as_str),
    }
}

/// What can be done to the loop from its conversation: see it in Open loops, open its chat,
/// pause or resume it, mark it done; closed, reopen it. A held message's Cancel send is beside
/// the line that says when it goes.
fn actions(ui: &mut Ui, l: &LoopItem, chat: Option<&str>, acts: &mut Vec<Action>) {
    let id = json!({"loop": l.id});
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Show the open loop")).clicked() {
            acts.push(Action::Run("loop.show", id.clone()));
        }
        if let Some(chat) = chat
            && ui.button(tl!("Open the chat")).clicked()
        {
            acts.push(Action::OpenChat(chat.to_string()));
        }
        if l.state.closed() {
            if ui.button(tl!("Reopen")).clicked() {
                acts.push(Action::Run("loop.reopen", id.clone()));
            }
            return;
        }
        let (pause, label) = if l.paused { ("loop.resume", tl!("Resume")) } else { ("loop.pause", tl!("Pause")) };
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

/// The plan `chat`'s model wrote for the loop's work: its own writing, so each step is said to
/// be proposed, but for those it marked done that what happened in the chat bears out
/// ([`Chat::plan_confirmed`]). Folded and unfolded by its heading.
fn plan(t: &Tokens, ui: &mut Ui, loop_id: &str, chat: &Chat) {
    let Some(plan) = chat.plan.as_ref().filter(|p| !p.items.is_empty()) else { return };
    let confirmed = chat.plan_confirmed();
    let said = tf!("{done} of {all} steps confirmed by what happened", done = confirmed, all = plan.items.len());
    let header = RichText::new(format!("{} · {said}", tl!("Plan"))).font(theme::regular(CAPTION)).color(t.dim);
    egui::CollapsingHeader::new(header).id_salt(("loop-on-thread-plan", loop_id)).default_open(true).show(ui, |ui| {
        let mut left = confirmed;
        for item in &plan.items {
            let borne_out = item.state == PlanState::Done && left > 0;
            if borne_out {
                left = left.saturating_sub(1);
            }
            let standing = if borne_out { tl!("Done") } else { tl!("Proposed") };
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(MARK, MARK), egui::Sense::hover());
                if borne_out {
                    icons::paint(ui.painter(), rect, Icon::Done, t.ok);
                } else {
                    ui.painter().circle_stroke(rect.center(), MARK / 2.0 - 1.5, Stroke::new(1.2, t.dim));
                    ui.label(RichText::new(standing).font(theme::regular(CAPTION)).color(t.dim));
                }
                let ink = if borne_out { t.dim } else { t.text };
                // Last in its row, so a long step wraps in the room that's left.
                let step = ui.add(egui::Label::new(RichText::new(&item.text).font(theme::regular(CAPTION)).color(ink)).wrap());
                // A screen reader hears where the step stands, which the mark shows.
                let read = format!("{standing}: {}", item.text);
                step.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &read));
            });
        }
    });
}

/// A commitment found in the conversation: who owes it, what it is, whom it's with and when
/// it's due, and what Open loops offers for it (one someone else owes is chased with a loop).
fn commitment(s: &Session, t: &Tokens, ui: &mut Ui, c: &Commitment, acts: &mut Vec<Action>) {
    let whose = if c.who == Owes::Me { tl!("Your commitments") } else { tl!("Owed to you") };
    ui.label(RichText::new(whose).font(theme::regular(CAPTION)).color(t.dim));
    ui.add(egui::Label::new(RichText::new(&c.what).font(theme::regular(BODY)).color(t.text)).wrap());
    let facts = commitments::facts(s, c);
    if !facts.is_empty() {
        ui.label(RichText::new(facts).font(theme::regular(CAPTION)).color(t.dim));
    }
    ui.horizontal_wrapped(|ui| {
        for (label, command) in commitments::actions(c, c.who) {
            if ui.button(label).clicked() {
                acts.push(Action::Run(command, json!({"commitment": c.id})));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chat a loop's links open: where its message waits, else its last wake's, else the
    /// chat it was started from; one the person tracks alone has none.
    #[test]
    fn a_loops_chat_is_where_its_work_is() {
        let new = |by: CreatedBy| LoopItem::new("l0000000001".into(), "Get the proof approved", "sample", "me@sample.example", by, 0);
        let started = new(CreatedBy::Chat { id: "c1".into() });
        assert_eq!(chat_of(&started), Some("c1"));
        let woken = LoopItem { chats: vec!["w1".into(), "w2".into()], ..started.clone() };
        assert_eq!(chat_of(&woken), Some("w2"));
        let asked = LoopItem { state: LoopState::AwaitingApproval { chat: "w1".into(), call: "k1".into() }, ..woken };
        assert_eq!(chat_of(&asked), Some("w1"));
        assert_eq!(chat_of(&new(CreatedBy::Person)), None);
    }
}
