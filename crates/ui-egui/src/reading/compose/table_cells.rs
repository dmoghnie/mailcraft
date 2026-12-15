//! A table's cells changed where they stand (gap 21): a click on a cell types in it, a message
//! editor of its own (its text formatted from the ribbon, with the editor's shortcuts and
//! right-click menu; Tab to the next cell, Escape back to the text); its right-click menu puts
//! rows and columns in and takes them out. Each change is the table written again
//! ([`mailcraft_engine::Compose::edit_table`]), undone with Undo in the text. A cell holding a
//! table of its own (one merged down several rows) isn't typed in; its row's menu still works.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use mailcraft_engine::Compose;
use mime::TableEdit;
use mime::layout::{Block, Cell};
use mime::rich::Styles;

use super::*;

/// The cell being typed in: its message, its table (its place in [`Compose::tables`]), its row
/// and place in the row, and its text as typed, with its formatting.
pub(crate) struct TableCell {
    compose: u64,
    table: usize,
    at: (usize, usize),
    text: String,
    styles: Styles,
    /// Its own editor: the ribbon, the shortcuts and the right-click menu work on it.
    ed: rich_edit::Editor,
    /// It had the keyboard: the keyboard gone to something else ends it.
    had_focus: bool,
    /// An undo step was taken for what's typed in it.
    stepped: bool,
}

impl TableCell {
    /// Cell `at` of table `table` of message `compose`, holding `text` with `styles`, the cursor
    /// at its end once it's drawn.
    fn open(compose: u64, table: usize, at: (usize, usize), text: String, mut styles: Styles) -> TableCell {
        styles.fit(&text);
        let mut ed = rich_edit::Editor::new(editor_id(compose, table, at));
        // As tall as its text, with no hint in it.
        ed.min_height = Some(0.0);
        ed.keeps_escape = true;
        let end = text.chars().count();
        ed.refocus = Some(end..end);
        TableCell { compose, table, at, text, styles, ed, had_focus: false, stepped: false }
    }

    /// A message of its own standing in for the cell while its editor is drawn or its ribbon
    /// works on it: its text, in the look a table's cell is written in (no font of the
    /// message's).
    fn scratch(&self, sending: bool) -> Compose {
        Compose { id: self.ed.id, body: self.text.clone(), styles: self.styles.clone(), sending, ..Default::default() }
    }

    /// Its text box's id.
    fn text_id(&self) -> egui::Id {
        rich_edit::text_id(self.ed.id)
    }

    /// Keep what `scratch` holds now: whether it changed.
    fn took(&mut self, scratch: Compose) -> bool {
        let mut styles = scratch.styles;
        styles.fit(&scratch.body);
        if scratch.body == self.text && styles == self.styles {
            return false;
        }
        (self.text, self.styles) = (scratch.body, styles);
        true
    }
}

/// The id of a cell's editor: never a message's own, a block of a reply's original
/// ([`super::super::quote::cell_id`], bit 62) or one of the editors' in dialogs (the top ids).
fn editor_id(compose: u64, table: usize, at: (usize, usize)) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    ("table-cell", compose, table, at).hash(&mut h);
    (h.finish() >> 3) | 1 << 61
}

/// Do `f` with the cell being typed in of `c` standing in for its text, and its own editor (the
/// ribbon, while a cell is typed in): what `f` changed is kept in the table, an undo step taken
/// in `ed`, the message's editor, first. `None` with no cell being typed in.
pub(super) fn with_cell<R>(
    cell: &mut Option<TableCell>,
    c: &mut Compose,
    ed: &mut rich_edit::Editor,
    f: impl FnOnce(&mut Compose, &mut rich_edit::Editor) -> R,
) -> Option<R> {
    let a = cell.as_mut().filter(|a| a.compose == c.id)?;
    let mut scratch = a.scratch(c.sending);
    let r = f(&mut scratch, &mut a.ed);
    if a.took(scratch) {
        keep(a, c, ed);
    }
    Some(r)
}

/// What's typed in cell `a` written into its table, an undo step taken first in `ed`.
fn keep(a: &mut TableCell, c: &mut Compose, ed: &mut rich_edit::Editor) {
    if !a.stepped {
        rich_edit::step(ed, c);
        a.stepped = true;
    }
    c.edit_table(a.table, &TableEdit::Cell { row: a.at.0, cell: a.at.1, text: a.text.clone(), styles: a.styles.clone() });
}

/// What's chosen from a cell's right-click menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    DeleteRow,
    DeleteColumn,
    DeleteTable,
}

/// What one table's drawing was asked, and its cells' text (`None` for one not typed in).
#[derive(Default)]
pub(super) struct Asked {
    grid: Vec<Vec<Option<(String, Styles)>>>,
    clicked: Option<(usize, usize)>,
    typed: bool,
    /// The cell being typed in was drawn.
    drawn: bool,
    menu: Option<((usize, usize), Choice)>,
}

/// Where a cell is while it's drawn: the cell's own (the drawing walks the same layout).
fn cell_at(c: &Cell) -> usize {
    std::ptr::from_ref(c).addr()
}

