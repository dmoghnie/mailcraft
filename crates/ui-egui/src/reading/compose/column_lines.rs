//! A table's columns made wider or narrower in a message being written (gap 21): the line between
//! two columns is dragged, a line drawn where it's going; let go, the columns either side of it
//! are as wide as it left them ([`mime::TableEdit::Widths`]), which Undo takes back.

use egui::{Rangef, Rect, Sense, Ui};
use mailcraft_engine::mime;

/// Narrowest a column is left by a line dragged, in points.
const NARROWEST: f32 = 24.0;
/// How wide the grip over a column's line is, in points.
const GRIP: f32 = 6.0;

/// A table's column lines as drawn.
#[derive(Debug, PartialEq)]
pub(super) struct Lines {
    /// Where each is, from the table's left edge to its right: one more than its columns.
    xs: Vec<f32>,
    /// Down which stretches each is drawn: beside the cells ending at it (a cell merged across
    /// it has none there).
    downs: Vec<Vec<Rangef>>,
}

/// Where a table's column lines are drawn: each column's cells (`columns`, row by row as
/// written, from [`mime::table_columns`]) placed by where they were drawn (`rects`, by row and
/// place in it). `None` when a line isn't drawn, or they aren't left to right (a pane too
/// narrow draws columns one under another).
pub(super) fn lines(columns: &[Vec<(usize, usize)>], rects: &[((usize, usize), Rect)]) -> Option<Lines> {
    let n = columns.iter().flatten().map(|&(_, right)| right).max()?;
    let mut xs: Vec<Option<f32>> = vec![None; n.checked_add(1)?];
    let mut downs = vec![Vec::new(); n + 1];
    for &((r, k), rect) in rects {
        let Some(&(left, right)) = columns.get(r).and_then(|row| row.get(k)) else { continue };
        if let Some(x) = xs.get_mut(left) {
            x.get_or_insert(rect.left());
        }
        if let Some(x) = xs.get_mut(right) {
            x.get_or_insert(rect.right());
        }
        if let Some(d) = downs.get_mut(right) {
            d.push(rect.y_range());
        }
    }
    let xs: Vec<f32> = xs.into_iter().collect::<Option<_>>()?;
    xs.windows(2).all(|w| w.first().zip(w.get(1)).is_some_and(|(a, b)| a < b)).then_some(Lines { xs, downs })
}

