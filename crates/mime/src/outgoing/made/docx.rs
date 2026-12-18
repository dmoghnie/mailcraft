//! A text as a Word document, on the Craft apps' word model (`craft-wordmodel`) and written by
//! their DOCX writer (`craft-docx`): the title in the Title style, headings in Heading 1 to 3,
//! paragraphs a line each, bullets a bulleted list, tables in Table Grid with their headings in
//! bold. Word's built-in styles come with it, so it looks as a document begun in Word does.

use std::sync::Arc;

use craft_wordmodel::props::NumRef;
use craft_wordmodel::{Block as WBlock, Blocks, CharProps, Document, ListKind, Numbering, Paragraph, Table as WTable, para_block};

use super::{Block, Cell, Text};

/// A table's width across the page, in points (a Letter page's, less its margins).
const TABLE_WIDTH: f32 = 468.0;

pub(super) fn write(text: &Text) -> Result<Vec<u8>, String> {
    let mut doc = Document::new();
    let mut numbering = Numbering::default();
    let mut body: Blocks = Vec::new();
    let title = text.title.trim();
    if !title.is_empty() {
        body.push(para_block(Paragraph::with_text(&one_line(title), CharProps::default()).styled("Title")));
        doc.core.title = one_line(title);
    }
    for b in &text.blocks {
        match b {
            Block::Heading { text, level } => {
                let style = format!("Heading{}", Block::level(*level));
                body.push(para_block(Paragraph::with_text(&one_line(text), CharProps::default()).styled(&style)));
            }
            Block::Paragraph { text } => {
                body.extend(text.lines().map(|line| para_block(Paragraph::with_text(line, CharProps::default()))));
            }
            Block::Bullets { items } => {
                let num = numbering.add_list(ListKind::Bullet);
                for item in items {
                    let mut p = Paragraph::with_text(&one_line(item), CharProps::default()).styled("ListParagraph");
                    p.props.numbering = Some(NumRef { num, level: 0 });
                    body.push(para_block(p));
                }
            }
            Block::Table { columns, rows } => {
                if let Some(t) = table(columns, rows) {
                    body.push(Arc::new(WBlock::Table(t)));
                }
            }
        }
    }
    doc.body = body;
    doc.numbering = Arc::new(numbering);
    // A story ends with a paragraph, and holds one at least: Word repairs a file that doesn't.
    doc.ensure_nonempty();
    craft_docx::write(&doc).map_err(|e| format!("the document couldn't be written: {e}"))
}

/// A table of `rows`, under a row of `columns` in bold when there are any; none when it has no
/// cells.
fn table(columns: &[String], rows: &[Vec<Option<Cell>>]) -> Option<WTable> {
    let heading = !columns.is_empty();
    let width = rows.iter().map(Vec::len).chain([columns.len()]).max().unwrap_or(0);
    let count = rows.len() + usize::from(heading);
    if width == 0 || count == 0 {
        return None;
    }
    let mut t = WTable::new(count, width, TABLE_WIDTH);
    let bold = CharProps { bold: Some(true), ..CharProps::default() };
    let texts = heading
        .then(|| (columns.iter().map(|c| Some(c.clone())).collect::<Vec<_>>(), bold.clone()))
        .into_iter()
        .chain(rows.iter().map(|r| (r.iter().map(|c| c.as_ref().map(Cell::shown)).collect(), CharProps::default())));
    for (row, (cells, props)) in t.rows.iter_mut().zip(texts) {
        for (cell, text) in row.cells.iter_mut().zip(cells) {
            let text = text.unwrap_or_default();
            cell.blocks = text.split('\n').map(|line| para_block(Paragraph::with_text(line, props.clone()))).collect();
        }
    }
    Some(t)
}

/// `text` on one line: its line breaks as spaces (a heading, a title or an item is one
/// paragraph).
fn one_line(text: &str) -> String {
    text.split(['\r', '\n']).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ")
}
