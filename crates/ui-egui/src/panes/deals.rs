//! The business hub's deals, in Tasks (Deals, in its side pane): the open ones, or the closed
//! ones, each with where it stands, what it's worth, its next step and the person it's with, and
//! the tasks and conversations it links to, each opening with a click (`hub.open`, as an answer's
//! link opens it). New deal and a deal's title open its form, to make, change or close it by hand
//! (`hub.save`). Deals are kept in the agents' store, so they're here only where it is (MailCraft
//! on a computer); MailCraft's AI and agents add and change them as the person approves each
//! change.

use egui::{Margin, RichText, Ui};
use mailcraft_engine::Session;
use mailcraft_engine::hub::{Deal, LinkKind, Stage};
use mailcraft_engine::model::{MessageKey, dates};
use serde_json::json;

use crate::icons::Icon;
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

/// A stage as Deals says it.
fn stage_said(stage: Stage) -> &'static str {
    tl!(crate::pim_dialogs::stage_label(stage))
}

/// The main pane: the open deals (or the closed ones), the newest last, as they were made.
pub fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let closed = st.deals_closed;
    let shown: Vec<&Deal> = s.hub.deals().iter().filter(|d| d.stage.open() != closed).collect();
    egui::Frame::new().inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
        // Which deals, and a new one.
        ui.horizontal(|ui| {
            if let Some(i) = widgets::segmented(ui, &t, "deals-shown", &[tl!("Open deals"), tl!("Closed deals")], usize::from(closed)) {
                st.deals_closed = i == 1;
            }
            ui.with_layout(crate::bidi::row_from_end(egui::Align::Center), |ui| {
                if s.hub.loaded() && widgets::tool_button(ui, Icon::Plus, tl!("New deal"), &t, true).clicked() {
                    acts.push(Action::Dialog(crate::Dialog::new_deal(s)));
                }
            });
        });
        if let Some(why) = s.hub.error() {
            ui.label(RichText::new(tf!("The deals couldn't be saved: {why}. MailCraft tries again shortly.", why = why)).color(t.danger));
        }
        if let Some(why) = s.hub.refused() {
            ui.label(RichText::new(tf!("A change to the deals wasn't saved: {why}.", why = why)).color(t.danger));
        }
    });
    if !s.hub.loaded() {
        ui.spinner();
        return;
    }
    if shown.is_empty() {
        let said = if closed {
            tl!("No closed deals. A deal won or lost is kept here.")
        } else {
            tl!("No open deals. Add one with New deal, or ask MailCraft's AI to add one from a conversation.")
        };
        widgets::empty_state(ui, &t, Icon::Task, said);
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("deals").show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin::symmetric(14, 0)).show(ui, |ui| {
            for deal in shown {
                card(s, &t, deal, ui, acts);
                ui.add_space(crate::sizes::GAP_S);
            }
        });
    });
}

/// One deal: its title, what's known of it, and what it links to.
fn card(s: &Session, t: &Tokens, d: &Deal, ui: &mut Ui, acts: &mut Vec<Action>) {
    egui::Frame::new()
        .fill(t.surface)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(crate::sizes::SURFACE_RADIUS)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Its title opens its form, to change or close it.
            let title = egui::Link::new(RichText::new(&d.title).font(theme::semibold(crate::sizes::BODY)).color(t.text));
            if ui.add(title).on_hover_text(tl!("Open the deal")).clicked()
                && let Some(form) = crate::Dialog::open_deal(s, &d.uid)
            {
                acts.push(Action::Dialog(form));
            }
            let mut facts = Vec::new();
            if !d.organisation.is_empty() {
                facts.push(d.organisation.clone());
            }
            facts.push(stage_said(d.stage).to_string());
            if let (Some(value), Some(currency)) = (&d.value, &d.currency) {
                facts.push(format!("{value} {currency}"));
            }
            if let Some(day) = d.next_step.as_deref().and_then(mailcraft_engine::hub::day_of) {
                facts.push(tf!("Next step {day}", day = crate::i18n::date(&dates::day_short(day, &s.clock))));
            }
            ui.label(RichText::new(facts.join(" · ")).color(t.faint).small());
            if let Some(c) = &d.contact {
                let name = s.find_person_in(Some(&c.account), &c.uid).map(|p| p.card.display());
                match name {
                    Some(name) if ui.link(tf!("With {name}", name = name)).clicked() => {
                        acts.push(Action::Run("hub.open", json!({"deal": d.uid, "contact": true})));
                    }
                    Some(_) => {}
                    None => {
                        ui.label(RichText::new(tl!("Someone no longer in your contacts")).color(t.faint).small());
                    }
                }
            }
            for (at, link) in d.links.iter().enumerate() {
                let (label, there) = match link.kind {
                    LinkKind::Task => match s.find_task_in(Some(&link.account), &link.item) {
                        Some(task) if task.task.is_done() => (tf!("Task: {title} (done)", title = task.task.title.trim()), true),
                        Some(task) => (tf!("Task: {title}", title = task.task.title.trim()), true),
                        None => (tl!("A task no longer there").to_string(), false),
                    },
                    LinkKind::Message => {
                        let subject = MessageKey::from_id(&link.item).and_then(|k| s.known_summary(&k).map(|m| m.subject.trim().to_string()));
                        match subject {
                            Some(subject) => (tf!("Conversation: {subject}", subject = subject), true),
                            // Found nowhere in its account: gone. Else not read here yet, or on
                            // its way to where it moved.
                            None if s.hub.gone(&link.item) => (tl!("A conversation no longer there").to_string(), false),
                            None => (tl!("Conversation").to_string(), true),
                        }
                    }
                };
                if ui.add_enabled(there, egui::Link::new(label)).clicked() {
                    acts.push(Action::Run("hub.open", json!({"deal": d.uid, "link": at})));
                }
            }
        });
}
