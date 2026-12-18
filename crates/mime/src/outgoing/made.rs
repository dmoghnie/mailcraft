//! Files MailCraft's AI makes for the person: a table (sheets of rows) written as a CSV file or
//! an Excel workbook, a text (a title and blocks: headings, paragraphs, bullets, tables) written
//! as a Word document. A text's PDF is drawn by `mailcraft-print`, which the engine calls with
//! the fonts it has (`engine/src/cmd/printing/made.rs`).
//!
//! What's given comes from a model, which may have copied it from mail: every size is capped
//! ([`CELLS_MOST`], [`BLOCKS_MOST`], [`OUTPUT_MOST`]…) before anything is written, and nothing
//! from it is ever written as a formula (a CSV cell that would read as one starts with an
//! apostrophe; a workbook's text is inline strings). Pure, and wasm too.

use serde::{Deserialize, Serialize};

mod csv;
mod docx;
mod xlsx;

#[cfg(test)]
mod tests;

/// The most cells (a heading row's among them) a table's sheets hold, all together.
pub const CELLS_MOST: usize = 50_000;
/// The most sheets in a table.
pub const SHEETS_MOST: usize = 20;
/// The most columns in a sheet.
pub const COLUMNS_MOST: usize = 256;
/// The most blocks in a text; a table's rows and a list's items count one each.
pub const BLOCKS_MOST: usize = 500;
/// The most columns in a text's table (a page is only so wide).
pub const TEXT_COLUMNS_MOST: usize = 20;
/// The most characters in one cell, heading, item or paragraph (Excel's own limit for a cell).
pub const CHARS_MOST: usize = 32_767;
/// The most characters of text in all.
pub const TEXT_MOST: usize = 2_000_000;
/// The largest file made, in bytes.
pub const OUTPUT_MOST: usize = 5 << 20;

/// The formats MailCraft's AI writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Csv,
    Xlsx,
    Docx,
    Pdf,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Csv, Format::Xlsx, Format::Docx, Format::Pdf];

    /// The format named (`csv`, `xlsx`, `docx`, `pdf`, a leading dot and case aside).
    pub fn parse(name: &str) -> Option<Format> {
        let name = name.trim().trim_start_matches('.').to_ascii_lowercase();
        Format::ALL.into_iter().find(|f| f.extension() == name)
    }

    /// Its file names' extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Xlsx => "xlsx",
            Format::Docx => "docx",
            Format::Pdf => "pdf",
        }
    }

    /// Its MIME type.
    pub fn mime(self) -> &'static str {
        match self {
            Format::Csv => "text/csv",
            Format::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Format::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Format::Pdf => "application/pdf",
        }
    }

    /// Whether it's made from a [`Table`] (else from a [`Text`]).
    pub fn is_table(self) -> bool {
        matches!(self, Format::Csv | Format::Xlsx)
    }
}

/// A cell's value: text, a number or true/false; `null` (an empty cell) is a `None` beside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Cell {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Cell {
    /// As it's shown: a number without a fraction it doesn't have, `TRUE` or `FALSE`.
    pub fn shown(&self) -> String {
        match self {
            Cell::Text(t) => t.clone(),
            Cell::Number(n) => number(*n),
            Cell::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        }
    }

    fn chars(&self) -> usize {
        match self {
            Cell::Text(t) => t.chars().count(),
            _ => 0,
        }
    }
}

/// A number as a CSV file or a page says it, as a workbook writes it (whole numbers without `.0`,
/// `E` for an exponent); nothing for one that isn't finite.
pub(crate) fn number(n: f64) -> String {
    if n.is_finite() { craft_xlsx::num(n) } else { String::new() }
}

/// One sheet: its name, its columns' headings (a first row, when there are any) and its rows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sheet {
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<Cell>>>,
}

/// What a CSV file or a workbook is made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub sheets: Vec<Sheet>,
}

/// One block of a text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    /// A heading, level 1 to 3 (1 when not said).
    Heading {
        text: String,
        #[serde(default)]
        level: u8,
    },
    /// A paragraph; each line in it a paragraph of its own.
    Paragraph { text: String },
    /// A bulleted list.
    Bullets { items: Vec<String> },
    /// A table: its columns' headings, when it has any, and its rows.
    Table {
        #[serde(default)]
        columns: Vec<String>,
        rows: Vec<Vec<Option<Cell>>>,
    },
}

impl Block {
    /// A heading's level, 1 to 3.
    pub fn level(level: u8) -> u8 {
        level.clamp(1, 3)
    }
}

/// What a Word document or a PDF is made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    pub title: String,
    pub blocks: Vec<Block>,
}

/// Why it can't be made with more than `most` of `what`.
fn too_many(what: &str, most: usize) -> String {
    format!("too many {what}: at most {most}")
}

/// Counts what's given against the caps: characters of text in all, and of one piece.
#[derive(Default)]
struct Count {
    chars: usize,
}

