//! The Agents view's list: a box to search it, filters by state over it, each saying how many
//! agents are in that state, then a row for each agent. A click picks one (its details beside the
//! list), a double click opens it; from the keyboard, Tab reaches each and Enter or Space picks it.

use egui::{Sense, Stroke, Ui, vec2};
use mailcraft_engine::Session;
use mailcraft_engine::model::dates;

use super::{Row, State, found};
use crate::icons::Icon;
use crate::sizes::{BODY, CAPTION, CONTROL_RADIUS, GAP_S, PANE_CONTROL_H};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

/// A row's height: its name over what it's doing.
const ROW_H: f32 = 48.0;
/// The most room a row keeps at its end for its state, kind and when.
const END_W: f32 = 168.0;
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
        State::Running => t.ok,
        State::Failed => t.danger,
        State::Idle => t.faint,
        State::Done => t.dim,
    }
}

pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, rows: &[Row], acts: &mut Vec<Action>) {
    let all: Vec<&Row> = rows.iter().collect();
    let listed = search_and_filters(st, ui, &all);
    if listed.is_empty() {
        nothing_listed(ui, &st.tokens, rows.is_empty());
        return;
    }
    egui::ScrollArea::vertical().auto_shrink(false).id_salt("assistant-agents-list").show_rows(ui, ROW_H, listed.len(), |ui, range| {
        for r in listed.get(range).unwrap_or_default() {
            row(s, st, ui, r, acts);
        }
    });
}

/// The box to search the agents and the filters by state under it, each saying how many of
/// `rows` the search leaves are in that state; then what the store said. The rows the search and
/// the filter leave. The list's and the board's alike.
pub(super) fn search_and_filters<'a>(st: &mut UiState, ui: &mut Ui, rows: &[&'a Row]) -> Vec<&'a Row> {
    let t = st.tokens;
    let view = &mut st.assistant.agents;
    let search = ui.add(widgets::line_edit(&mut view.query).hint_text(tl!("Search agents")).char_limit(QUERY_MOST).desired_width(f32::INFINITY));
    ui.ctx().accesskit_node_builder(search.id, |node| node.set_label(tl!("Search agents")));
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

/// Nothing to list: nothing works in the background yet (`none`), or nothing the search and
/// filter leave.
pub(super) fn nothing_listed(ui: &mut Ui, t: &Tokens, none: bool) {
    let said = if none {
        tl!("Nothing works in the background yet: chats with MailCraft's AI, its automations and the agents you connect are listed here")
    } else {
        tl!("No agent matches")
    };
    widgets::empty_state(ui, t, Icon::Sparkle, said);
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

/// An agent's row: its state's dot, its name over what it's doing, and at its end its state over
/// its kind and when. Lit while it's picked.
fn row(s: &Session, st: &mut UiState, ui: &mut Ui, r: &Row, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let on = st.assistant.agents.picked.as_ref() == Some(&r.key);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    // A locked chat's dates are sealed in it: said to be locked instead.
    let when = if r.locked { tl!("Locked").to_string() } else { crate::i18n::date(&dates::list_time(r.when, &s.clock)) };
    let (kind, state) = (r.kind.one(), r.state.label());
    let name = format!("{}, {kind}, {state}, {when}", r.name);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
    let p = ui.painter();
    if on || resp.hovered() {
        p.rect_filled(rect, f32::from(CONTROL_RADIUS), if on { t.accent_soft } else { t.hover_row });
    }
    if resp.has_focus() {
        p.rect_stroke(rect.shrink(1.0), f32::from(CONTROL_RADIUS), Stroke::new(2.0, t.accent), egui::StrokeKind::Inside);
    }
    let m = crate::bidi::Mirror::new(rect);
    let inner = rect.shrink2(vec2(INSET, TIGHT));
    let end_w = END_W.min(inner.width() * 0.4);
    let text_x = inner.min.x + DOT_R * 2.0 + GAP_S;
    let text_w = (inner.max.x - end_w - GAP_S - text_x).max(0.0);
    let top = widgets::one_line(ui, &r.name, theme::regular(BODY), t.text, text_w);
    let under = widgets::one_line(ui, &r.doing, theme::regular(CAPTION), t.dim, text_w);
    // The dot beside the name's line, in its middle.
    p.circle_filled(m.pos(egui::pos2(inner.min.x + DOT_R, inner.min.y + top.size().y / 2.0)), DOT_R, state_ink(&t, r.state));
    p.galley(egui::pos2(m.start(text_x, top.size().x), inner.min.y), top, t.text);
    p.galley(egui::pos2(m.start(text_x, under.size().x), inner.max.y - under.size().y), under, t.dim);
    let said = widgets::one_line(ui, state, theme::semibold(CAPTION), t.text, end_w);
    let more = widgets::one_line(ui, &format!("{kind} · {when}"), theme::regular(CAPTION), t.dim, end_w);
    // At the row's end: its right edge, or its left right to left.
    p.galley(egui::pos2(m.start(inner.max.x - said.size().x, said.size().x), inner.min.y), said, t.text);
    p.galley(egui::pos2(m.start(inner.max.x - more.size().x, more.size().x), inner.max.y - more.size().y), more, t.dim);
    if resp.double_clicked() {
        super::detail::open(s, st, r, acts);
    } else if resp.clicked() {
        st.assistant.agents.picked = Some(r.key.clone());
        st.assistant.agents.ending = None;
    }
}
