//! The internals panel beside a chat's page (in the expanded assistant) or under it (in the
//! narrow pane): the browser and its profile, the session, who drives the page and the sites
//! it may use, then three views: the script's steps, the page's requests and its console.
//! The engine holds all of it in memory for the page; the panel only reads it.
use egui::accesskit::{Role, Toggled};
use egui::{Rect, RichText, Ui, pos2};
use mailcraft_engine::browser_internals::{Capture, StepOutcome};
use mailcraft_engine::model::{dates, job::BrowserTarget};
use mailcraft_engine::{BrowserPane, Session};

use super::strip;
use crate::sizes::{CONTROL_RADIUS, GAP_S, SURFACE_RADIUS};
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// From this width the panel stands beside the page; narrower, it goes under it.
const BESIDE_FROM: f32 = 760.0;
/// How wide the panel is beside the page.
const BESIDE_WIDTH: f32 = crate::sizes::DIALOG_S;
/// The share of the height the panel takes under the page.
const UNDER_SHARE: f32 = 0.6;

#[derive(Default)]
pub(super) struct View {
    pub(super) open: bool,
    tab: Tab,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    /// The browser, its session and who drives it: a view of its own only under the page,
    /// where there's no room to show it over the others.
    Overview,
    #[default]
    Steps,
    Network,
    Console,
}

/// The toolbar's switch for the panel; true when it was turned.
pub(super) fn toggle(ui: &mut Ui, view: &mut View) -> bool {
    let button = ui.selectable_label(view.open, tl!("Internals"));
    ui.ctx().accesskit_node_builder(button.id, |node| {
        node.set_role(Role::Button);
        node.set_label(tl!("Internals"));
        node.set_toggled(if view.open { Toggled::True } else { Toggled::False });
    });
    if button.clicked() {
        view.open = !view.open;
        return true;
    }
    false
}

/// The page's room and the panel's, out of `full`: beside where it's wide (true), under where not.
pub(super) fn split(full: Rect, rtl: bool) -> (Rect, Rect, bool) {
    if full.width() >= BESIDE_FROM {
        let width = BESIDE_WIDTH.min(full.width() / 2.0);
        let (left, right) = if rtl { (width, full.width() - width - GAP_S) } else { (full.width() - width - GAP_S, width) };
        let first = Rect::from_min_max(full.min, pos2(full.min.x + left, full.max.y));
        let second = Rect::from_min_max(pos2(full.max.x - right, full.min.y), full.max);
        return if rtl { (second, first, true) } else { (first, second, true) };
    }
    let height = (full.height() * UNDER_SHARE).max(0.0);
    let page = Rect::from_min_max(full.min, pos2(full.max.x, (full.max.y - height - GAP_S).max(full.min.y)));
    let panel = Rect::from_min_max(pos2(full.min.x, full.max.y - height), full.max);
    (page, panel, false)
}

pub(super) fn show(ui: &mut Ui, s: &Session, pane: &BrowserPane, chat: &str, view: &mut View, beside: bool, acts: &mut Vec<Action>) {
    let t = Tokens::of(ui);
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(SURFACE_RADIUS).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        if beside {
            summary(ui, s, pane, chat, acts);
            ui.add_space(GAP_S);
        }
        tabs(ui, view, beside);
        let tab = if beside && view.tab == Tab::Overview { Tab::Steps } else { view.tab };
        let list = egui::ScrollArea::vertical()
            .id_salt(("browser-internals", chat, pane.run_id(), tab as u8))
            .auto_shrink([false, false])
            .stick_to_bottom(tab != Tab::Overview);
        match tab {
            Tab::Overview => list.show(ui, |ui| summary(ui, s, pane, chat, acts)),
            Tab::Steps => list.show(ui, |ui| steps(ui, s, pane)),
            Tab::Network => list.show(ui, |ui| network(ui, pane)),
            Tab::Console => list.show(ui, |ui| console(ui, pane)),
        };
    });
}

/// The browser, its profile and session, who drives the page and the sites it may use.
fn summary(ui: &mut Ui, s: &Session, pane: &BrowserPane, chat: &str, acts: &mut Vec<Action>) {
    let t = Tokens::of(ui);
    let browser = match pane.provider() {
        BrowserTarget::Cef => "CEF".to_owned(),
        other => other.to_string(),
    };
    let session = if pane.kept_for_chat() { tl!("Kept for this chat") } else { tl!("Temporary") };
    let driver = match pane.script_name.as_deref() {
        Some(name) if pane.script_active() && !pane.manual => name.to_owned(),
        _ => tl!("You").to_owned(),
    };
    let sites = s.browser_page_sites(pane.run_id()).map_or_else(|| tl!("Any site not blocked in AI settings").to_owned(), |hosts| hosts.join(", "));
    let rows = [
        (tl!("Browser"), browser),
        (tl!("Profile"), tl!("Private and temporary").to_owned()),
        (tl!("Session"), session.to_owned()),
        (tl!("Driven by"), driver),
        (tl!("Allowed sites"), sites),
    ];
    crate::widgets::Grid::new(("browser-internals-summary", chat)).num_columns(2).spacing(egui::vec2(12.0, 4.0)).show(ui, |g| {
        for (label, value) in rows {
            g.cell(|ui| ui.label(RichText::new(label).color(t.dim).small()));
            g.cell(|ui| ui.add(egui::Label::new(RichText::new(value).small()).wrap()));
            g.end_row();
        }
    });
    if let Some(script) = &pane.script_name {
        // It can't be undone, so it asks first, in a red button that isn't the default.
        let revoke = ui.button(tl!("Revoke")).on_hover_text(tl!("Ends this script's browser access in this chat"));
        if revoke.clicked() {
            acts.push(Action::Dialog(Dialog::RevokeBrowser { chat: chat.to_owned(), page: pane.run_id(), script: script.clone() }));
        }
    }
}

