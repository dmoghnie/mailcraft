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

/// Where a part of a table is in it: a row group (or its caption) holds rows, a row cells.
fn level(part: &str) -> Option<u8> {
    match part {
        "caption" | "tbody" | "thead" | "tfoot" => Some(1),
        "tr" => Some(2),
        "td" | "th" => Some(3),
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

/// A table open as [`as_blocks`] reads it.
struct Open {
    /// It stays a table.
    kept: bool,
    /// Read as blocks: its own tag written as a box ([`styled`]).
    boxed: bool,
    /// Its parts open, read as blocks: where each is in it ([`level`]), and whether it's a box.
    parts: Vec<(u8, bool)>,
}

/// `html` with the tables not `kept` read as blocks: each, and its parts, a `div` with its
/// attributes when they may hide it ([`styled`]), or gone; its `<col>`s gone. A part ends at the
/// next of its kind or one around it, as a browser ends it, so that a box hiding a cell never
/// hides what follows.
pub(super) fn as_blocks(html: &str, kept: &[bool]) -> String {
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let mut next = 0;
    // The tables open, in the same order as [`tables`] reads them.
    let mut open: Vec<Open> = Vec::new();
    tags(html, |name, end, range| {
        let tag = html.get(range.clone()).unwrap_or_default();
        // `<td …>` as `<div …>`: past its `<`, its `/` and its name.
        let boxed = |out: &mut String| {
            out.push_str(if end { "</div" } else { "<div" });
            out.push_str(tag.get(1 + usize::from(end) + name.len()..).unwrap_or(">"));
        };
        let close = |parts: &mut Vec<(u8, bool)>, from: u8, out: &mut String| {
            while let Some(&(l, b)) = parts.last()
                && l >= from
            {
                parts.pop();
                if b {
                    out.push_str("</div>");
                }
            }
        };
        match (name, end) {
            ("table", false) => {
                let k = kept.get(next).copied().unwrap_or(true);
                next += 1;
                let b = !k && styled(tag);
                if !k {
                    out.push_str(html.get(at..range.start).unwrap_or_default());
                    if b {
                        boxed(&mut out);
                    }
                    at = range.end;
                }
                open.push(Open { kept: k, boxed: b, parts: Vec::new() });
            }
            ("table", true) => {
                if let Some(mut t) = open.pop_if(|t| !t.kept) {
                    out.push_str(html.get(at..range.start).unwrap_or_default());
                    close(&mut t.parts, 0, &mut out);
                    if t.boxed {
                        out.push_str("</div>");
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
                        out.push_str(html.get(at..range.start).unwrap_or_default());
                        close(&mut t.parts, l, &mut out);
                        let b = !end && styled(tag);
                        if b {
                            boxed(&mut out);
                        }
                        if !end {
                            t.parts.push((l, b));
                        }
                        at = range.end;
                    } else if columns {
                        out.push_str(html.get(at..range.start).unwrap_or_default());
                        at = range.end;
                    }
                }
            }
        }
        true
    });
    out.push_str(html.get(at..).unwrap_or_default());
    out
}