/// The cells of one table, as its drawing comes to them.
pub(super) struct Cells<'a> {
    compose: u64,
    table: usize,
    /// Each top-level cell by where it is, to its row and place.
    places: HashMap<usize, (usize, usize)>,
    /// The block of text that's all a cell holds, by where it is, to the cell's row and place.
    texts: HashMap<usize, (usize, usize)>,
    /// The cell being typed in, when it's this table's.
    active: Option<&'a mut TableCell>,
    enabled: bool,
    /// The colours of the page the table is on.
    tokens: Tokens,
    pub(super) asked: Asked,
}

impl<'a> Cells<'a> {
    pub(super) fn new(blocks: &[Block], compose: u64, table: usize, active: Option<&'a mut TableCell>, enabled: bool, tokens: Tokens) -> Self {
        let (mut places, mut texts, mut grid) = (HashMap::new(), HashMap::new(), Vec::new());
        if let Some(Block::Table(t)) = blocks.first() {
            for (r, row) in t.rows.iter().enumerate() {
                let mut line = Vec::with_capacity(row.len());
                for (k, cell) in row.iter().enumerate() {
                    places.insert(cell_at(cell), (r, k));
                    let text = mime::table_cell_rich(cell);
                    if let (Some(_), [Block::Text(lines)]) = (&text, cell.blocks.as_slice()) {
                        texts.insert(super::super::quote::block_at(lines), (r, k));
                    }
                    line.push(text);
                }
                grid.push(line);
            }
        }
        let active = active.filter(|a| a.compose == compose && a.table == table);
        Cells { compose, table, places, texts, active, enabled, tokens, asked: Asked { grid, ..Asked::default() } }
    }

    fn typed_in(&self, at: (usize, usize)) -> bool {
        self.active.as_ref().is_some_and(|a| a.at == at) && self.texts.values().any(|v| *v == at)
    }
}

impl CellEdit for Cells<'_> {
    fn edit(&mut self, ui: &mut Ui, lines: &mime::RichText, page: [u8; 3], acts: &mut Vec<Action>) -> bool {
        let Some(&at) = self.texts.get(&super::super::quote::block_at(lines)) else { return false };
        let Some(a) = self.active.as_deref_mut().filter(|a| a.at == at) else { return false };
        let mut scratch = a.scratch(!self.enabled);
        // Its colours read against its cell, as the reading pane draws them.
        let tokens = Tokens { surface: egui::Color32::from_rgb(page[0], page[1], page[2]), ..self.tokens };
        let menu = &mut self.asked.menu;
        // Its right-click menu: the editor's, then the cell's rows and columns.
        let mut rows_and_columns = |ui: &mut Ui| cell_menu(ui, at, menu);
        let more: Option<&mut dyn FnMut(&mut Ui)> = if self.enabled { Some(&mut rows_and_columns) } else { None };
        rich_edit::body_with(ui, &tokens, &mut a.ed, &mut scratch, None, acts, more);
        let id = a.text_id();
        // Named as the cell was before it was typed in.
        ui.ctx().accesskit_node_builder(id, |n| n.set_label(tl!("Table cell")));
        a.had_focus |= ui.memory(|m| m.has_focus(id));
        self.asked.typed |= a.took(scratch);
        self.asked.drawn = true;
        true
    }

    fn cell(&mut self, ui: &mut Ui, cell: &Cell, rect: Rect) {
        let Some(&at) = self.places.get(&cell_at(cell)) else { return };
        if self.typed_in(at) {
            return;
        }
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let resp = ui.interact(rect, egui::Id::unique(("table-cell", self.compose, self.table, at)), sense);
        let typed = self.texts.values().any(|v| *v == at);
        crate::widgets::named(ui, &resp, tl!("Table cell"), self.enabled && typed, None);
        if resp.clicked() && typed {
            self.asked.clicked = Some(at);
        }
        if self.enabled {
            let menu = &mut self.asked.menu;
            crate::menus::right_click(&resp, |ui| cell_menu(ui, at, menu));
            if typed {
                resp.on_hover_cursor(egui::CursorIcon::Text);
            }
        }
    }
}

/// A cell's right-click menu: rows and columns put in beside it, and taken out.
fn cell_menu(ui: &mut Ui, at: (usize, usize), out: &mut Option<((usize, usize), Choice)>) {
    let mut pick = |ui: &mut Ui, label: &str, choice: Choice| {
        if ui.button(label).clicked() {
            *out = Some((at, choice));
            ui.close();
        }
    };
    pick(ui, tl!("Insert row above"), Choice::RowAbove);
    pick(ui, tl!("Insert row below"), Choice::RowBelow);
    pick(ui, tl!("Insert column to the left"), Choice::ColumnLeft);
    pick(ui, tl!("Insert column to the right"), Choice::ColumnRight);
    ui.separator();
    pick(ui, tl!("Delete row"), Choice::DeleteRow);
    pick(ui, tl!("Delete column"), Choice::DeleteColumn);
    pick(ui, tl!("Delete table"), Choice::DeleteTable);
}

