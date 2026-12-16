//! Tables made and changed in a message being written (gap 21): a table made from nothing
//! (Insert › Table), a cell's text and its formatting changed where it stands, rows and columns
//! put in and taken out, cells merged and split. Each is the table laid out with its cells in
//! their rows as written ([`layout::grid_layout`]), changed on its grid ([`grid`]), and written
//! again as MailCraft writes a pasted one ([`PastedTable`]): a plain table, its looks inline,
//! nothing of a script or a style sheet, cells spanning columns and rows as `colspan` and
//! `rowspan`. A cell holding a table of its own keeps what it holds.

use crate::layout::{self, Align, Block, Cell, Line, Table, VAlign, Width};
use crate::rich::{self, Styles};

use super::{PastedTable, TABLE_CODE_MAX};

mod grid;
use grid::Grid;

/// Most columns a table made or changed here has (as many as a word processor's).
pub const TABLE_COLUMNS_MAX: usize = 63;
/// Most cells a table made or changed here has: past them a table isn't laid out again.
pub const TABLE_EDIT_CELLS_MAX: usize = layout::MAX_CELLS;

/// The lines around each cell of a table made here: thin and black, as a word processor's
/// plain grid.
const GRID_LINE: Line = Line { width: 1, color: [0, 0, 0] };

/// What a table's text is made of when none of its cells has any yet: something on each of
/// its lines, so it has a place in the message's text (a no-break space a cell).
const BLANK_CELL: &str = "\u{a0}";

/// A change to a table, its rows and its cells counted from 0, a cell by its place in its row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableEdit {
    /// The cell's text with its formatting (its lines apart by `\n`): bold, italic, underline,
    /// strikethrough, code, sizes, typefaces, colours and links; its first paragraph's alignment
    /// is the cell's. Pictures, lists and indents aren't kept in a cell.
    Cell {
        row: usize,
        cell: usize,
        text: String,
        styles: Styles,
    },
    /// An empty row like this one, above it or below.
    InsertRow {
        row: usize,
        below: bool,
    },
    /// An empty column beside the cell's, to its left or right.
    InsertColumn {
        row: usize,
        cell: usize,
        right: bool,
    },
    DeleteRow {
        row: usize,
    },
    /// The columns the cell is in.
    DeleteColumn {
        row: usize,
        cell: usize,
    },
    /// The cell and the one after it in its row (`down`: the one below it) one cell, spanning
    /// the columns and rows both did (and those of any cell sticking out between them), its
    /// text theirs, one paragraph after another.
    Merge {
        row: usize,
        cell: usize,
        down: bool,
    },
    /// A cell spanning several columns or rows as many cells, its text in the first.
    Split {
        row: usize,
        cell: usize,
    },
    /// Each column as wide as these, left to right, in pixels as drawn (a column's line
    /// dragged): a table whose cells are shares of it keeps them shares.
    Widths(Vec<u32>),
}

/// A table changed: what it is now, or gone (its last row or column taken out).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edited {
    Table(PastedTable),
    Gone,
}

/// A table of `rows` × `columns` empty cells, as wide as the message, its columns alike, with
/// lines around each cell; `None` past [`TABLE_COLUMNS_MAX`] or [`TABLE_EDIT_CELLS_MAX`].
pub fn new_table(rows: usize, columns: usize) -> Option<PastedTable> {
    if rows == 0 || columns == 0 || columns > TABLE_COLUMNS_MAX || rows.checked_mul(columns)? > TABLE_EDIT_CELLS_MAX {
        return None;
    }
    let cell = Cell {
        blocks: vec![empty_text()],
        width: Some(Width::Percent(share(1, columns))),
        span: 1,
        borders: [Some(GRID_LINE); 4],
        valign: VAlign::Top,
        ..Default::default()
    };
    let t = Table { rows: vec![vec![cell; columns]; rows], width: Some(Width::Percent(100)), ..Default::default() };
    written(t)
}

