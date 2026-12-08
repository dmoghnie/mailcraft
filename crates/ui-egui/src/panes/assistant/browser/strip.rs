//! Who drives a page: its tab's mark, the address bar's connection mark, and the strip under
//! the address bar saying which script drives the page, its step and what it waits for.
use egui::accesskit::Role;
use egui::{RichText, Sense, Ui, vec2};
use mailcraft_engine::browser_internals::{ScriptStep, StepTarget, StepWait};
use mailcraft_engine::{BrowserPane, Session};

use crate::icons::{self, Icon};
use crate::theme::Tokens;

/// How big the connection mark is drawn.
const MARK: f32 = 14.0;

/// A page's tab, marked while a script drives it or waits for the person.
pub(super) fn tab_label(page: &BrowserPane, title: String) -> String {
    if page.user_action_required() {
        format!("{title} · {}", tl!("Waiting"))
    } else if page.script_active() && !page.manual {
        format!("{title} · {}", tl!("Driven by a script"))
    } else {
        title
    }
}

/// Before the address: a padlock for a page that came over a secure connection, and
/// "Not secure" for one that didn't. A blank or local page has neither.
pub(super) fn connection(ui: &mut Ui, pane: &BrowserPane) {
    let Some(secure) = pane.secure() else { return };
    let t = Tokens::of(ui);
    let (icon, color, name) = if secure { (Icon::Lock, t.dim, tl!("Secure connection")) } else { (Icon::Warning, t.danger, tl!("Not secure")) };
    let (rect, mark) = ui.allocate_exact_size(vec2(MARK, MARK), Sense::hover());
    icons::paint(ui.painter(), rect, icon, color);
    if secure {
        ui.ctx().accesskit_node_builder(mark.id, |node| {
            node.set_role(Role::Image);
            node.set_label(name);
        });
        mark.on_hover_text(name);
    } else {
        ui.label(RichText::new(name).color(color).small());
    }
}

/// How wide a button with `text` is drawn.
pub(super) fn button_width(ui: &Ui, text: &str) -> f32 {
    let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
    (galley.size().x + 2.0 * ui.spacing().button_padding.x).max(ui.spacing().interact_size.x)
}

/// Under the address bar while a script drives the page: which, its step, and what it waits
/// for with the time left.
pub(super) fn driving(ui: &mut Ui, s: &Session, pane: &BrowserPane) {
    if !pane.script_active() || pane.manual {
        return;
    }
    let mut parts = vec![tf!("Kept script {name} is driving this tab", name = pane.script_name.as_deref().unwrap_or_default())];
    if let Some(step) = pane.internals().current() {
        parts.push(tf!("Step {n}", n = crate::i18n::number(u64::from(step.index))));
        if let Some(waiting) = waiting(step) {
            parts.push(waiting);
            let left = step.until.saturating_sub(s.clock.now).max(0);
            parts.push(tf!("{n} s left", n = crate::i18n::number(left.unsigned_abs())));
        }
    }
    let t = Tokens::of(ui);
    egui::Frame::new().fill(t.chrome).corner_radius(crate::sizes::CONTROL_RADIUS).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(parts.join(" · ")).color(t.text).small()).wrap());
    });
}

/// What a step waits for, when it waits.
pub(super) fn waiting(step: &ScriptStep) -> Option<String> {
    let target = target_text(&step.target);
    Some(match step.wait? {
        StepWait::Appear => tf!("Waiting for {target} to appear", target = target),
        StepWait::Clickable => tf!("Waiting for {target} to be clickable", target = target),
        StepWait::Outcome => tf!("Waiting for one of: {outcomes}", outcomes = target),
    })
}

/// What a step acted on, as the script named it.
pub(super) fn target_text(target: &StepTarget) -> String {
    match target {
        StepTarget::Nothing => String::new(),
        StepTarget::Role { role, name } => format!("{role} '{name}'"),
        StepTarget::Label(label) => format!("'{label}'"),
        StepTarget::Selector(text) | StepTarget::Address(text) | StepTarget::Key(text) => text.clone(),
        StepTarget::Outcomes(names) => names.join(", "),
    }
}
