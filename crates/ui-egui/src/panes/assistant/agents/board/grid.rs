//! The board's boxes, in a grid as wide as the pane allows: the list's search and filters over
//! them, then a box for each agent the search and filter leave (a helper is in its parent's),
//! those that need the person first, then those at work, then the rest. A click, or Enter or
//! Space on the box with the keyboard, expands it; arrow keys go from box to box.

use egui::{Key as Pressed, Modifiers, Sense, Stroke, Ui, vec2};
use mailcraft_engine::Session;
use mailcraft_engine::model::dates;

use super::super::list::{self, DOT_R, INSET, TIGHT, state_ink};
use super::super::{Key, Row, State};
use super::facts::{self, Facts};
use super::{BOX_LEAST, box_id, expand};
use crate::UiState;
use crate::sizes::{BODY, CAPTION, GAP_M, SURFACE_RADIUS};
use crate::theme::{self, Tokens};

/// The most helpers a box names; past them, how many more.
const HELPERS_NAMED: usize = 3;

/// The board: its search and filters, and the boxes they leave.
pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, rows: &[Row]) {
    let homes = facts::homes(s, rows);
    let top: Vec<&Row> = rows.iter().filter(|r| !homes.contains_key(&r.key)).collect();
    let listed = list::search_and_filters(st, ui, &top);
    if listed.is_empty() {
        list::nothing_listed(ui, &st.tokens, rows.is_empty());
        return;
    }
    let costs = s.ai_cost_today_by_chat();
    let boxes: Vec<(&Row, Facts)> = listed.iter().map(|r| (*r, facts::of(s, st, r, rows, &homes, &costs))).collect();
    let columns = columns(ui.available_width());
    let moved = arrows(ui, &listed, columns);
    let t = st.tokens;
    let board = &mut st.assistant.agents.board;
    let mut area = egui::ScrollArea::vertical().id_salt("assistant-agents-board").auto_shrink(false);
    if std::mem::take(&mut board.restore) {
        area = area.vertical_scroll_offset(board.scroll);
    }
    let focus = board.focus.take();
    let mut opened = None;
    let out = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = GAP_M;
        // Inside the scroll bar's room.
        let width = ui.available_width();
        let box_w = ((width - GAP_M * (columns as f32 - 1.0)) / columns as f32).floor();
        for line in boxes.chunks(columns) {
            let drawn: Vec<Drawn> = line.iter().map(|(r, f)| Drawn::of(ui, &t, r, f, box_w)).collect();
            let h = drawn.iter().map(|d| d.height).fold(0.0, f32::max);
            let (strip, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            let m = crate::bidi::Mirror::new(strip);
            for (n, ((r, f), d)) in line.iter().zip(drawn).enumerate() {
                let x = strip.min.x + n as f32 * (box_w + GAP_M);
                let rect = m.rect(egui::Rect::from_min_size(egui::pos2(x, strip.min.y), vec2(box_w, h)));
                let resp = ui.interact(rect, box_id(&r.key), Sense::click());
                name_it(ui, &resp, s, r, f);
                if focus.as_ref() == Some(&r.key) {
                    resp.request_focus();
                }
                if moved.as_ref() == Some(&r.key) {
                    resp.scroll_to_me(None);
                }
                paint(ui, &t, &resp, rect, r, d);
                if resp.clicked() {
                    opened = Some((*r).clone());
                }
            }
        }
    });
    st.assistant.agents.board.scroll = out.state.clamped_offset().y;
    if let Some(r) = opened {
        expand(st, &r);
    }
}

/// How many boxes side by side in `width`: as many as are at least [`BOX_LEAST`] wide.
fn columns(width: f32) -> usize {
    let n = ((width + GAP_M) / (BOX_LEAST + GAP_M)).floor();
    if n.is_finite() && n >= 1.0 { n as usize } else { 1 }
}

/// An arrow key on the box with the keyboard: the keyboard to the box beside it, over it or
/// under it (Left and Right the other way round from right to left), staying on the board at its
/// edges. The box it went to.
fn arrows(ui: &Ui, listed: &[&Row], columns: usize) -> Option<Key> {
    let focused = ui.memory(egui::Memory::focused)?;
    let at = listed.iter().position(|r| box_id(&r.key) == focused)?;
    let rtl = crate::i18n::current().rtl();
    let (back, on) = if rtl { (Pressed::ArrowRight, Pressed::ArrowLeft) } else { (Pressed::ArrowLeft, Pressed::ArrowRight) };
    let last = listed.len().saturating_sub(1);
    let steps = [
        (back, at.saturating_sub(1)),
        (on, (at + 1).min(last)),
        (Pressed::ArrowUp, at.checked_sub(columns).unwrap_or(at)),
        // Under it, or the last box where the line under it is shorter.
        (Pressed::ArrowDown, if at / columns < last / columns { (at + columns).min(last) } else { at }),
    ];
    let to = steps.into_iter().find(|(key, _)| ui.input_mut(|i| i.consume_key(Modifiers::NONE, *key))).map(|(_, to)| to)?;
    let key = listed.get(to)?.key.clone();
    // egui's own move by direction is called off: the board's boxes are the arrows' alone.
    ui.memory_mut(|m| {
        m.move_focus(egui::FocusDirection::None);
        m.request_focus(box_id(&key));
    });
    Some(key)
}