impl Count {
    fn text(&mut self, chars: usize) -> Result<(), String> {
        if chars > CHARS_MOST {
            return Err(format!("a cell, heading, item or paragraph is too long: at most {CHARS_MOST} characters"));
        }
        self.chars = self.chars.saturating_add(chars);
        if self.chars > TEXT_MOST { Err(format!("too much text: at most {TEXT_MOST} characters in all")) } else { Ok(()) }
    }
}

impl Table {
    /// It within the caps, with at least one sheet; why not.
    pub fn checked(&self) -> Result<(), String> {
        if self.sheets.is_empty() {
            return Err("give at least one sheet".into());
        }
        if self.sheets.len() > SHEETS_MOST {
            return Err(too_many("sheets", SHEETS_MOST));
        }
        let (mut cells, mut count) = (0usize, Count::default());
        for sheet in &self.sheets {
            let widest = sheet.rows.iter().map(Vec::len).chain([sheet.columns.len()]).max().unwrap_or(0);
            if widest > COLUMNS_MOST {
                return Err(too_many("columns in a sheet", COLUMNS_MOST));
            }
            count.text(sheet.name.chars().count().min(CHARS_MOST))?;
            for c in &sheet.columns {
                count.text(c.chars().count())?;
            }
            cells = cells.saturating_add(sheet.columns.len());
            for row in &sheet.rows {
                cells = cells.saturating_add(row.len());
                if cells > CELLS_MOST {
                    return Err(too_many("cells", CELLS_MOST));
                }
                for c in row.iter().flatten() {
                    count.text(c.chars())?;
                }
            }
            if cells > CELLS_MOST {
                return Err(too_many("cells", CELLS_MOST));
            }
        }
        Ok(())
    }
}

impl Text {
    /// It within the caps, with something to say; why not.
    pub fn checked(&self) -> Result<(), String> {
        if self.blocks.is_empty() && self.title.trim().is_empty() {
            return Err("give a title or at least one block".into());
        }
        let mut count = Count::default();
        count.text(self.title.chars().count())?;
        let mut blocks = 0usize;
        for b in &self.blocks {
            blocks = blocks.saturating_add(1);
            match b {
                Block::Heading { text, .. } | Block::Paragraph { text } => count.text(text.chars().count())?,
                Block::Bullets { items } => {
                    blocks = blocks.saturating_add(items.len());
                    for i in items {
                        count.text(i.chars().count())?;
                    }
                }
                Block::Table { columns, rows } => {
                    blocks = blocks.saturating_add(rows.len());
                    let widest = rows.iter().map(Vec::len).chain([columns.len()]).max().unwrap_or(0);
                    if widest > TEXT_COLUMNS_MOST {
                        return Err(too_many("columns in a table", TEXT_COLUMNS_MOST));
                    }
                    for c in columns {
                        count.text(c.chars().count())?;
                    }
                    for c in rows.iter().flatten().flatten() {
                        count.text(c.chars())?;
                    }
                }
            }
            if blocks > BLOCKS_MOST {
                return Err(too_many("blocks (a table's rows and a list's items each count)", BLOCKS_MOST));
            }
        }
        Ok(())
    }
}

/// `table` as a CSV file (one sheet) or a workbook; why not.
pub fn write_table(format: Format, table: &Table) -> Result<Vec<u8>, String> {
    table.checked()?;
    let bytes = match format {
        Format::Csv => csv::write(table)?,
        Format::Xlsx => xlsx::write(table)?,
        Format::Docx | Format::Pdf => return Err(format!("a {} is made from a text, not a table", format.extension())),
    };
    within(bytes)
}

/// `text` as a Word document; why not. A PDF is drawn by `mailcraft-print`.
pub fn write_docx(text: &Text) -> Result<Vec<u8>, String> {
    text.checked()?;
    within(docx::write(text)?)
}

/// `bytes`, when they're no more than [`OUTPUT_MOST`].
pub fn within(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if bytes.len() > OUTPUT_MOST {
        return Err(format!("the file would be larger than {} MB: make it smaller", OUTPUT_MOST >> 20));
    }
    Ok(bytes)
}

/// The name a file made in `format` goes by: `name` made safe to save under, with the format's
/// extension (in place of another one it ends with); `file` when it's empty.
pub fn file_name(name: &str, format: Format) -> String {
    let ext = format.extension();
    let trimmed = name.trim();
    let stem = match trimmed.rsplit_once('.') {
        Some((stem, e)) if e.eq_ignore_ascii_case(ext) || Format::parse(e).is_some() => stem,
        _ => trimmed,
    };
    let stem = if stem.trim().is_empty() { "file" } else { stem };
    // Room for the extension under the longest name kept.
    let stem: String = stem.chars().take(120).collect();
    crate::sanitize_filename(&format!("{stem}.{ext}"))
}