/// The grips over the lines between a table's columns, beside the cells ending at each: one
/// dragged shows where it's going, down the table (`ys`); let go elsewhere, each column's width
/// it leaves, in pixels.
pub(super) fn grips(ui: &mut Ui, id: egui::Id, lines: &Lines, ys: Rangef, colour: egui::Color32) -> Option<Vec<u32>> {
    let xs = &lines.xs;
    let mut out = None;
    for (b, w) in xs.windows(3).enumerate() {
        let (Some(&before), Some(&x), Some(&after)) = (w.first(), w.get(1), w.get(2)) else { continue };
        for (n, down) in lines.downs.get(b + 1).into_iter().flatten().enumerate() {
            let grip = Rect::from_x_y_ranges(Rangef::new(x - GRIP / 2.0, x + GRIP / 2.0), *down);
            let resp = ui.interact(grip, id.with(("column-line", b, n)), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            if !(resp.dragged() || resp.drag_stopped()) {
                continue;
            }
            // Each column either side kept at least the narrowest (where both fit).
            let pointer = ui.ctx().input(|i| i.pointer.latest_pos()).map_or(x, |p| p.x);
            let to = pointer.min(after - NARROWEST).max(before + NARROWEST);
            if resp.dragged() {
                ui.painter().vline(to, ys, egui::Stroke::new(1.0, colour));
            }
            if resp.drag_stopped() && (to - x).abs() >= 1.0 {
                out = Some(widths(xs, b + 1, to));
            }
        }
    }
    out
}

/// The columns' widths, in whole pixels (one at least), with line `at` of `xs` moved to `to`.
fn widths(xs: &[f32], at: usize, to: f32) -> Vec<u32> {
    let moved: Vec<f32> = xs.iter().enumerate().map(|(i, &x)| if i == at { to } else { x }).collect();
    moved
        .windows(2)
        .map(|w| {
            let width = w.get(1).copied().unwrap_or_default() - w.first().copied().unwrap_or_default();
            // A float in range of u32 (the cast saturates, and the engine caps it again).
            width.round().max(1.0) as u32
        })
        .collect()
}

/// The widths `drawn` (in the points it was drawn in) as the table `blocks` has them written, for
/// a table in pixels wider than its `room`: drawn narrower than it is, its columns shared out,
/// and each of them, not just the two beside the line, would have been written as narrow as
/// drawn. Their total is then the table's own, each in proportion to how it was drawn.
pub(super) fn as_written(drawn: Vec<u32>, blocks: &[mime::layout::Block], room: f32) -> Vec<u32> {
    let Some(mime::layout::Block::Table(t)) = blocks.first() else { return drawn };
    let total: u64 = drawn.iter().map(|w| u64::from(*w)).sum();
    let Some(written) = written_px(t).filter(|w| *w as f32 > room && *w > total && total > 0) else { return drawn };
    // Each line where it was drawn, in proportion, so the widths come to the table's.
    let (mut so_far, mut before) = (0u64, 0u64);
    drawn
        .into_iter()
        .map(|w| {
            so_far = so_far.saturating_add(u64::from(w));
            let line = so_far.saturating_mul(written) / total;
            let width = line.saturating_sub(before).max(1);
            before = line;
            u32::try_from(width).unwrap_or(u32::MAX)
        })
        .collect()
}

/// How wide a table is written, in pixels: its own width, or its widest row of cells each in
/// pixels; `None` for one that's a share of its room, or whose cells say nothing.
fn written_px(t: &mime::layout::Table) -> Option<u64> {
    use mime::layout::Width;
    match t.width {
        Some(Width::Px(w)) => Some(u64::from(w)),
        Some(Width::Percent(_)) => None,
        None => t
            .rows
            .iter()
            .filter_map(|row| row.iter().map(|c| if let Some(Width::Px(w)) = c.width { Some(u64::from(w)) } else { None }).sum::<Option<u64>>())
            .max(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cell drawn from `x0` to `x1` in row `row`, 20 tall.
    fn at(x0: f32, x1: f32, row: f32) -> Rect {
        Rect::from_x_y_ranges(Rangef::new(x0, x1), Rangef::new(row * 20.0, row * 20.0 + 20.0))
    }

    /// Lines from cells drawn side by side, a merged one spanning two columns; none when the
    /// cells are drawn one under another, or a line isn't drawn.
    #[test]
    fn lines_are_where_the_cells_were_drawn() {
        let columns = vec![vec![(0, 2), (2, 3)], vec![(0, 1), (1, 2), (2, 3)]];
        let rects = [((0, 0), at(0.0, 200.0, 0.0)), ((0, 1), at(200.0, 300.0, 0.0)), ((1, 0), at(0.0, 120.0, 1.0)), ((1, 1), at(120.0, 200.0, 1.0))];
        let drawn = lines(&columns, &rects).expect("lines");
        assert_eq!(drawn.xs, [0.0, 120.0, 200.0, 300.0]);
        let (top, bottom) = (rects[0].1.y_range(), rects[2].1.y_range());
        assert_eq!(drawn.downs, [vec![], vec![bottom], vec![top, bottom], vec![top]], "none across the merged cell");
        assert_eq!(lines(&columns, &rects[..2]), None, "the line between the first two isn't drawn");
        let stacked = [((0, 0), at(0.0, 300.0, 0.0)), ((0, 1), at(0.0, 300.0, 1.0)), ((1, 0), at(0.0, 300.0, 2.0)), ((1, 1), at(0.0, 300.0, 3.0))];
        assert_eq!(lines(&columns, &stacked), None);
        assert_eq!(widths(&[0.0, 120.0, 200.0, 300.0], 1, 150.4), [150, 50, 100]);
    }
}
