//! The Agents view's list: a box to search it, filters by state over it, each saying how many
//! agents are in that state, then a row for each agent. A click picks one (it's shown in place of
//! the list); from the keyboard, Tab reaches each and Enter or Space picks it.

use egui::{Sense, Stroke, Ui, vec2};
use mailcraft_engine::Session;

use super::board::facts;
use super::{Row, State, found};
use crate::dialogs::AgentForm;
use crate::icons::Icon;
use crate::sizes::{BODY, CAPTION, CONTROL_RADIUS, GAP_S, PANE_CONTROL_H};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, UiState, widgets};

/// A row's height: its name over what it's doing.
const ROW_H: f32 = 48.0;
/// The least room a line's first text is drawn in: with less left beside what ends the line,
/// it's left out rather than drawn as a lone "…".
const START_LEAST: f32 = 2.0 * BODY;
/// The dot that shows a row's state beside its words.
pub(super) const DOT_R: f32 = 4.0;
/// How far a row's words sit in from its sides, and a filter's words from its round ends:
/// between `GAP_S` and `GAP_M`, on the 4-point grid.
pub(super) const INSET: f32 = 12.0;
/// How far a row's two lines sit in from its top and bottom, and a filter's count from its words.
pub(super) const TIGHT: f32 = GAP_S / 2.0;
/// The most a search holds.
const QUERY_MOST: usize = 256;

/// The colour of a state's dot (its words say it too).
pub(super) fn state_ink(t: &Tokens, state: State) -> egui::Color32 {
    match state {
        State::NeedsYou => t.warn,
        State::Working => t.ok,
        State::Failed => t.danger,
        State::Idle => t.faint,
        State::Paused => t.dim,
    }
}

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, rows: &[Row], acts: &mut Vec<Action>) {
    let all: Vec<&Row> = rows.iter().collect();
    let listed = search_and_filters(s, st, ui, &all, acts);
    if listed.is_empty() {
        nothing_listed(st, ui);
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("assistant-agents-list").show_rows(ui, ROW_H, listed.len(), |ui, range| {
        for r in listed.get(range).unwrap_or_default() {
            row(st, ui, r);
        }
    });
}

/// The box to search the agents, with **New agent** at its row's end (the view's one accent
/// button: it opens the editor on an agent with nothing granted), and the filters by state under
/// it, each saying how many of `rows` the search leaves are in that state; then what the store
/// said. The rows the search and the filter leave. The list's and the board's alike.
pub(super) fn search_and_filters<'a>(s: &Session, st: &mut UiState, ui: &mut Ui, rows: &[&'a Row], acts: &mut Vec<Action>) -> Vec<&'a Row> {
    let t = st.tokens;
    let view = &mut st.assistant.agents;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), PANE_CONTROL_H), crate::bidi::row_from_end(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = GAP_S;
        if widgets::pane_button(ui, widgets::ButtonKind::Primary, "New agent", &t, true).clicked() {
            acts.push(Action::Dialog(Dialog::Agent(Box::new(AgentForm::new(s)))));
        }
        ui.with_layout(crate::bidi::row_from_start(egui::Align::Center), |ui| {
            let search =
                ui.add(widgets::line_edit(&mut view.query).hint_text(tl!("Search agents")).char_limit(QUERY_MOST).desired_width(f32::INFINITY));
            ui.ctx().accesskit_node_builder(search.id, |node| node.set_label(tl!("Search agents")));
        });
    });
    ui.add_space(GAP_S);
    let left: Vec<&Row> = rows.iter().copied().filter(|r| found(r, &st.assistant.agents)).collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP_S, TIGHT);
        let all = std::iter::once((None, tl!("All"), left.len()));
        let each = State::ALL.into_iter().map(|x| (Some(x), x.label(), left.iter().filter(|r| r.state == x).count()));
        for (state, label, n) in all.chain(each) {
            if pill(ui, &t, label, n, st.assistant.agents.state == state).clicked() {
                st.assistant.agents.state = state;
            }
        }
    });
    super::store_said(st, ui);
    ui.add_space(GAP_S);
    left.into_iter().filter(|r| st.assistant.agents.state.is_none_or(|x| r.state == x)).collect()
}

/// Nothing the search and the filter leave (the Assistant is always there, so the list is never
/// empty otherwise): said, with the way back to every agent.
pub(super) fn nothing_listed(st: &mut UiState, ui: &mut Ui) {
    let t = st.tokens;
    widgets::empty_state(ui, &t, Icon::Sparkle, tl!("No agent matches"));
    ui.vertical_centered(|ui| {
        if widgets::pane_button(ui, widgets::ButtonKind::Secondary, "Clear search", &t, true).clicked() {
            st.assistant.agents.query.clear();
            st.assistant.agents.state = None;
        }
    });
}