/// Before the tables are drawn: Tab, Shift+Tab and Escape in the cell being typed in, taken
/// before its text box sees them (Tab would leave it for the next control). `Some(true)`: to the
/// cell before; `Some(false)`: the one after.
pub(super) fn keys(st: &mut UiState, ui: &mut Ui, c: &Compose, ed: &mut rich_edit::Editor) -> Option<bool> {
    let a = st.table_cell.as_ref().filter(|a| a.compose == c.id)?;
    if !ui.memory(|m| m.has_focus(a.text_id())) {
        return None;
    }
    let (back, next, escape) = ui.input_mut(|i| {
        use egui::{Key, Modifiers};
        (i.consume_key(Modifiers::SHIFT, Key::Tab), i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::Escape))
    });
    if escape {
        // Back to the text, after the table.
        let place = c.table_places().into_iter().find_map(|(n, r)| (n == a.table).then_some(r.end));
        st.table_cell = None;
        if let Some(end) = place {
            ed.refocus = Some(end..end);
        }
        return None;
    }
    if back {
        Some(true)
    } else if next {
        Some(false)
    } else {
        None
    }
}

/// After a table is drawn: what was typed in its cell kept, the cell clicked typed in, Tab gone
/// to the next cell, the menu's choice made; the cell let go of once the keyboard (`focused`)
/// is elsewhere.
pub(super) fn apply(
    st: &mut UiState,
    c: &mut Compose,
    ed: &mut rich_edit::Editor,
    table: usize,
    asked: Asked,
    tab: Option<bool>,
    focused: Option<egui::Id>,
) {
    let id = c.id;
    let ours = |a: &TableCell| a.compose == id && a.table == table;
    let rows: Vec<usize> = asked.grid.iter().map(Vec::len).collect();
    let text_of = |at: (usize, usize)| asked.grid.get(at.0).and_then(|r| r.get(at.1)).cloned().flatten();
    if asked.typed
        && let Some(a) = st.table_cell.as_mut().filter(|a| ours(a))
    {
        keep(a, c, ed);
    }
    if let Some((at, choice)) = asked.menu {
        rich_edit::step(ed, c);
        st.table_cell = None;
        let (row, cell) = at;
        let e = match choice {
            Choice::RowAbove => TableEdit::InsertRow { row, below: false },
            Choice::RowBelow => TableEdit::InsertRow { row, below: true },
            Choice::ColumnLeft => TableEdit::InsertColumn { row, cell, right: false },
            Choice::ColumnRight => TableEdit::InsertColumn { row, cell, right: true },
            Choice::DeleteRow => TableEdit::DeleteRow { row },
            Choice::DeleteColumn => TableEdit::DeleteColumn { row, cell },
            Choice::DeleteTable => {
                c.delete_table(table);
                return;
            }
        };
        c.edit_table(table, &e);
        return;
    }
    let open = |at: (usize, usize)| text_of(at).map(|(text, styles)| TableCell::open(id, table, at, text, styles));
    if let Some(at) = asked.clicked {
        st.table_cell = open(at);
        return;
    }
    if let Some(back) = tab
        && let Some(a) = st.table_cell.as_ref().filter(|a| ours(a))
    {
        let mut at = a.at;
        // The next cell that can be typed in, row by row; Tab in the last makes a row after it.
        loop {
            let Some(next) = step(&rows, at, back) else {
                if back {
                    return;
                }
                rich_edit::step(ed, c);
                if c.edit_table(table, &TableEdit::InsertRow { row: rows.len().saturating_sub(1), below: true }) {
                    st.table_cell = Some(TableCell::open(c.id, table, (rows.len(), 0), String::new(), Styles::plain("")));
                }
                return;
            };
            at = next;
            if let Some(cell) = open(at) {
                st.table_cell = Some(cell);
                return;
            }
        }
    }
    // The cell let go of: the keyboard went to something else (not to its own Link dialog or
    // menu; a click on the ribbon leaves it with nothing), or it isn't there any more.
    if let Some(a) = st.table_cell.as_ref().filter(|a| ours(a)) {
        let elsewhere = focused.is_some_and(|f| f != a.text_id());
        let gone = !asked.drawn || (a.had_focus && a.ed.refocus.is_none() && elsewhere && !rich_edit::busy(&a.ed));
        if gone {
            st.table_cell = None;
        }
    }
}

/// The cell after `at` (before it with `back`), row by row; `None` past the end.
fn step(rows: &[usize], at: (usize, usize), back: bool) -> Option<(usize, usize)> {
    let (r, k) = at;
    if back {
        if k > 0 {
            return Some((r, k - 1));
        }
        let r = r.checked_sub(1)?;
        Some((r, rows.get(r)?.checked_sub(1)?))
    } else {
        if k + 1 < *rows.get(r)? {
            return Some((r, k + 1));
        }
        (r + 1..rows.len()).find(|n| rows.get(*n).is_some_and(|w| *w > 0)).map(|n| (n, 0))
    }
}
