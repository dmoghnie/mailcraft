//! Tables made and changed in a message being written (gap 21): a table made from nothing
//! (Insert › Table), a cell's text and its formatting changed where it stands, rows and columns
//! put in and taken out. Each is the table laid out ([`layout::table_layout`]), changed, and written again as
//! MailCraft writes a pasted one ([`PastedTable`]): a plain table, its looks inline, nothing of
//! a script or a style sheet. A cell holding a table of its own (a cell merged down several
//! rows is read as one) keeps what it holds: only its row can be put in or taken out.

use crate::layout::{self, Align, Block, Cell, Line, Table, VAlign, Width};
use crate::rich::{self, Styles};

use super::{PastedTable, TABLE_CODE_MAX};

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
    let mut t = first_table(layout::table_layout(&layout::inline_css(code)))?;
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

/// `t` changed by `e`; `None` when it's no change (a cell that isn't there, text as it was) or
/// the table would be too big.
pub fn edit_table(t: &PastedTable, e: &TableEdit) -> Option<Edited> {
    let mut table = first_table(layout::table_layout(&t.code))?;
    editable(&mut table);
    match e {
        TableEdit::Cell { row, cell, text, styles } => {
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
        }
        TableEdit::InsertRow { row, below } => {
            let like: Vec<Cell> = table.rows.get(*row)?.iter().map(blank_like).collect();
            if cells(&table).saturating_add(like.len()) > TABLE_EDIT_CELLS_MAX {
                return None;
            }
            table.rows.insert(row + usize::from(*below), like);
        }
        TableEdit::DeleteRow { row } => {
            if *row >= table.rows.len() {
                return None;
            }
            table.rows.remove(*row);
        }
        TableEdit::InsertColumn { row, cell, right } => {
            let (start, span) = place_in_row(table.rows.get(*row)?, *cell)?;
            if columns(&table) >= TABLE_COLUMNS_MAX || cells(&table).saturating_add(table.rows.len()) > TABLE_EDIT_CELLS_MAX {
                return None;
            }
            insert_column(&mut table, if *right { start + span } else { start });
            even_widths(&mut table);
        }
        TableEdit::DeleteColumn { row, cell } => {
            let (start, span) = place_in_row(table.rows.get(*row)?, *cell)?;
            delete_columns(&mut table, start, start + span);
            even_widths(&mut table);
        }
    }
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

fn cells(t: &Table) -> usize {
    t.rows.iter().map(Vec::len).sum()
}

fn span(c: &Cell) -> usize {
    usize::from(c.span.max(1))
}

/// How many columns the table has: its widest row's, spans counted.
fn columns(t: &Table) -> usize {
    t.rows.iter().map(|r| r.iter().map(span).sum::<usize>()).max().unwrap_or(0)
}

/// The column cell `n` of `row` starts in, and how many it spans.
fn place_in_row(row: &[Cell], n: usize) -> Option<(usize, usize)> {
    let c = row.get(n)?;
    Some((row.iter().take(n).map(span).sum(), span(c)))
}

/// An empty column put in before column `at` (at the end, past the last): in each row, a cell
/// like its neighbour; a cell spanning across `at` spans one more instead.
fn insert_column(t: &mut Table, at: usize) {
    for row in &mut t.rows {
        let mut start = 0;
        let mut put = None;
        for (k, c) in row.iter_mut().enumerate() {
            let s = span(c);
            if start == at {
                put = Some(k);
                break;
            }
            if start < at && at < start + s {
                c.span = c.span.saturating_add(1);
                put = Some(usize::MAX);
                break;
            }
            start += s;
        }
        match put {
            Some(usize::MAX) => {}
            Some(k) => {
                let like = row.get(k).map(|c| Cell { span: 1, ..blank_like(c) }).unwrap_or_default();
                row.insert(k, like);
            }
            None => {
                let like = row.last().map(|c| Cell { span: 1, ..blank_like(c) }).unwrap_or_default();
                row.push(like);
            }
        }
    }
}

/// Columns `from..to` taken out: a cell all in them goes, one spanning past them spans fewer.
fn delete_columns(t: &mut Table, from: usize, to: usize) {
    for row in &mut t.rows {
        let mut start = 0;
        let mut kept = Vec::with_capacity(row.len());
        for mut c in row.drain(..) {
            let s = span(&c);
            let overlap = to.min(start + s).saturating_sub(from.max(start));
            start += s;
            if overlap >= s {
                continue;
            }
            c.span = u16::try_from(s - overlap).unwrap_or(1).max(1);
            kept.push(c);
        }
        *row = kept;
    }
}

/// A table whose cells' widths are shares of it (a table made here) keeps its columns alike
/// once one is put in or taken out; one whose cells are measured in pixels keeps them.
fn even_widths(t: &mut Table) {
    let mut all = t.rows.iter().flatten();
    let shares = all.clone().any(|c| matches!(c.width, Some(Width::Percent(_)))) && !all.any(|c| matches!(c.width, Some(Width::Px(_))));
    if !shares {
        return;
    }
    let n = columns(t).max(1);
    for c in t.rows.iter_mut().flatten() {
        c.width = Some(Width::Percent(share(span(c), n)));
    }
}

/// `part` columns of `whole`, as a share of 100.
fn share(part: usize, whole: usize) -> u8 {
    u8::try_from((part.saturating_mul(100) / whole.max(1)).clamp(1, 100)).unwrap_or(100)
}

#[cfg(test)]
mod tests;
