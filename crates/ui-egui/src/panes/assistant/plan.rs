//! The model's plan for a reply, above it: a checklist it writes and updates as it works
//! (`update_plan`), each item not started, in progress or done, under how many are done. It
//! changes as the model updates it, so the person sees what's left and can stop or steer it.

use egui::{Margin, RichText, Stroke, Ui, vec2};
use mailcraft_engine::{Plan, PlanState};

use crate::icons::{self, Icon};
use crate::sizes;
use crate::theme::Tokens;

/// The mark before each item, in points: as a tool card's icon.
const MARK: f32 = 14.0;

/// `plan`, in a card of its own.
pub(super) fn show(ui: &mut Ui, t: &Tokens, plan: &Plan) {
    ui.add_space(6.0);
    let frame = egui::Frame::new()
        .fill(t.chrome)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(sizes::SURFACE_RADIUS)
        .inner_margin(Margin::symmetric(8, 6));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Plan")).small().strong().color(t.text));
            ui.label(RichText::new(tf!("{done} of {all} done", done = plan.done(), all = plan.items.len())).small().color(t.dim));
        });
        for item in &plan.items {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(MARK, MARK), egui::Sense::hover());
                mark(ui, t, rect, item.state);
                let text = match item.state {
                    PlanState::Done => RichText::new(&item.text).small().color(t.dim).strikethrough(),
                    PlanState::InProgress => RichText::new(&item.text).small().strong().color(t.text),
                    PlanState::Pending => RichText::new(&item.text).small().color(t.text),
                };
                let said = ui.add(egui::Label::new(text).wrap());
                // A screen reader hears how far it's come, which the mark shows.
                let read = format!("{}: {}", state_said(item.state), item.text);
                said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &read));
            });
        }
    });
}

/// How far an item has come, in words.
fn state_said(state: PlanState) -> &'static str {
    match state {
        PlanState::Pending => tl!("Not started"),
        PlanState::InProgress => tl!("In progress"),
        PlanState::Done => tl!("Done"),
    }
}

/// An item's mark: a ring not started, a ring with a dot in progress, a tick done; in the text's
/// colour, done in the colour of what went well, as a tool card's.
fn mark(ui: &Ui, t: &Tokens, rect: egui::Rect, state: PlanState) {
    let p = ui.painter();
    let (c, r) = (rect.center(), MARK / 2.0 - 1.5);
    match state {
        PlanState::Pending => {
            p.circle_stroke(c, r, Stroke::new(1.2, t.dim));
        }
        PlanState::InProgress => {
            p.circle_stroke(c, r, Stroke::new(1.2, t.text));
            p.circle_filled(c, r / 2.0, t.text);
        }
        PlanState::Done => icons::paint(p, rect, Icon::Done, t.ok),
    }
}
