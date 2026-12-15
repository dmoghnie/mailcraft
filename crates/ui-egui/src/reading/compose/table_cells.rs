//! A table's cells changed where they stand (gap 21): a click on a cell types in it (its text as
//! plain text, Tab to the next cell, Escape back to the text); its right-click menu puts rows and
//! columns in and takes them out. Each change is the table written again
//! ([`mailcraft_engine::Compose::edit_table`]), undone with Undo in the text. A cell holding a
//! table of its own (one merged down several rows) isn't typed in; its row's menu still works.

use std::collections::HashMap;

use mailcraft_engine::Compose;
use mime::TableEdit;
use mime::layout::{Block, Cell};

use super::*;

/// The cell being typed in: its message, its table (its place in [`Compose::tables`]), its row
/// and place in the row, and its text as typed.
pub(crate) struct TableCell {
    compose: u64,
    table: usize,
    at: (usize, usize),
    text: String,
    /// The formatting of the text as it was last kept ([`TableCell::kept`]), which the text's
    /// changes are followed with.
    styles: mime::rich::Styles,
    kept: String,
    /// Give it the keyboard when it's next drawn.
    focus: bool,
    /// It had the keyboard: a frame without it ends it.
    had_focus: bool,
    /// An undo step was taken for what's typed in it.
    stepped: bool,
    /// Its right-click menu cuts and copies: something was selected in it.
    copies: bool,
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
    grid: Vec<Vec<Option<(String, mime::rich::Styles)>>>,
    clicked: Option<(usize, usize)>,
    typed: bool,
    /// The cell being typed in was drawn.
    drawn: bool,
    menu: Option<((usize, usize), Choice)>,
}

/// The id of the text box of a table's cell.
fn cell_id(compose: u64, table: usize, at: (usize, usize)) -> egui::Id {
    egui::Id::unique(("table-cell-text", compose, table, at))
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
    pub(super) asked: Asked,
}

impl<'a> Cells<'a> {
    pub(super) fn new(blocks: &[Block], compose: u64, table: usize, active: Option<&'a mut TableCell>, enabled: bool) -> Self {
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
        Cells { compose, table, places, texts, active, enabled, asked: Asked { grid, ..Asked::default() } }
    }

    fn typed_in(&self, at: (usize, usize)) -> bool {
        self.active.as_ref().is_some_and(|a| a.at == at) && self.texts.values().any(|v| *v == at)
    }
}

impl CellEdit for Cells<'_> {
    fn edit(&mut self, ui: &mut Ui, lines: &mime::RichText, _page: [u8; 3], _acts: &mut Vec<Action>) -> bool {
        let Some(&at) = self.texts.get(&super::super::quote::block_at(lines)) else { return false };
        let Some(a) = self.active.as_deref_mut().filter(|a| a.at == at) else { return false };
        let id = cell_id(self.compose, self.table, at);
        let edit = egui::TextEdit::multiline(&mut a.text)
            .id(id)
            .font(theme::regular(crate::sizes::BODY))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_rows(1)
            .desired_width(ui.available_width())
            // Tab goes to the next cell and Escape back to the text ([`keys`]): kept from egui,
            // which otherwise moves the keyboard to the next control on Tab and lets go of it on
            // Escape before anything is drawn, so the message's own Escape closed it.
            .event_filter(egui::EventFilter { tab: true, escape: true, horizontal_arrows: true, vertical_arrows: true })
            .interactive(self.enabled);
        let resp = ui.add(edit);
        // Named as the cell was before it was typed in: a text box with no hint has no name.
        ui.ctx().accesskit_node_builder(resp.id, |n| n.set_label(tl!("Table cell")));
        if std::mem::take(&mut a.focus) {
            resp.request_focus();
        }
        a.had_focus |= resp.has_focus();
        self.asked.typed |= resp.changed();
        self.asked.drawn = true;
        if self.enabled {
            // One menu: the text box's Cut, Copy and Paste, then the cell's rows and columns (the
            // text boxes' own menu opened over it too, under the same id).
            crate::app::own_menu(ui.ctx(), id);
            if resp.secondary_clicked() {
                a.copies = crate::app::selection_back(ui.ctx(), id);
            }
            let (menu, copies) = (&mut self.asked.menu, a.copies);
            crate::menus::right_click(&resp, |ui| {
                crate::app::edit_items(ui, id, copies);
                ui.separator();
                cell_menu(ui, at, menu);
            });
        }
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
    if !ui.memory(|m| m.has_focus(cell_id(a.compose, a.table, a.at))) {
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
        if !a.stepped {
            rich_edit::step(ed, c);
            a.stepped = true;
        }
        let typing = a.styles.style(a.kept.chars().count().saturating_sub(1)).for_typing();
        a.styles.edit(&a.kept, &a.text, &typing);
        a.kept.clone_from(&a.text);
        c.edit_table(table, &TableEdit::Cell { row: a.at.0, cell: a.at.1, text: a.text.clone(), styles: a.styles.clone() });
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
    let open = |at: (usize, usize)| {
        text_of(at).map(|(text, styles)| TableCell {
            compose: id,
            table,
            at,
            kept: text.clone(),
            text,
            styles,
            focus: true,
            had_focus: false,
            stepped: false,
            copies: false,
        })
    };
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
                    st.table_cell = Some(TableCell {
                        compose: c.id,
                        table,
                        at: (rows.len(), 0),
                        text: String::new(),
                        styles: mime::rich::Styles::plain(""),
                        kept: String::new(),
                        focus: true,
                        had_focus: false,
                        stepped: false,
                        copies: false,
                    });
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
    // The cell let go of: the keyboard went elsewhere, or it isn't there any more.
    if let Some(a) = st.table_cell.as_ref().filter(|a| ours(a)) {
        let gone = !asked.drawn || (a.had_focus && !a.focus && focused != Some(cell_id(a.compose, a.table, a.at)));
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
