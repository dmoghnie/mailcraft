//! The tables the text converter is given, when they nest deep ([`super::for_converter`]): which
//! stay tables, and the rest read as blocks.

use super::*;

/// The parts of a table that hold nothing (`<col>`, which never closes): left out with it.
const TABLE_COLUMNS: &[&str] = &["col", "colgroup"];

/// A table in `html`, in the order they open ([`tables`]).
pub(super) struct Table {
    /// The table it's in, by its place in the list.
    pub(super) parent: Option<usize>,
    /// Tables around it.
    pub(super) depth: usize,
    /// Cells straight in it (not in a table in one).
    pub(super) cells: usize,
    /// Bytes from its start to its end (to the message's end when it's left open).
    pub(super) size: usize,
}

/// The tables of `html` as its tags nest them, in one pass ([`tags`]).
pub(super) fn tables(html: &str) -> Vec<Table> {
    let mut tables: Vec<Table> = Vec::new();
    // The tables open, by their place in `tables`, and where each starts.
    let mut open: Vec<(usize, usize)> = Vec::new();
    tags(html, |name, end, range| {
        match (name, end) {
            ("table", false) => {
                tables.push(Table { parent: open.last().map(|o| o.0), depth: open.len(), cells: 0, size: 0 });
                open.push((tables.len() - 1, range.start));
            }
            ("table", true) => {
                if let Some((i, start)) = open.pop()
                    && let Some(t) = tables.get_mut(i)
                {
                    t.size = range.end.saturating_sub(start);
                }
            }
            ("td" | "th", false) => {
                if let Some(t) = open.last().and_then(|o| tables.get_mut(o.0)) {
                    t.cells = t.cells.saturating_add(1);
                }
            }
            _ => {}
        }
        true
    });
    for (i, start) in open {
        if let Some(t) = tables.get_mut(i) {
            t.size = html.len().saturating_sub(start);
        }
    }
    tables
}

/// Which of `tables` stay tables for the text converter, for a message of `len` bytes: those
/// with columns (more than one cell), the outermost first, while fewer than [`MAX_KEPT`] of them
/// are around one and they hold no more than [`KEPT_WORK`] times the message in all.
pub(super) fn kept(tables: &[Table], len: usize) -> Vec<bool> {
    let mut order: Vec<usize> = (0..tables.len()).collect();
    // The outermost first, in the order they come; a table's own before those in it.
    order.sort_by_key(|&i| tables.get(i).map_or(0, |t| t.depth));
    let mut keep = vec![false; tables.len()];
    // Tables kept around each, itself counted.
    let mut around = vec![0usize; tables.len()];
    let mut room = len.saturating_mul(KEPT_WORK);
    for i in order {
        let Some(t) = tables.get(i) else { continue };
        let outside = t.parent.and_then(|p| around.get(p).copied()).unwrap_or(0);
        let k = t.cells > 1 && outside < MAX_KEPT && t.size <= room;
        if k {
            room -= t.size;
        }
        if let (Some(slot), Some(depth)) = (keep.get_mut(i), around.get_mut(i)) {
            *slot = k;
            *depth = outside + usize::from(k);
        }
    }
    keep
}

/// A cell's [`level`].
const CELL: u8 = 3;

/// Where a part of a table is in it: a row group (or its caption) holds rows, a row cells.
fn level(part: &str) -> Option<u8> {
    match part {
        "caption" | "tbody" | "thead" | "tfoot" => Some(1),
        "tr" => Some(2),
        "td" | "th" => Some(CELL),
        _ => None,
    }
}

/// Whether a table's tag (`<td …>`) carries what a style may hide it by, or what MailCraft marks
/// hidden with (`data-mailcraft-hidden`): kept as a box when the table is read as blocks. One
/// that only sizes or lines up the table goes, and nests nothing (each box open is looked
/// through by the converter for each paragraph that starts in it).
fn styled(tag: &str) -> bool {
    crate::html::tags::attributes(tag).1.iter().any(|a| matches!(a.name.as_str(), "style" | "class" | "id" | "hidden") || a.name.starts_with("data-"))
}

