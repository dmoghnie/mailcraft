//! The model's plan for a reply, above it: a checklist it writes and updates as it works
//! (`update_plan`), each item not started, in progress or done, under how many are done. It
//! changes as the model updates it, so the person sees what's left and can stop or steer it.
//! A step it marks done with nothing seen to happen for it is said to be proposed, not done.

use egui::{Margin, RichText, Stroke, Ui, vec2};
use mailcraft_engine::{Plan, PlanState};

use crate::icons::{self, Icon};
use crate::sizes;
use crate::theme::Tokens;

/// The mark before each item, in points: as a tool card's icon.
const MARK: f32 = 14.0;

/// `plan`, in a card of its own. It's the model's own writing: a step it marks done counts as
/// done only while what happened in the chat bears it out (`confirmed` of them, the first it
/// marked: [`mailcraft_engine::Chat::plan_confirmed`]); the others it marked are said to be
/// proposed, and drawn as not done yet.
pub(super) fn show(ui: &mut Ui, t: &Tokens, plan: &Plan, confirmed: usize) {
    ui.add_space(6.0);
    let frame = egui::Frame::new()
        .fill(t.chrome)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(sizes::SURFACE_RADIUS)
        .inner_margin(Margin::symmetric(8, 6));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let done = confirmed.min(plan.done());
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Plan")).small().strong().color(t.text));
            ui.label(RichText::new(tf!("{done} of {all} done", done = done, all = plan.items.len())).small().color(t.dim));
        });
        let mut left = done;
        for item in &plan.items {
            // Marked done by the model with nothing seen to happen for it: its proposal still.
            let proposed = item.state == PlanState::Done && left == 0;
            if item.state == PlanState::Done {
                left = left.saturating_sub(1);
            }
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(MARK, MARK), egui::Sense::hover());
                mark(ui, t, rect, if proposed { PlanState::Pending } else { item.state });
                if proposed {
                    ui.label(RichText::new(tl!("Proposed")).small().color(t.dim));
                }
                let text = match item.state {
                    PlanState::Done if !proposed => RichText::new(&item.text).small().color(t.dim).strikethrough(),
                    PlanState::InProgress => RichText::new(&item.text).small().strong().color(t.text),
                    PlanState::Done | PlanState::Pending => RichText::new(&item.text).small().color(t.text),
                };
                let said = ui.add(egui::Label::new(text).wrap());
                // A screen reader hears how far it's come, which the mark shows.
                let standing = if proposed { tl!("Proposed") } else { state_said(item.state) };
                let read = format!("{standing}: {}", item.text);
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
