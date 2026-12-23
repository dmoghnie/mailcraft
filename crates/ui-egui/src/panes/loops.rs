//! Open loops, in Mail in place of the message list (`folder.loops`): the work MailCraft's AI
//! does by mail, each loop with where it stands, its next step, whom it writes to and the last
//! report on its mail, and what can be done about it (`card.rs`); a message waiting for the
//! person's approval with whom it goes to, how many follow-ups may go without asking, for how
//! long, and whether read receipts are asked for (`approval.rs`, which the assistant's card for
//! the same message is too); and the mail the person waits on without a loop: No answer yet and
//! the reply watches (`waiting_on.rs`); and the commitments found in mail, the person's and
//! others' (`commitments.rs`). Every account's, in one view. What each says of a loop is
//! `words.rs`'s. An open loop the AI proposes starting has its card in its chat, where the
//! follow-ups and days it would be approved for can be changed first (`start.rs`). Where a
//! conversation's mail is read, its loop and commitments are said over it (`on_thread.rs`).

use egui::{Margin, RichText, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::loops::{LoopItem, LoopsView, Owes};
use serde_json::json;

use crate::icons::Icon;
use crate::sizes::{BODY, CAPTION, GAP_M, GAP_S, SUBTITLE};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

pub(crate) mod approval;
mod card;
mod commitments;
pub(crate) mod on_thread;
pub(crate) mod start;
pub(crate) mod unsettled;
mod waiting_on;
mod words;

pub(crate) use words::reason;

/// The pane: its heading and the switch that has every message of the AI's asked, then the
/// loops by what they wait for, and the mail waited on. The loop `shown` names (a notification
/// opened it) is brought into view, once.
pub(crate) fn show(s: &mut Session, t: &Tokens, shown: &mut Option<String>, ui: &mut Ui, acts: &mut Vec<Action>) {
    // One asked for from where its mail is read (`loop.show`).
    if let Some(id) = s.take_loop_shown() {
        *shown = Some(id);
    }
    let v = s.loops_view();
    let s: &Session = s;
    egui::Frame::new().inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| heading(s, t, ui, &v, acts));
    let nothing = v.needs_you.is_empty()
        && v.working.is_empty()
        && v.waiting.is_empty()
        && v.waiting_on.is_empty()
        && v.commitments.is_empty()
        && v.recently_done.is_empty();
    if nothing {
        *shown = None;
        let said = if v.locked {
            tl!("The open loops are locked: their key isn't in this computer's keychain.")
        } else {
            tl!("Nothing waits on anyone. Work MailCraft's AI does by mail, and sent mail waiting for an answer, show here.")
        };
        widgets::empty_state(ui, t, Icon::Task, said);
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("open-loops").show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 0, bottom: 14 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let focus = shown.take();
            let focus = focus.as_deref();
            loops(s, t, ui, tl!("Needs you"), &v.needs_you, focus, acts);
            loops(s, t, ui, tl!("Working"), &v.working, focus, acts);
            loops(s, t, ui, tl!("Waiting"), &v.waiting, focus, acts);
            if !v.waiting_on.is_empty() {
                section(t, ui, tl!("Waiting on others"), v.waiting_on.len());
                waiting_on::list(s, t, ui, &v.waiting_on, acts);
            }
            for (who, name) in [(Owes::Me, tl!("Your commitments")), (Owes::Them, tl!("Owed to you"))] {
                let n = v.commitments.iter().filter(|c| c.who == who).count();
                if n > 0 {
                    section(t, ui, name, n);
                    commitments::list(s, t, ui, &v.commitments, who, acts);
                }
            }
            loops(s, t, ui, tl!("Recently done"), &v.recently_done, focus, acts);
        });
    });
}

/// Its name, and the switch over every message the AI writes (AI settings has it too); the
/// loops' file locked, said.
fn heading(s: &Session, t: &Tokens, ui: &mut Ui, v: &LoopsView, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Open loops")).font(theme::semibold(SUBTITLE)).color(t.text));
        ui.with_layout(crate::bidi::row_from_end(egui::Align::Center), |ui| {
            let mut paused = s.prefs.ai.agent_sending_paused;
            let said = tl!("Ask before every message the AI sends");
            if widgets::switch(ui, t, &mut paused, said).changed() {
                acts.push(Action::Run("options.agentSendingPaused", json!({"on": paused})));
            }
            ui.label(RichText::new(said).font(theme::regular(CAPTION)).color(t.text));
        });
    });
    if v.locked {
        ui.label(
            RichText::new(tl!("The open loops are locked: their key isn't in this computer's keychain.")).font(theme::regular(CAPTION)).color(t.warn),
        );
    }
}

/// A section's heading: its name and how many it holds.
fn section(t: &Tokens, ui: &mut Ui, name: &str, n: usize) {
    ui.add_space(GAP_M);
    ui.label(RichText::new(format!("{name} ({n})")).font(theme::semibold(BODY)).color(t.dim));
    ui.add_space(GAP_S);
}

/// The loops of a section, each a card; nothing when it holds none. The one `focus` names is
/// scrolled into view.
fn loops(s: &Session, t: &Tokens, ui: &mut Ui, name: &str, items: &[LoopItem], focus: Option<&str>, acts: &mut Vec<Action>) {
    if items.is_empty() {
        return;
    }
    section(t, ui, name, items.len());
    for l in items {
        let drawn = card::show(s, t, ui, l, acts);
        if focus == Some(l.id.as_str()) {
            drawn.scroll_to_me(Some(egui::Align::TOP));
        }
        ui.add_space(GAP_S);
    }
}
