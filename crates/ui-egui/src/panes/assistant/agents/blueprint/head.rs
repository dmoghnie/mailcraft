//! An agent's head, over its summary and its conversation: one row of its name, its state in
//! words and what can be done to it, then what it's for with its model and what it cost today.
//!
//! What can be done is a toolbar fitted to the row (`fitted_toolbar`: labels go before buttons
//! do): **Run now**, a menu of its triggers, each run by hand; **Pause** or **Resume**, all of
//! its triggers at once (`agent.turn`); **Edit agent**; and ⋯, for what's needed less (Delete
//! agent, which asks first). The Assistant is built in: it has no triggers, and its model,
//! accounts and instructions are AI settings', so it has no toolbar.

use egui::{RichText, Sense, Ui};
use mailcraft_engine::{AgentBox, Session};
use serde_json::json;

use super::super::board::facts;
use super::super::{Row, State};
use super::Pick;
use crate::dialogs::AgentForm;
use crate::icons::Icon;
use crate::sizes::{BODY, CAPTION, GAP_S, PANE_CONTROL_H};
use crate::theme;
use crate::{Action, Dialog, UiState, widgets};

/// The most of the row an agent's name takes, so its toolbar keeps its room.
const NAME_SHARE: f32 = 0.4;

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, r: &Row, b: &AgentBox, acts: &mut Vec<Action>, lead: &mut dyn FnMut(&mut Ui)) {
    let t = st.tokens;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP_S;
        lead(ui);
        let ink = if r.state == State::Failed { t.danger } else { t.dim };
        let name = widgets::one_line(ui, &r.name, theme::semibold(BODY), t.text, ui.available_width() * NAME_SHARE);
        let (rect, said) = ui.allocate_exact_size(egui::vec2(name.size().x, PANE_CONTROL_H), Sense::hover());
        said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &r.name));
        ui.painter().galley(egui::pos2(rect.min.x, rect.center().y - name.size().y / 2.0), name, t.text);
        ui.label(RichText::new(r.state.label()).font(theme::regular(CAPTION)).color(ink));
        if !b.agent.built_in() {
            toolbar(s, st, ui, b, acts);
        }
    });
    let about: Vec<String> = [facts::purpose_said(b)].into_iter().filter(|p| !p.is_empty()).chain(facts::model_said(s, b)).collect();
    if !about.is_empty() {
        ui.add(egui::Label::new(RichText::new(about.join(" · ")).font(theme::regular(CAPTION)).color(t.dim)).truncate());
    }
}

/// Whether the triggers of `b` can be run and paused: it has some, and its plugin isn't off.
fn triggers_usable(b: &AgentBox) -> bool {
    !b.triggers.is_empty() && !b.plugin_off
}

/// What can be done to agent `b`, in the room the row has left.
fn toolbar(s: &Session, st: &mut UiState, ui: &mut Ui, b: &AgentBox, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let id = egui::Id::unique(("assistant-agent-toolbar", ui.ctx().viewport_id()));
    let usable = triggers_usable(b);
    let mut ran: Option<String> = None;
    widgets::fitted_toolbar(ui, id, |ui| {
        crate::bidi::horizontal(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if !b.triggers.is_empty() {
                let run = widgets::menu_tool_button(ui, Icon::RunNow, "Run now", &t, usable);
                crate::menus::drop_down(&run).show(|ui| {
                    for x in &b.triggers {
                        if ui.button(x.name.as_str()).on_hover_text(crate::backstage::when_said(s, &x.when)).clicked() {
                            ran = Some(x.name.clone());
                            ui.close();
                        }
                    }
                });
                let (icon, label) = if b.agent.off { (Icon::Resume, "Resume") } else { (Icon::Pause, "Pause") };
                if widgets::tool_button(ui, icon, label, &t, usable).clicked() {
                    acts.push(Action::Run("agent.turn", json!({"id": b.agent.id, "on": b.agent.off})));
                }
            }
            if widgets::tool_button(ui, Icon::Edit, "Edit agent", &t, true).clicked() {
                acts.push(Action::Dialog(Dialog::Agent(Box::new(AgentForm::of(s, &b.agent)))));
            }
            let more = widgets::more_pill(ui, "More actions", &t);
            crate::menus::drop_down(&more).show(|ui| {
                if ui.button(tl!("Delete agent…")).clicked() {
                    acts.push(Action::Dialog(Dialog::DeleteAgent { id: b.agent.id.clone(), name: b.agent.name.clone() }));
                    ui.close();
                }
            });
        });
    });
    if let Some(name) = ran {
        run_now(st, &name, acts);
    }
}

/// Trigger `name` run now: its run's conversation is the one shown once it begins.
pub(super) fn run_now(st: &mut UiState, name: &str, acts: &mut Vec<Action>) {
    acts.push(Action::Run("automation.run", json!({"name": name})));
    st.assistant.agents.conversation = Pick::Unset;
}