fn tabs(ui: &mut Ui, view: &mut View, beside: bool) {
    let shown = if beside && view.tab == Tab::Overview { Tab::Steps } else { view.tab };
    let strip = ui.horizontal_wrapped(|ui| {
        let overview = (!beside).then(|| (Tab::Overview, tl!("Overview")));
        for (tab, label) in
            overview.into_iter().chain([(Tab::Steps, tl!("Script steps")), (Tab::Network, tl!("Network")), (Tab::Console, tl!("Console"))])
        {
            let selected = shown == tab;
            let button = ui.selectable_label(selected, label);
            ui.ctx().accesskit_node_builder(button.id, |node| {
                node.set_role(Role::Tab);
                node.set_label(label);
                node.set_selected(selected);
            });
            if button.clicked() {
                view.tab = tab;
            }
        }
    });
    ui.ctx().accesskit_node_builder(strip.response.id, |node| node.set_role(Role::TabList));
    ui.separator();
}

/// A row of a view: its first line, and a quieter second.
fn row(ui: &mut Ui, first: &str, second: &str, color: egui::Color32) {
    let t = Tokens::of(ui);
    egui::Frame::new().corner_radius(CONTROL_RADIUS).inner_margin(egui::Margin::symmetric(4, 2)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(first).color(color).small()).wrap());
        if !second.is_empty() {
            ui.add(egui::Label::new(RichText::new(second).color(t.dim).small()).wrap());
        }
    });
}

fn steps(ui: &mut Ui, s: &Session, pane: &BrowserPane) {
    let t = Tokens::of(ui);
    let internals = pane.internals();
    if internals.steps().len() == 0 {
        ui.label(RichText::new(tl!("No browser actions yet")).color(t.dim).small());
        return;
    }
    for step in internals.steps() {
        let when = crate::i18n::date(&dates::when_text(step.started, &s.clock));
        let target = strip::target_text(&step.target);
        let first = if target.is_empty() { format!("{when}  {}", step.kind) } else { format!("{when}  {} {target}", step.kind) };
        let took = step.took.map(|n| tf!("{n} s", n = crate::i18n::number(n.unsigned_abs())));
        let (outcome, color) = match &step.outcome {
            StepOutcome::Running => {
                let left = step.until.saturating_sub(s.clock.now).max(0);
                let wait = strip::waiting(step).map(|w| format!("{w} · {}", tf!("{n} s left", n = crate::i18n::number(left.unsigned_abs()))));
                (wait.unwrap_or_else(|| tl!("Running").to_owned()), t.text)
            }
            StepOutcome::Done => (tl!("Done").to_owned(), t.text),
            StepOutcome::HandedOver => (tl!("Handed to you").to_owned(), t.text),
            StepOutcome::Failed(why) => (format!("{} · {why}", tl!("Failed")), t.danger),
        };
        let second = [Some(outcome), took].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        row(ui, &first, &second, color);
    }
}

fn network(ui: &mut Ui, pane: &BrowserPane) {
    let t = Tokens::of(ui);
    let internals = pane.internals();
    if !watching(ui, internals.capture()) {
        return;
    }
    if internals.network().len() == 0 {
        ui.label(RichText::new(tl!("No requests yet. Reload the page to list its requests.")).color(t.dim).small());
    }
    for entry in internals.network() {
        let status = entry.status.map(|n| n.to_string()).unwrap_or_default();
        let first = [entry.method.as_str(), status.as_str(), entry.host.as_str()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
        let size = entry.size.map(crate::widgets::human_bytes);
        let mark = if entry.blocked {
            Some(tl!("Blocked").to_owned())
        } else if entry.failed {
            Some(tl!("Failed").to_owned())
        } else {
            None
        };
        let second = [Some(entry.path.clone()), size, mark].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        row(ui, &first, &second, if entry.blocked || entry.failed { t.danger } else { t.text });
    }
    privacy(ui);
}

fn console(ui: &mut Ui, pane: &BrowserPane) {
    let t = Tokens::of(ui);
    let internals = pane.internals();
    if !watching(ui, internals.capture()) {
        return;
    }
    if internals.console().len() == 0 {
        ui.label(RichText::new(tl!("No console messages yet")).color(t.dim).small());
    }
    for entry in internals.console() {
        let color = match entry.level.as_str() {
            "error" | "assert" => t.danger,
            "warning" | "warn" => t.warn,
            _ => t.text,
        };
        row(ui, &entry.text, &entry.level, color);
    }
    privacy(ui);
}

/// Whether the page is watched; says so when the browser can't, and waits while it starts.
fn watching(ui: &mut Ui, capture: Capture) -> bool {
    match capture {
        Capture::On => true,
        Capture::Unavailable => {
            ui.label(RichText::new(tl!("This browser can't show the page's requests and console")).color(Tokens::of(ui).dim).small());
            false
        }
        Capture::Off | Capture::Starting => {
            ui.spinner();
            false
        }
    }
}

fn privacy(ui: &mut Ui) {
    ui.add_space(GAP_S);
    let text = tl!("Requests and console messages stay on this computer: never sent to a model, logged or saved.");
    ui.add(egui::Label::new(RichText::new(text).color(Tokens::of(ui).dim).small()).wrap());
}
