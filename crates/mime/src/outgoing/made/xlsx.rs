//! A table as an Excel workbook, written by `craft-xlsx` (the Craft apps' shared workbook
//! writer): a worksheet a sheet, its headings a first row in bold, each column as wide as what
//! it holds. Text is written as inline strings and never as a formula, so nothing the model
//! copied from mail runs when the workbook is opened; numbers and true/false keep their type.

use craft_xlsx::{
    Cell as XCell, CellRef, CellStyle, CellValue, Column, Document, Fill, Font, Pattern, PatternFill, Row, SheetEntry, SheetKind, StringItem, Styles,
    Visibility, Workbook, Worksheet, Xf,
};

use super::{Cell, Sheet, Table};

/// The longest sheet name Excel takes, and the characters it refuses in one.
const NAME_MOST: usize = 31;
const NAME_REFUSED: [char; 7] = ['[', ']', ':', '*', '?', '/', '\\'];
/// The name Excel keeps for itself (Track Changes' history sheet), and refuses as a sheet's.
const NAME_RESERVED: &str = "history";
/// A column's width, in characters, at the least and at the most.
const WIDTH_LEAST: usize = 8;
const WIDTH_MOST: usize = 60;
/// The cell format of the headings (the second in `cellXfs`: bold).
const HEADING_STYLE: u32 = 1;

pub(super) fn write(table: &Table) -> Result<Vec<u8>, String> {
    let names = sheet_names(&table.sheets);
    let sheets = names
        .iter()
        .zip(1u32..)
        .map(|(name, sheet_id)| SheetEntry {
            name: name.clone(),
            sheet_id,
            visibility: Visibility::Visible,
            rel_id: String::new(),
            kind: SheetKind::Worksheet,
            part: None,
        })
        .collect();
    let doc = Document {
        workbook: Workbook { sheets, ..Workbook::default() },
        styles: Some(styles()),
        worksheets: table.sheets.iter().map(|s| Some(worksheet(s))).collect(),
        ..Document::default()
    };
    doc.write().map_err(|e| format!("the workbook couldn't be written: {e}"))
}

/// A sheet's worksheet: its headings (bold) and rows, from A1, its columns as wide as they need.
fn worksheet(sheet: &Sheet) -> Worksheet {
    let mut rows = Vec::new();
    let mut widths: Vec<usize> = Vec::new();
    let mut widen = |col: usize, chars: usize| {
        if widths.len() <= col {
            widths.resize(col + 1, 0);
        }
        if let Some(w) = widths.get_mut(col) {
            *w = (*w).max(chars);
        }
    };
    let heading = !sheet.columns.is_empty();
    if heading {
        let cells = sheet
            .columns
            .iter()
            .zip(0u32..)
            .map(|(text, col)| {
                widen(col as usize, text.chars().count());
                XCell { at: CellRef::new(0, col), style: HEADING_STYLE, value: text_value(text), ..XCell::default() }
            })
            .collect();
        rows.push(Row { index: 0, cells, ..Row::default() });
    }
    for (row, index) in sheet.rows.iter().zip(u32::from(heading)..) {
        let cells = row
            .iter()
            .zip(0u32..)
            .filter_map(|(c, col)| {
                let c = c.as_ref()?;
                widen(col as usize, c.shown().chars().count());
                Some(XCell { at: CellRef::new(index, col), value: value(c), ..XCell::default() })
            })
            .collect();
        rows.push(Row { index, cells, ..Row::default() });
    }
    let columns = widths
        .iter()
        .zip(0u32..)
        .map(|(chars, col)| Column {
            first: col,
            last: col,
            width: Some(chars.saturating_add(2).clamp(WIDTH_LEAST, WIDTH_MOST) as f64),
            custom_width: true,
            ..Column::default()
        })
        .collect();
    let mut w = Worksheet { rows, ..Worksheet::default() };
    w.part.columns = columns;
    w
}

/// A cell's value as the workbook keeps it: text inline (never a formula), a number that isn't
/// finite as its text.
fn value(c: &Cell) -> CellValue {
    match c {
        Cell::Text(t) => text_value(t),
        Cell::Number(n) if n.is_finite() => CellValue::Number(*n),
        Cell::Number(_) => CellValue::Empty,
        Cell::Bool(b) => CellValue::Bool(*b),
    }
}

fn text_value(text: &str) -> CellValue {
    CellValue::Inline(StringItem::plain(text))
}

/// The styles a new workbook has: the usual font and its bold, the two fills and the border
/// every workbook has, and the cell formats of plain cells and of the headings.
fn styles() -> Styles {
    let font = |bold: bool| Font { name: Some("Calibri".into()), size: Some(11.0), bold: bold.then_some(true), ..Font::default() };
    let fill = |pattern| Fill::Pattern(PatternFill { pattern: Some(pattern), ..PatternFill::default() });
    let xf = |font_id| Xf { font_id, xf_id: Some(0), ..Xf::default() };
    Styles {
        fonts: vec![font(false), font(true)],
        fills: vec![fill(Pattern::None), fill(Pattern::Gray125)],
        borders: vec![Default::default()],
        cell_style_xfs: vec![Xf::default()],
        cell_xfs: vec![xf(0), xf(1)],
        cell_styles: vec![CellStyle { name: "Normal".into(), xf_id: 0, builtin_id: Some(0), ..CellStyle::default() }],
        ..Styles::default()
    }
}

/// The sheets' names as Excel takes them: none of the characters it refuses, no apostrophe
/// first or last, at most 31 characters, none empty, not the one Excel keeps for itself, and no
/// two the same (case aside).
pub(super) fn sheet_names(sheets: &[Sheet]) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(sheets.len());
    for (i, s) in sheets.iter().enumerate() {
        let clean: String = s.name.chars().map(|c| if NAME_REFUSED.contains(&c) || c.is_control() { ' ' } else { c }).collect();
        let clean = clean.trim().trim_matches('\'').trim();
        let base: String = if clean.is_empty() { format!("Sheet{}", i + 1) } else { clean.chars().take(NAME_MOST).collect() };
        let taken = |n: &str| n.to_lowercase() == NAME_RESERVED || names.iter().any(|t| t.to_lowercase() == n.to_lowercase());
        let mut name = base.clone();
        let mut n = 2usize;
        while taken(&name) {
            let suffix = format!(" ({n})");
            let room = NAME_MOST.saturating_sub(suffix.chars().count());
            name = format!("{}{suffix}", base.chars().take(room).collect::<String>().trim_end());
            n = n.saturating_add(1);
        }
        names.push(name);
    }
    names
}