/// What a table's tag read as blocks leaves where it was when no box does ([`styled`]), for
/// the table, a row group or a row: a line ended, so that the words of rows and of tables one
/// after another don't run together. An empty box ends a line, once however many come
/// together, and nests nothing. A cell leaves a space.
pub(super) const LINE_BREAK: &str = "<div> </div>";

/// A table open as [`as_blocks`] reads it.
struct Open {
    /// It stays a table.
    kept: bool,
    /// Read as blocks: its own tag written as a box ([`styled`]).
    boxed: bool,
    /// Its parts open, read as blocks: where each is in it ([`level`]), and whether it's a box.
    parts: Vec<(u8, bool)>,
}

/// What [`as_blocks`] writes.
struct Written {
    out: String,
    /// A line ended ([`LINE_BREAK`], or a box's tag) with nothing but spaces after it: another
    /// goes.
    broken: bool,
}

impl Written {
    /// `text` of the message, as it came.
    fn copy(&mut self, text: &str) {
        self.broken &= text.trim().is_empty();
        self.out.push_str(text);
    }

    /// A line ended where one hasn't just been.
    fn line(&mut self) {
        if !self.broken {
            self.out.push_str(LINE_BREAK);
            self.broken = true;
        }
    }

    /// The boxes open of a table's `parts` from `from` in ([`level`]) closed.
    fn close(&mut self, parts: &mut Vec<(u8, bool)>, from: u8) {
        while let Some(&(l, b)) = parts.last()
            && l >= from
        {
            parts.pop();
            if b {
                self.out.push_str("</div>");
                self.broken = true;
            }
        }
    }
}

/// `html` with the tables not `kept` read as blocks: each, and its parts, a `div` with its
/// attributes when they may hide it ([`styled`]), or else a line ended for it, its rows and its
/// row groups ([`LINE_BREAK`]) and a space for each cell; its `<col>`s gone. A part ends at the
/// next of its kind or one around it, as a browser ends it, so that a box hiding a cell never
/// hides what follows.
pub(super) fn as_blocks(html: &str, kept: &[bool]) -> String {
    let mut w = Written { out: String::with_capacity(html.len()), broken: false };
    let mut at = 0;
    let mut next = 0;
    // The tables open, in the same order as [`tables`] reads them.
    let mut open: Vec<Open> = Vec::new();
    tags(html, |name, end, range| {
        let tag = html.get(range.clone()).unwrap_or_default();
        let before = html.get(at..range.start).unwrap_or_default();
        // `<td …>` as `<div …>`: past its `<`, its `/` and its name. A box ends a line.
        let boxed = |w: &mut Written| {
            w.out.push_str(if end { "</div" } else { "<div" });
            w.out.push_str(tag.get(1 + usize::from(end) + name.len()..).unwrap_or(">"));
            w.broken = true;
        };
        match (name, end) {
            ("table", false) => {
                let k = kept.get(next).copied().unwrap_or(true);
                next += 1;
                let b = !k && styled(tag);
                if !k {
                    w.copy(before);
                    match b {
                        true => boxed(&mut w),
                        false => w.line(),
                    }
                    at = range.end;
                }
                open.push(Open { kept: k, boxed: b, parts: Vec::new() });
            }
            ("table", true) => {
                if let Some(mut t) = open.pop_if(|t| !t.kept) {
                    w.copy(before);
                    w.close(&mut t.parts, 0);
                    match t.boxed {
                        true => {
                            w.out.push_str("</div>");
                            w.broken = true;
                        }
                        false => w.line(),
                    }
                    at = range.end;
                } else {
                    open.pop();
                }
            }
            (part, _) => {
                if let Some(t) = open.last_mut().filter(|t| !t.kept) {
                    let columns = TABLE_COLUMNS.contains(&part);
                    if let Some(l) = level(part).filter(|_| !columns) {
                        w.copy(before);
                        w.close(&mut t.parts, l);
                        let b = !end && styled(tag);
                        if b {
                            boxed(&mut w);
                        } else if l < CELL {
                            w.line();
                        } else if !end {
                            w.out.push(' ');
                        }
                        if !end {
                            t.parts.push((l, b));
                        }
                        at = range.end;
                    } else if columns {
                        w.copy(before);
                        at = range.end;
                    }
                }
            }
        }
        true
    });
    w.copy(html.get(at..).unwrap_or_default());
    w.out
}
