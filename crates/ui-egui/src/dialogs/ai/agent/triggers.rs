//! An agent's triggers, in its editor: what starts it without the person, each an automation
//! of it. Each row says the trigger's name and when it runs, with a switch that turns it on or
//! off at once (as a setting does) and **Edit**, which opens the automation's own dialog over
//! this one; **Add trigger** opens it for a new one of this agent. This form comes back as that
//! dialog closes, with what was typed in it ([`crate::Dialog::lists`]).
//!
//! A new agent has none until it's saved: a trigger names its agent by id.

use super::*;

pub(super) fn draw(ui: &mut Ui, f: &AgentForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let Some(id) = f.id.as_deref() else {
        // Proposed with a schedule: that's kept as its trigger when it's saved.
        if let Some(runs) = f.schedule.as_ref().and_then(|(job, cron)| proposed_runs_said(s, job, cron)) {
            ui.add(egui::Label::new(RichText::new(runs).color(t.text)).wrap());
        }
        note(ui, t, tl!("Save the agent, then add what starts it: a time each day, or mail arriving"));
        return;
    };
    let its: Vec<&mailcraft_engine::Automation> = s.ai.assistant.automations().iter().filter(|a| a.agent.as_deref() == Some(id)).collect();
    if its.is_empty() {
        note(ui, t, tl!("No trigger yet: it works when you write to it"));
    }
    for (n, a) in its.iter().enumerate() {
        ui.push_id(("agent-trigger", n), |ui| {
            let size = egui::vec2(ui.available_width(), crate::sizes::CONTROL_H);
            ui.allocate_ui_with_layout(size, crate::bidi::row_from_end(egui::Align::Center), |ui| {
                let edit = widgets::secondary_button(ui, "Edit", t, true);
                widgets::named(ui, &edit, &format!("{}: {}", tl!("Edit"), a.name), true, None);
                if edit.clicked() {
                    let form = AutomationForm { agent: Some(id.to_string()), ..AutomationForm::of(a) };
                    acts.push(Action::Dialog(Dialog::Automation(Box::new(form))));
                }
                let mut on = !a.off;
                if widgets::switch(ui, t, &mut on, &a.name).changed() {
                    acts.push(Action::Run("automation.turn", json!({"name": a.name, "on": on})));
                }
                ui.with_layout(crate::bidi::row_from_start(egui::Align::Center), |ui| {
                    let said = format!("{} · {}", a.name, crate::backstage::when_said(s, &a.when));
                    ui.add(egui::Label::new(RichText::new(&said).color(t.text)).truncate()).on_hover_text(said);
                });
            });
        });
    }
    ui.add_space(crate::sizes::GAP_S);
    if widgets::secondary_button(ui, "Add trigger", t, true).clicked() {
        let form = AutomationForm { agent: Some(id.to_string()), ..AutomationForm::default() };
        acts.push(Action::Dialog(Dialog::Automation(Box::new(form))));
    }
}