/// What a screen reader is told of box `r`: its name, kind, state and when, as the list's row
/// says them; and as its description, the decisions waiting, what it's doing, when it runs
/// next, its model, what it cost today, its channels and its helpers.
fn name_it(ui: &Ui, resp: &egui::Response, s: &Session, r: &Row, f: &Facts) {
    let name = format!("{}, {}, {}, {}", r.name, r.kind.one(), r.state.label(), when(s, r));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let mut said: Vec<String> = Vec::new();
    if f.waiting > 0 {
        said.push(tf!("Waiting: {n}", n = f.waiting));
    }
    said.extend(lines(f).into_iter().map(|(text, _)| text));
    let described = said.join(", ");
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(described.as_str()));
}

/// When agent `r` last did something, as the list says it.
fn when(s: &Session, r: &Row) -> String {
    if r.locked { tl!("Locked").to_string() } else { crate::i18n::date(&dates::list_time(r.when, &s.clock)) }
}

/// The lines a box has under its name and state, each with whether it's quiet (a caption): what
/// it's doing, its model, what it cost today, its channels and its helpers.
fn lines(f: &Facts) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if !f.doing.is_empty() {
        out.push((f.doing.clone(), false));
    }
    let mut about: Vec<String> = f.model.iter().cloned().collect();
    if let Some(cost) = f.cost {
        about.push(tf!("Cost today: {cost}", cost = mailcraft_engine::money_said(cost)));
    }
    if !about.is_empty() {
        out.push((about.join(" · "), true));
    }
    if !f.channels.is_empty() {
        out.push((tf!("Channels: {names}", names = f.channels.join(", ")), true));
    }
    for h in f.helpers.iter().take(HELPERS_NAMED) {
        out.push((format!("{} · {}", tf!("Helper: {title}", title = h.name), h.state.label()), true));
    }
    if f.helpers.len() > HELPERS_NAMED {
        out.push((tf!("{n} more", n = f.helpers.len() - HELPERS_NAMED), true));
    }
    out
}

/// A box laid out: its lines' words, and how tall it is.
struct Drawn {
    name: std::sync::Arc<egui::Galley>,
    state: std::sync::Arc<egui::Galley>,
    waiting: Option<std::sync::Arc<egui::Galley>>,
    lines: Vec<std::sync::Arc<egui::Galley>>,
    height: f32,
}

impl Drawn {
    fn of(ui: &Ui, t: &Tokens, r: &Row, f: &Facts, box_w: f32) -> Drawn {
        let inner = (box_w - 2.0 * INSET).max(1.0);
        let named_w = (inner - DOT_R * 2.0 - TIGHT * 2.0).max(1.0);
        let one = |text: &str, font: egui::FontId, ink| crate::widgets::one_line(ui, text, font, ink, inner);
        let name = crate::widgets::one_line(ui, &r.name, theme::semibold(BODY), t.text, named_w);
        let state_ink = if r.state == State::Failed { t.danger } else { t.dim };
        let state = one(&f.state, theme::regular(CAPTION), state_ink);
        let waiting = (f.waiting > 0).then(|| one(&tf!("Waiting: {n}", n = f.waiting), theme::semibold(CAPTION), t.warn));
        let lines: Vec<_> = lines(f)
            .into_iter()
            .map(|(text, quiet)| if quiet { one(&text, theme::regular(CAPTION), t.dim) } else { one(&text, theme::regular(BODY), t.text) })
            .collect();
        let parts = [name.size().y, state.size().y].into_iter().chain(waiting.iter().map(|w| w.size().y)).chain(lines.iter().map(|l| l.size().y));
        let (sum, n) = parts.fold((0.0, 0.0), |(sum, n), h| (sum + h, n + 1.0));
        Drawn { name, state, waiting, lines, height: (2.0 * INSET + sum + TIGHT * (n - 1.0)).ceil() }
    }
}

/// Box `r` drawn in `rect`: its state's dot and its name, its kind and state, the decisions
/// waiting, and its other lines; lit under the pointer, ringed with the keyboard on it.
fn paint(ui: &Ui, t: &Tokens, resp: &egui::Response, rect: egui::Rect, r: &Row, d: Drawn) {
    let p = ui.painter();
    let fill = if resp.hovered() { t.hover_row } else { t.surface };
    let corner = f32::from(SURFACE_RADIUS);
    p.rect(rect, corner, fill, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), corner + 2.0, Stroke::new(2.0, t.accent), egui::StrokeKind::Outside);
    }
    let m = crate::bidi::Mirror::new(rect);
    let inner = rect.shrink(INSET);
    let mut y = inner.min.y;
    p.circle_filled(m.pos(egui::pos2(inner.min.x + DOT_R, y + d.name.size().y / 2.0)), DOT_R, state_ink(t, r.state));
    let name_x = inner.min.x + DOT_R * 2.0 + TIGHT * 2.0;
    let mut place = |g: std::sync::Arc<egui::Galley>, x: f32, ink| {
        let h = g.size().y;
        p.galley(egui::pos2(m.start(x, g.size().x), y), g, ink);
        y += h + TIGHT;
    };
    place(d.name, name_x, t.text);
    place(d.state, inner.min.x, t.dim);
    if let Some(w) = d.waiting {
        place(w, inner.min.x, t.warn);
    }
    for line in d.lines {
        place(line, inner.min.x, t.text);
    }
}
