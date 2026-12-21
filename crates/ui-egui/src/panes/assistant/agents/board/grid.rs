//! The board's boxes, in a grid as wide as the pane allows: the list's search and filters over
//! them, then a box for each agent the search and filter leave: the Assistant, MailCraft's other
//! agents (those that need the person first, then those at work, then the rest), then the
//! outside clients. A click, or Enter or Space on the box with the keyboard, expands it; arrow
//! keys go from box to box.

use egui::{Key as Pressed, Modifiers, Sense, Stroke, Ui, vec2};
use mailcraft_engine::Session;

use super::super::list::{self, DOT_R, INSET, TIGHT, state_ink};
use super::super::{Key, Row, State};
use super::facts::{self, Facts};
use super::{BOX_LEAST, box_id, expand};
use crate::sizes::{BODY, CAPTION, GAP_M, SURFACE_RADIUS};
use crate::theme::{self, Tokens};
use crate::{Action, UiState};

/// The board: its search and filters, and the boxes they leave.
pub(super) fn show(s: &Session, st: &mut UiState, ui: &mut Ui, rows: &[Row], acts: &mut Vec<Action>) {
    let all: Vec<&Row> = rows.iter().collect();
    let listed = list::search_and_filters(s, st, ui, &all, acts);
    if listed.is_empty() {
        list::nothing_listed(st, ui);
        return;
    }
    let boxes: Vec<(&Row, Facts)> = listed.iter().map(|r| (*r, facts::of(s, st, r))).collect();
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
                name_it(ui, &resp, r, f);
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

/// What a screen reader is told of box `r`: its name and state; and as its description, the
/// rest: what it's for, the decisions waiting, its instances, what it's doing, when it runs next
/// and how its last run went, its model and what it cost today, and what it's granted.
fn name_it(ui: &Ui, resp: &egui::Response, r: &Row, f: &Facts) {
    let name = format!("{}, {}", r.name, r.state.label());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let described = lines(f).into_iter().map(|line| line.text).collect::<Vec<_>>().join(", ");
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_description(described.as_str()));
}

/// How a line of a box is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ink {
    /// A caption, dim: most of a box.
    Quiet,
    /// The decisions waiting: a caption that stands out.
    Waiting,
    /// What it's doing: body text.
    Doing,
}

/// A line of a box under its name and state.
struct Line {
    text: String,
    ink: Ink,
}

/// The lines a box has under its name and state, in order: what it's for, the decisions
/// waiting, its instances, what it's doing, then the rest.
fn lines(f: &Facts) -> Vec<Line> {
    let quiet = |text: &str| Line { text: text.to_string(), ink: Ink::Quiet };
    let mut out = Vec::new();
    if !f.purpose.is_empty() {
        out.push(quiet(&f.purpose));
    }
    if f.decisions > 0 {
        let n = crate::i18n::number(u64::try_from(f.decisions).unwrap_or(u64::MAX));
        out.push(Line { text: tf!("Decisions waiting: {n}", n = n), ink: Ink::Waiting });
    }
    out.push(quiet(&f.counts));
    if !f.doing.is_empty() {
        out.push(Line { text: f.doing.clone(), ink: Ink::Doing });
    }
    out.extend(f.quiet.iter().filter(|text| !text.is_empty()).map(|text| quiet(text)));
    out
}

/// The most rows a line of a box wraps to: a model's name with where it runs and its cost, or
/// the accounts it reads, is read whole in a narrow box; past them it ends in "…".
const ROWS_MOST: usize = 2;

/// `text` wrapped at whole words into at most [`ROWS_MOST`] rows of `width`.
fn wrapped(ui: &Ui, text: &str, font: egui::FontId, color: egui::Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(1.0));
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: ROWS_MOST, break_anywhere: false, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// A box laid out: its lines' words, and how tall it is.
struct Drawn {
    name: std::sync::Arc<egui::Galley>,
    state: std::sync::Arc<egui::Galley>,
    lines: Vec<std::sync::Arc<egui::Galley>>,
    height: f32,
}

impl Drawn {
    fn of(ui: &Ui, t: &Tokens, r: &Row, f: &Facts, box_w: f32) -> Drawn {
        let inner = (box_w - 2.0 * INSET).max(1.0);
        // Its state, in words, at the end of its name's line: the name gives way to it.
        let state_ink = if r.state == State::Failed { t.danger } else { t.dim };
        let state = crate::widgets::one_line(ui, r.state.label(), theme::regular(CAPTION), state_ink, inner * 0.5);
        let named_w = (inner - DOT_R * 2.0 - TIGHT * 2.0 - state.size().x - TIGHT * 2.0).max(1.0);
        let name = crate::widgets::one_line(ui, &r.name, theme::semibold(BODY), t.text, named_w);
        let failed = r.state == State::Failed;
        let lines: Vec<_> = lines(f)
            .into_iter()
            .map(|line| {
                let (font, ink) = match line.ink {
                    Ink::Quiet => (theme::regular(CAPTION), t.dim),
                    Ink::Waiting => (theme::semibold(CAPTION), t.warn),
                    Ink::Doing => (theme::regular(BODY), if failed { t.danger } else { t.text }),
                };
                wrapped(ui, &line.text, font, ink, inner)
            })
            .collect();
        let first = name.size().y.max(state.size().y);
        let (sum, n) = lines.iter().map(|l| l.size().y).fold((first, 1.0), |(sum, n), h| (sum + h, n + 1.0));
        Drawn { name, state, lines, height: (2.0 * INSET + sum + TIGHT * (n - 1.0)).ceil() }
    }
}

/// Box `r` drawn in `rect`: its state's dot and its name, its state in words at that line's
/// end, then its other lines; lit under the pointer, ringed with the keyboard on it.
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
    let first = d.name.size().y.max(d.state.size().y);
    p.circle_filled(m.pos(egui::pos2(inner.min.x + DOT_R, y + first / 2.0)), DOT_R, state_ink(t, r.state));
    let name_x = inner.min.x + DOT_R * 2.0 + TIGHT * 2.0;
    p.galley(egui::pos2(m.start(name_x, d.name.size().x), y + (first - d.name.size().y) / 2.0), d.name, t.text);
    let state_x = inner.max.x - d.state.size().x;
    p.galley(egui::pos2(m.start(state_x, d.state.size().x), y + (first - d.state.size().y) / 2.0), d.state, t.dim);
    y += first + TIGHT;
    for line in d.lines {
        let h = line.size().y;
        p.galley(egui::pos2(m.start(inner.min.x, line.size().x), y), line, t.text);
        y += h + TIGHT;
    }
}