/// A filter over the list: its state's words and how many agents are in it; lit while on.
fn pill(ui: &mut Ui, t: &Tokens, label: &str, n: usize, on: bool) -> egui::Response {
    let count = crate::i18n::number(u64::try_from(n).unwrap_or(u64::MAX));
    let words = ui.painter().layout_no_wrap(label.to_string(), theme::regular(BODY), t.text);
    let number = ui.painter().layout_no_wrap(count.clone(), theme::semibold(CAPTION), t.dim);
    let size = vec2(INSET + words.size().x + TIGHT + number.size().x + INSET, PANE_CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    widgets::named(ui, &resp, &format!("{label}, {count}"), true, Some(on));
    let fill = if on {
        t.accent_soft
    } else if resp.hovered() {
        t.hover
    } else {
        t.surface
    };
    let edge = if on { t.accent } else { t.border };
    // A pill keeps its round ends.
    ui.painter().rect(rect, rect.height() / 2.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), rect.height() / 2.0 + 2.0, Stroke::new(2.0, t.accent), egui::StrokeKind::Outside);
    }
    let m = crate::bidi::Mirror::new(rect);
    let mid = |h: f32| rect.center().y - h / 2.0;
    let words_x = m.start(rect.min.x + INSET, words.size().x);
    let number_x = m.start(rect.min.x + INSET + words.size().x + TIGHT, number.size().x);
    ui.painter().galley(egui::pos2(words_x, mid(words.size().y)), words, t.text);
    ui.painter().galley(egui::pos2(number_x, mid(number.size().y)), number, t.dim);
    resp
}

/// An agent's row: its state's dot, its name over what it's doing (or what it's for), and at
/// its end its state over its instances, counted. Lit while it's picked. Each line shares its
/// width between its two texts: what ends it (the state, the count) is said whole wherever the
/// line holds it, and what starts it takes the rest, cut short if it must be. (The end once
/// kept a fixed share, so the count was cut off beside room its line left empty.) A screen
/// reader is told all of it: its name and state, then what it's doing, asks or failed of (what
/// its decision needs, or what holds it) and its instances.
fn row(st: &mut UiState, ui: &mut Ui, r: &Row) {
    let t = st.tokens;
    let on = st.assistant.agents.picked.as_ref() == Some(&r.key);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let (state, counts) = (r.state.label(), r.counts());
    let name = format!("{}, {state}", r.name);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
    let doing = if r.doing.is_empty() { r.agent().map(facts::purpose_said).unwrap_or_default() } else { r.doing.clone() };
    let described = if doing.is_empty() { counts.clone() } else { format!("{doing}, {counts}") };
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(described.as_str()));
    let p = ui.painter();
    if on || resp.hovered() {
        p.rect_filled(rect, f32::from(CONTROL_RADIUS), if on { t.accent_soft } else { t.hover_row });
    }
    if resp.has_focus() {
        p.rect_stroke(rect.shrink(1.0), f32::from(CONTROL_RADIUS), Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    }
    let m = crate::bidi::Mirror::new(rect);
    let inner = rect.shrink2(vec2(INSET, TIGHT));
    let text_x = inner.min.x + DOT_R * 2.0 + GAP_S;
    let line_w = (inner.max.x - text_x).max(0.0);
    // What ends each line, whole where the line holds it.
    let said = widgets::one_line(ui, state, theme::semibold(CAPTION), t.text, line_w);
    let more = widgets::one_line(ui, &counts, theme::regular(CAPTION), t.dim, line_w);
    // What starts each line, in the room left beside it.
    let room = |end: f32| (line_w - end - GAP_S).max(0.0);
    let top = widgets::one_line(ui, &r.name, theme::regular(BODY), t.text, room(said.size().x));
    let under_w = room(more.size().x);
    let under = widgets::one_line(ui, &doing, theme::regular(CAPTION), if r.state == State::Failed { t.danger } else { t.dim }, under_w);
    // The dot beside the name's line, in its middle.
    p.circle_filled(m.pos(egui::pos2(inner.min.x + DOT_R, inner.min.y + top.size().y / 2.0)), DOT_R, state_ink(&t, r.state));
    p.galley(egui::pos2(m.start(text_x, top.size().x), inner.min.y), top, t.text);
    if under_w >= START_LEAST {
        p.galley(egui::pos2(m.start(text_x, under.size().x), inner.max.y - under.size().y), under, t.dim);
    }
    // At the row's end: its right edge, or its left right to left.
    p.galley(egui::pos2(m.start(inner.max.x - said.size().x, said.size().x), inner.min.y), said, t.text);
    p.galley(egui::pos2(m.start(inner.max.x - more.size().x, more.size().x), inner.max.y - more.size().y), more, t.dim);
    if resp.clicked() {
        st.assistant.agents.pick(&r.key);
    }
}