/// A table of MailCraft's writing read again (a draft opened again): laid out and written again,
/// so what the server kept isn't sent as it is, empty cells and all. `None` without a table.
pub fn own_table(code: &str) -> Option<PastedTable> {
    let mut t = first_table(layout::grid_layout(&layout::inline_css(code), true))?;
    let mut blocks = [Block::Table(t)];
    // Pictures stay behind, as a pasted table's.
    layout::each_span(&mut blocks, &mut |sp| sp.image = None);
    let [Block::Table(taken)] = blocks else { return None };
    t = taken;
    super::no_pictures_behind(&mut t);
    if t.rows.iter().map(Vec::len).sum::<usize>() == 0 {
        return None;
    }
    written(t)
}

/// A table's code laid out to be drawn and changed: each of its cells holding text (an empty
/// one an empty block of it), so each has a place to type in. Empty when it isn't a table.
pub fn table_blocks(code: &str) -> Vec<Block> {
    match first_table(layout::table_layout(code)) {
        Some(mut t) => {
            editable(&mut t);
            vec![Block::Table(t)]
        }
        None => Vec::new(),
    }
}

/// A cell's text, as plain text (its lines apart by `\n`; nothing when it's all spaces);
/// `None` when it holds more than text (a table of its own, boxes over it).
pub fn table_cell_text(cell: &Cell) -> Option<String> {
    table_cell_rich(cell).map(|(text, _)| text)
}

/// A cell's text with its formatting, to change ([`TableEdit::Cell`]): its blocks of text a
/// paragraph after another, each lined up as the cell; nothing when it's all spaces. `None` when
/// it holds more than text (a table of its own, boxes over it).
pub fn table_cell_rich(cell: &Cell) -> Option<(String, Styles)> {
    if !cell.overlays.is_empty() || cell.blocks.iter().any(|b| matches!(b, Block::Table(_))) {
        return None;
    }
    let (mut text, mut styles) = (String::new(), Styles::plain(""));
    for (n, (lines, _)) in layout::text_blocks(&cell.blocks).into_iter().enumerate() {
        let (t, st) = super::cell_rich(lines, cell.align);
        if n > 0 {
            rich::append(&mut text, &mut styles, "\n", &Styles::plain("\n"));
        }
        rich::append(&mut text, &mut styles, &t, &st);
    }
    if text.trim().is_empty() {
        return Some((String::new(), Styles::plain("")));
    }
    styles.fit(&text);
    Some((text, styles))
}

/// Each cell of `t`'s columns, row by row as written (a cell spanning rows in its first): from
/// the first it covers to past its last, on its grid of columns. `None` without a table, or
/// one too big to be changed.
pub fn table_columns(t: &PastedTable) -> Option<Vec<Vec<(usize, usize)>>> {
    let table = first_table(layout::grid_layout(&t.code, true))?;
    Some(Grid::of(table)?.columns_by_row())
}

/// Each cell of `t`'s columns, row by row as written ([`table_columns`]); `None` for a grid too big.
pub(super) fn grid_columns(t: &Table) -> Option<Vec<Vec<(usize, usize)>>> {
    Some(Grid::of(t.clone())?.columns_by_row())
}

/// `t` changed by `e`; `None` when it's no change (a cell that isn't there, text as it was) or
/// the table would be too big.
pub fn edit_table(t: &PastedTable, e: &TableEdit) -> Option<Edited> {
    let mut table = first_table(layout::grid_layout(&t.code, true))?;
    editable(&mut table);
    let TableEdit::Cell { row, cell, text, styles } = e else {
        // Written again as it was (widths as they were): no change.
        return changed(table, e).filter(|out| !matches!(out, Edited::Table(new) if new.code == t.code));
    };
    let c = table.rows.get_mut(*row)?.get_mut(*cell)?;
    let (was, was_styles) = table_cell_rich(c)?;
    let align = first_align(text, styles);
    if rich::to_spans(&was, &was_styles) == rich::to_spans(text, styles) && (text.trim().is_empty() || align == c.align) {
        return None;
    }
    c.blocks = vec![Block::Text(rich::to_spans(text, styles))];
    if !text.trim().is_empty() {
        c.align = align;
    }
    written(table).map(Edited::Table)
}

