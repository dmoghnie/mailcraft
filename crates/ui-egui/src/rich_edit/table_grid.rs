//! Insert › Table (gap 21): a grid of squares, the table's size picked by pointing at it (its
//! columns across, its rows down) and clicking, or with the arrow keys and Enter.

use super::*;
use ops::Op;

/// The grid's size: a table of up to this many columns and rows is picked on it (a bigger one
/// is made by its command, `compose.insertTable`).
const COLUMNS: usize = 10;
const ROWS: usize = 8;
/// A square of the grid (the grid's own: no other control is this small), and the room after
/// it, on the 4-point grid.
const SQUARE: f32 = 16.0;
const SQUARE_GAP: f32 = 4.0;

/// The grid, in a drop-down: what's picked goes in `ops`.
pub(super) fn grid(ui: &mut Ui, t: &Tokens, ops: &mut Vec<Op>) {
    let id = ui.scope_id().with("table-grid");
    // The size picked with the keys, kept while the grid is open.
    let keyed: Option<(usize, usize)> = ui.data(|d| d.get_temp(id));
    let step = SQUARE + SQUARE_GAP;
    let size = vec2(COLUMNS as f32 * step, ROWS as f32 * step);
    // Its label over it: the size pointed at, else what it does.
    let label_at = ui.cursor().min;
    let label_h = crate::sizes::BODY + crate::sizes::GAP_S;
    ui.add_space(label_h);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let pointed = resp.hover_pos().filter(|p| rect.contains(*p)).map(|p| {
        let column = (((p.x - rect.min.x) / step) as usize).min(COLUMNS - 1);
        let row = (((p.y - rect.min.y) / step) as usize).min(ROWS - 1);
        (row + 1, column + 1)
    });
    let mut picked = pointed.or(keyed);
    if resp.has_focus() || keyed.is_some() {
        let (mut rows, mut columns) = picked.unwrap_or((1, 1));
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                columns = (columns + 1).min(COLUMNS);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                columns = columns.saturating_sub(1).max(1);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                rows = (rows + 1).min(ROWS);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                rows = rows.saturating_sub(1).max(1);
            }
        });
        if pointed.is_none() {
            picked = Some((rows, columns));
            ui.data_mut(|d| d.insert_temp(id, (rows, columns)));
        }
    }
    let p = ui.painter();
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let at = Rect::from_min_size(rect.min + vec2(column as f32 * step, row as f32 * step), vec2(SQUARE, SQUARE));
            let lit = picked.is_some_and(|(r, c)| row < r && column < c);
            let (fill, edge) = if lit { (t.accent_soft, t.accent) } else { (t.surface, t.border) };
            p.rect(at, crate::sizes::CONTROL_RADIUS, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        }
    }
    let picked_size = picked.map(|(rows, columns)| tf!("{columns} × {rows} table", columns = columns, rows = rows));
    // A screen reader is told the size picked too (painted, it's only seen), as the grid's value.
    resp.widget_info(|| egui::WidgetInfo {
        current_text_value: picked_size.clone(),
        ..egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tl!("Insert table"))
    });
    let label = picked_size.unwrap_or_else(|| tl!("Insert table").to_string());
    p.text(label_at, egui::Align2::LEFT_TOP, label, theme::regular(crate::sizes::BODY), t.text);
    let enter = resp.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if let Some((rows, columns)) = picked.filter(|_| resp.clicked() || enter) {
        ops.push(Op::Table(rows, columns));
        ui.data_mut(|d| d.remove::<(usize, usize)>(id));
        ui.close();
    }
}
