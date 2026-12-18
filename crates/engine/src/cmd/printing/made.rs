//! A text MailCraft's AI makes (`mailcraft_mime::made::Text`) as a PDF, laid out and written by
//! `mailcraft-print` with the fonts the open message prints in: its title at the top, headings
//! in bold and larger, paragraphs a line each, bullets, and tables with a line under each row
//! and their headings shaded.

use mailcraft_mime::made::{self, Block, Cell};
use mailcraft_print as print;

use super::*;

/// The sizes of headings of levels 1 to 3, in points.
const HEADING_SIZES: [f32; 3] = [16.0, 13.5, 12.0];
/// A table's lines and the shade of its headings.
const LINE: [u8; 3] = [0xC8, 0xC8, 0xC8];
const SHADE: [u8; 3] = [0xEE, 0xEE, 0xEE];

fn run(text: &str) -> print::Run {
    print::Run { text: text.to_string(), ..Default::default() }
}

/// An empty line, between blocks.
fn gap() -> Vec<print::Run> {
    vec![run("")]
}

fn heading(text: &str, level: u8) -> print::Block {
    let size = HEADING_SIZES.get(usize::from(Block::level(level)).saturating_sub(1)).copied();
    let line = vec![print::Run { bold: true, size, ..run(text.trim()) }];
    print::Block::Text(vec![gap(), line])
}

fn cell(text: &str, heading: bool) -> print::Cell {
    let lines = text.lines().map(|l| vec![print::Run { bold: heading, ..run(l) }]).collect();
    print::Cell {
        blocks: vec![print::Block::Text(lines)],
        background: heading.then_some(SHADE),
        padding: Some([3.0, 4.0, 3.0, 4.0]),
        borders: [None, None, Some(print::Line { width: 0.5, color: LINE }), None],
        ..Default::default()
    }
}

fn table(columns: &[String], rows: &[Vec<Option<Cell>>]) -> print::Block {
    let width = rows.iter().map(Vec::len).chain([columns.len()]).max().unwrap_or(0);
    let mut all: Vec<Vec<print::Cell>> = Vec::with_capacity(rows.len() + 1);
    if !columns.is_empty() {
        all.push((0..width).map(|i| cell(columns.get(i).map_or("", String::as_str), true)).collect());
    }
    for r in rows {
        all.push((0..width).map(|i| cell(&r.get(i).and_then(Option::as_ref).map(Cell::shown).unwrap_or_default(), false)).collect());
    }
    print::Block::Table(print::Table { rows: all, width: Some(print::Width::Percent(100.0)), ..Default::default() })
}

/// The blocks `text` is printed as.
fn blocks(text: &made::Text) -> Vec<print::Block> {
    let mut out = Vec::with_capacity(text.blocks.len());
    for b in &text.blocks {
        match b {
            Block::Heading { text, level } => out.push(heading(text, *level)),
            Block::Paragraph { text } => {
                let mut lines: Vec<Vec<print::Run>> = text.lines().map(|l| vec![run(l)]).collect();
                lines.push(gap());
                out.push(print::Block::Text(lines));
            }
            Block::Bullets { items } => {
                let mut lines: Vec<Vec<print::Run>> = items.iter().map(|i| vec![run(&format!("•  {}", i.trim()))]).collect();
                lines.push(gap());
                out.push(print::Block::Text(lines));
            }
            Block::Table { columns, rows } => {
                out.push(table(columns, rows));
                out.push(print::Block::Text(vec![gap()]));
            }
        }
    }
    out
}

impl Session {
    /// `text` as a PDF, titled with its title (`name`, the file's, when it has none); why not,
    /// when it's past the caps (`mailcraft_mime::made`).
    pub(crate) fn made_pdf(&self, text: &made::Text, name: &str) -> Result<Vec<u8>, String> {
        text.checked()?;
        let title = if text.title.trim().is_empty() { name.to_string() } else { text.title.trim().to_string() };
        let doc = print::Doc { title, blocks: blocks(text), paper: self.print_paper, ..Default::default() };
        made::within(self.pdf_of(&doc))
    }
}