/// `table` changed by `e`, one of its rows, columns or cells spanning them, on its grid.
fn changed(table: Table, e: &TableEdit) -> Option<Edited> {
    let mut shape = Table { rows: Vec::new(), ..table.clone() };
    let mut g = Grid::of(table)?;
    match e {
        TableEdit::Cell { .. } => return None,
        TableEdit::InsertRow { row, below } => {
            // Below a cell merged down several rows: after them.
            let end = g.row_end(*row)?;
            if g.cells().saturating_add(g.columns()) > TABLE_EDIT_CELLS_MAX {
                return None;
            }
            g.insert_row(if *below { end } else { *row }, *row);
        }
        TableEdit::DeleteRow { row } => {
            if !g.delete_row(*row) {
                return None;
            }
        }
        TableEdit::InsertColumn { row, cell, right } => {
            let (left, end) = g.columns_of(*row, *cell)?;
            if g.columns() >= TABLE_COLUMNS_MAX || g.cells().saturating_add(g.row_count()) > TABLE_EDIT_CELLS_MAX {
                return None;
            }
            g.insert_column(if *right { end } else { left });
            g.even_widths();
        }
        TableEdit::DeleteColumn { row, cell } => {
            let (left, end) = g.columns_of(*row, *cell)?;
            g.delete_columns(left, end);
            g.even_widths();
        }
        // The columns stay as wide as they were: the merged cell as wide as those it takes in,
        // the cells split from it as their columns.
        TableEdit::Merge { row, cell, down } => g.merge(*row, *cell, *down)?,
        TableEdit::Split { row, cell } => {
            g.split(*row, *cell)?;
            if g.cells() > TABLE_EDIT_CELLS_MAX {
                return None;
            }
        }
        TableEdit::Widths(drawn) => {
            let total = g.set_widths(drawn, matches!(shape.width, Some(Width::Percent(_))))?;
            // A table as wide as so many pixels is as wide as its columns now.
            if matches!(shape.width, Some(Width::Px(_))) {
                shape.width = Some(Width::Px(total));
            }
        }
    }
    let mut table = g.into_table(shape);
    table.rows.retain(|r| !r.is_empty());
    if table.rows.is_empty() {
        return Some(Edited::Gone);
    }
    written(table).map(Edited::Table)
}

fn first_table(blocks: Vec<Block>) -> Option<Table> {
    blocks.into_iter().find_map(|b| match b {
        Block::Table(t) => Some(t),
        Block::Text(_) => None,
    })
}

fn empty_text() -> Block {
    Block::Text(vec![Vec::new()])
}

/// Each cell holding nothing holds an empty block of text.
fn editable(t: &mut Table) {
    for cell in t.rows.iter_mut().flatten() {
        if cell.blocks.is_empty() {
            cell.blocks.push(empty_text());
        }
    }
}

/// `t` as MailCraft writes a table, with its text; `None` when its code is too long.
fn written(mut t: Table) -> Option<PastedTable> {
    editable(&mut t);
    let text = own_text(&t);
    let code = super::code_of(&[Block::Table(t)]);
    (code.len() <= TABLE_CODE_MAX).then_some(PastedTable { code, text })
}

/// A table's text ([`super::text_of`]); when no cell has any, a no-break space a cell, so it
/// still has a place in the message.
fn own_text(t: &Table) -> String {
    let text = super::text_of(t);
    if !text.trim().is_empty() {
        return text;
    }
    t.rows.iter().map(|row| vec![BLANK_CELL; row.len()].join("\t")).collect::<Vec<_>>().join("\n")
}

/// How a cell's text lines up: as its first paragraph.
fn first_align(text: &str, styles: &Styles) -> Align {
    let mut st = styles.clone();
    st.fit(text);
    match st.para(0).align {
        rich::Align::Left => Align::Left,
        rich::Align::Center => Align::Center,
        rich::Align::Right => Align::Right,
    }
}

/// An empty cell in the place of `c`: its looks (lines, colour, width, alignment), no content.
fn blank_like(c: &Cell) -> Cell {
    Cell { blocks: vec![empty_text()], background_image: None, overlays: Vec::new(), height: None, ..c.clone() }
}

fn span(c: &Cell) -> usize {
    usize::from(c.span.max(1))
}

/// `part` columns of `whole`, as a share of 100.
fn share(part: usize, whole: usize) -> u8 {
    u8::try_from((part.saturating_mul(100) / whole.max(1)).clamp(1, 100)).unwrap_or(100)
}

#[cfg(test)]
mod tests;
