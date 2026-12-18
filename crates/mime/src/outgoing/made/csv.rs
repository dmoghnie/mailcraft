//! A table as a CSV file (RFC 4180): one sheet, its headings the first record, fields quoted
//! where they hold a comma, a quote or a line break, records ending CRLF. UTF-8 with a byte order
//! mark, which Excel needs to read anything but ASCII right. A text that a spreadsheet would read
//! as a formula (`=`, `+`, `-`, `@`, a tab or a carriage return first) starts with an apostrophe:
//! what the model copied from mail never runs when the file is opened.

use super::{Cell, Table, number};

/// What starts a file: UTF-8's byte order mark.
pub(super) const BOM: &str = "\u{feff}";

/// The characters a spreadsheet reads a cell that starts with as a formula.
const FORMULA_STARTS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

pub(super) fn write(table: &Table) -> Result<Vec<u8>, String> {
    let [sheet] = table.sheets.as_slice() else {
        return Err("a CSV file holds one sheet: give one, or make an xlsx".into());
    };
    let mut out = String::from(BOM);
    if !sheet.columns.is_empty() {
        record(&mut out, sheet.columns.iter().map(|c| field(c)));
    }
    for row in &sheet.rows {
        record(&mut out, row.iter().map(|c| c.as_ref().map(cell).unwrap_or_default()));
    }
    Ok(out.into_bytes())
}

/// One record, its fields separated by commas, ended by CRLF.
fn record(out: &mut String, fields: impl Iterator<Item = String>) {
    for (i, f) in fields.enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&f);
    }
    out.push_str("\r\n");
}

fn cell(c: &Cell) -> String {
    match c {
        Cell::Text(t) => field(t),
        Cell::Number(n) => number(*n),
        Cell::Bool(_) => c.shown(),
    }
}

/// A text as a field: guarded against reading as a formula, then quoted when it must be.
pub(super) fn field(text: &str) -> String {
    let guarded = if text.starts_with(FORMULA_STARTS) { format!("'{text}") } else { text.to_string() };
    if guarded.contains([',', '"', '\r', '\n']) { format!("\"{}\"", guarded.replace('"', "\"\"")) } else { guarded }
}
