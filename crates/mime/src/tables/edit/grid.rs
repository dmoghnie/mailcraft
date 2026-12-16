//! A table's cells placed on its grid of rows and columns (gap 21), as HTML places them: each
//! cell at the first column its row has free, covering as many columns (`colspan`) and rows
//! (`rowspan`) as it spans. Rows and columns are put in and taken out, and cells merged and
//! split, on the grid; a cell spanning rows stays in the first of them.

use super::*;

/// Most places a table's grid has (its rows by its columns) to be changed here: a hostile
/// table's spans (a column span of 50 in each of 1,500 cells) aren't laid out as a grid.
const GRID_MAX: usize = 100_000;

/// The widest a column is set to by dragging its line, in pixels (wider than any screen).
pub(super) const COLUMN_PX_MAX: u32 = 10_000;

/// A table's rows, each cell with the column it starts in.
pub(super) struct Grid {
    rows: Vec<Vec<(usize, Cell)>>,
    columns: usize,
}

/// A cell's place on the grid: its rows `top..bottom` and columns `left..right`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    top: usize,
    bottom: usize,
    left: usize,
    right: usize,
}

impl Area {
    fn of(r: usize, col: usize, c: &Cell) -> Area {
        Area { top: r, bottom: r + rows(c), left: col, right: col + span(c) }
    }

    fn overlaps(&self, o: &Area) -> bool {
        self.top < o.bottom && o.top < self.bottom && self.left < o.right && o.left < self.right
    }

    fn holds(&self, o: &Area) -> bool {
        self.top <= o.top && o.bottom <= self.bottom && self.left <= o.left && o.right <= self.right
    }

    fn and(&self, o: &Area) -> Area {
        Area { top: self.top.min(o.top), bottom: self.bottom.max(o.bottom), left: self.left.min(o.left), right: self.right.max(o.right) }
    }
}

/// Rows a cell spans: one at least.
fn rows(c: &Cell) -> usize {
    usize::from(c.rows.max(1))
}

fn small(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX).max(1)
}

impl Grid {
    /// `t`'s cells placed; a cell spanning rows past the table's end spans to its end. `None`
    /// past [`GRID_MAX`].
    pub(super) fn of(t: Table) -> Option<Grid> {
        let total = t.rows.len();
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); total];
        let mut out = Vec::with_capacity(total);
        let mut columns = 0usize;
        for (r, row) in t.rows.into_iter().enumerate() {
            let mut placed = Vec::with_capacity(row.len());
            let mut col = 0usize;
            for mut c in row {
                while taken.get(r).and_then(|t| t.get(col)).copied().unwrap_or(false) {
                    col += 1;
                }
                c.rows = small(rows(&c).min(total - r));
                let a = Area::of(r, col, &c);
                columns = columns.max(a.right);
                if columns.saturating_mul(total) > GRID_MAX {
                    return None;
                }
                for line in taken.get_mut(a.top..a.bottom).into_iter().flatten() {
                    if line.len() < a.right {
                        line.resize(a.right, false);
                    }
                    line.iter_mut().take(a.right).skip(a.left).for_each(|t| *t = true);
                }
                placed.push((col, c));
                col = a.right;
            }
            out.push(placed);
        }
        Some(Grid { rows: out, columns })
    }

    /// The table again, its rows from `t`'s: a row no cell starts in any more taken out (the
    /// cells spanning it span one fewer), each row's cells in their columns' order.
    pub(super) fn into_table(mut self, mut t: Table) -> Table {
        let mut r = self.rows.len();
        while r > 0 {
            r -= 1;
            if self.rows.get(r).is_some_and(Vec::is_empty) {
                for (top, row) in self.rows.iter_mut().enumerate().take(r) {
                    for (_, c) in row.iter_mut().filter(|(_, c)| top + rows(c) > r) {
                        c.rows = small(rows(c) - 1);
                    }
                }
                self.rows.remove(r);
            }
        }
        t.rows = self
            .rows
            .into_iter()
            .map(|mut row| {
                row.sort_by_key(|(col, _)| *col);
                row.into_iter()
                    .map(|(_, mut c)| {
                        c.rows = if c.rows > 1 { c.rows } else { 0 };
                        c.place = None;
                        c
                    })
                    .collect()
            })
            .collect();
        t
    }

    pub(super) fn columns(&self) -> usize {
        self.columns
    }

    pub(super) fn cells(&self) -> usize {
        self.rows.iter().map(Vec::len).sum()
    }

    /// Cell `k` of row `r`, with the column it starts in.
    fn at(&self, r: usize, k: usize) -> Option<&(usize, Cell)> {
        self.rows.get(r)?.get(k)
    }

    fn area(&self, r: usize, k: usize) -> Option<Area> {
        self.at(r, k).map(|(col, c)| Area::of(r, *col, c))
    }

    /// The cell covering row `r`, column `col`: its row and place in it.
    fn covering(&self, r: usize, col: usize) -> Option<(usize, usize)> {
        let at = Area { top: r, bottom: r + 1, left: col, right: col + 1 };
        self.all().find(|(_, _, a)| a.overlaps(&at)).map(|(top, k, _)| (top, k))
    }

    /// Every cell: its row, its place in the row, its area.
    fn all(&self) -> impl Iterator<Item = (usize, usize, Area)> + '_ {
        self.rows.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().map(move |(k, (col, c))| (r, k, Area::of(r, *col, c))))
    }

    /// The columns cell `k` of row `r` covers.
    pub(super) fn columns_of(&self, r: usize, k: usize) -> Option<(usize, usize)> {
        self.area(r, k).map(|a| (a.left, a.right))
    }

    pub(super) fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Where row `r`'s cells end, down the table: the row after it, or after the last a cell
    /// merged down from it covers. `None` past the last row.
    pub(super) fn row_end(&self, r: usize) -> Option<usize> {
        let row = self.rows.get(r)?;
        Some(row.iter().map(|(_, c)| r + rows(c)).fold(r + 1, usize::max))
    }

    /// An empty row put in before row `at` (after the last, past it), its cells like row
    /// `like`'s; a cell spanning across `at` spans one more instead.
    pub(super) fn insert_row(&mut self, at: usize, like: usize) {
        let across = |top: usize, c: &Cell| top < at && at < top + rows(c);
        let mut new = Vec::new();
        let mut col = 0;
        while col < self.columns {
            let Some((r, k)) = self.covering(like, col) else {
                col += 1;
                continue;
            };
            let Some((left, c)) = self.at(r, k) else { break };
            if !across(r, c) && *left == col {
                new.push((col, Cell { rows: 0, ..blank_like(c) }));
            }
            col = left + span(c);
        }
        for (top, row) in self.rows.iter_mut().enumerate() {
            for (_, c) in row.iter_mut().filter(|(_, c)| across(top, c)) {
                c.rows = small(rows(c) + 1);
            }
        }
        self.rows.insert(at.min(self.rows.len()), new);
    }

    /// Row `at` taken out: a cell starting in it and spanning those below starts in the next,
    /// spanning one fewer; one spanning across it from above spans one fewer.
    pub(super) fn delete_row(&mut self, at: usize) -> bool {
        if at >= self.rows.len() {
            return false;
        }
        for (top, row) in self.rows.iter_mut().enumerate().take(at) {
            for (_, c) in row.iter_mut().filter(|(_, c)| top + rows(c) > at) {
                c.rows = small(rows(c) - 1);
            }
        }
        let gone = self.rows.remove(at);
        let down: Vec<(usize, Cell)> =
            gone.into_iter().filter(|(_, c)| rows(c) > 1).map(|(col, c)| (col, Cell { rows: small(rows(&c) - 1), ..c })).collect();
        if let Some(next) = self.rows.get_mut(at) {
            next.extend(down);
            next.sort_by_key(|(col, _)| *col);
        }
        true
    }

    /// An empty column put in before column `at` (after the last, past it): in each row, a cell
    /// like its neighbour; a cell spanning across `at` spans one more instead.
    pub(super) fn insert_column(&mut self, at: usize) {
        let at = at.min(self.columns);
        // Each row's neighbour at `at`, before anything moves.
        let like: Vec<Option<Cell>> = (0..self.rows.len())
            .map(|r| {
                let near = self.covering(r, at).or_else(|| at.checked_sub(1).and_then(|c| self.covering(r, c)));
                near.and_then(|(r, k)| self.at(r, k)).map(|(_, c)| Cell { span: 1, rows: 0, ..blank_like(c) })
            })
            .collect();
        for row in &mut self.rows {
            for (col, c) in row.iter_mut() {
                if *col < at && at < *col + span(c) {
                    c.span = c.span.saturating_add(1);
                } else if *col >= at {
                    *col += 1;
                }
            }
        }
        self.columns += 1;
        for (r, like) in like.into_iter().enumerate() {
            if self.covering(r, at).is_none()
                && let Some(row) = self.rows.get_mut(r)
            {
                row.push((at, like.unwrap_or_default()));
                row.sort_by_key(|(col, _)| *col);
            }
        }
    }

    /// Columns `from..to` taken out: a cell all in them goes, one spanning past them spans fewer.
    pub(super) fn delete_columns(&mut self, from: usize, to: usize) {
        let width = to.saturating_sub(from);
        for row in &mut self.rows {
            row.retain_mut(|(col, c)| {
                let s = span(c);
                let overlap = to.min(*col + s).saturating_sub(from.max(*col));
                if overlap >= s {
                    return false;
                }
                c.span = small(s - overlap);
                if *col >= to {
                    *col -= width;
                } else if *col > from {
                    *col = from;
                }
                true
            });
        }
        self.columns = self.columns.saturating_sub(width);
    }

    /// Cell `k` of row `r` and the one after it in its row (`down`: the one below it) one cell:
    /// the smallest block of cells holding both, its text theirs, one after another. `None`
    /// when there's no cell there, or one in the block holds more than text.
    pub(super) fn merge(&mut self, r: usize, k: usize, down: bool) -> Option<()> {
        let a = self.area(r, k)?;
        let next = if down { self.covering(a.bottom, a.left)? } else { self.covering(a.top, a.right)? };
        let mut block = a.and(&self.area(next.0, next.1)?);
        // Grown until no cell sticks out of it.
        loop {
            let grown = self.all().filter(|(_, _, c)| c.overlaps(&block)).fold(block, |b, (_, _, c)| b.and(&c));
            if grown == block {
                break;
            }
            block = grown;
        }
        let inside: Vec<(usize, usize)> = self.all().filter(|(_, _, c)| block.holds(c)).map(|(r, k, _)| (r, k)).collect();
        let first = self.covering(block.top, block.left)?;
        // Their text, in reading order, each that has some a paragraph of its own.
        let (mut text, mut styles) = (String::new(), Styles::plain(""));
        for &(r, k) in &inside {
            let (t, st) = table_cell_rich(&self.at(r, k)?.1)?;
            if t.trim().is_empty() {
                continue;
            }
            if !text.is_empty() {
                rich::append(&mut text, &mut styles, "\n", &Styles::plain("\n"));
            }
            rich::append(&mut text, &mut styles, &t, &st);
        }
        let width = self.merged_width(&inside, block.top);
        let (_, kept) = self.rows.get_mut(first.0)?.get_mut(first.1)?;
        kept.span = small(block.right - block.left);
        kept.rows = small(block.bottom - block.top);
        kept.width = width;
        kept.blocks = if text.is_empty() { vec![empty_text()] } else { vec![Block::Text(rich::to_spans(&text, &styles))] };
        // The others taken out, the last first so the places before them stay.
        for &(r, k) in inside.iter().rev() {
            if (r, k) != first
                && let Some(row) = self.rows.get_mut(r)
                && k < row.len()
            {
                row.remove(k);
            }
        }
        Some(())
    }

    /// A merged cell's width: its first row's cells' widths together, in pixels or as a share
    /// of the table (at most all of it), as they are; none where they're neither or both.
    fn merged_width(&self, inside: &[(usize, usize)], top: usize) -> Option<Width> {
        let firsts: Vec<&Cell> = inside.iter().filter(|(r, _)| *r == top).filter_map(|&(r, k)| self.at(r, k).map(|(_, c)| c)).collect();
        let (mut px, mut pc) = (0u32, 0u32);
        for c in &firsts {
            match c.width {
                Some(Width::Px(w)) => px = px.saturating_add(w),
                Some(Width::Percent(p)) => pc = pc.saturating_add(u32::from(p)),
                None => return None,
            }
        }
        match (px, pc) {
            (_, 0) => Some(Width::Px(px)),
            (0, _) => Some(Width::Percent(u8::try_from(pc.min(100)).unwrap_or(100))),
            _ => None,
        }
    }

    /// Column `col`'s width, as a cell spanning it alone (and one row of it, or more) has it.
    fn column_width(&self, col: usize) -> Option<Width> {
        self.rows.iter().flatten().filter(|(at, c)| *at == col && span(c) == 1).find_map(|(_, c)| c.width)
    }

    /// Cell `k` of row `r`, spanning several rows or columns, as many cells, its text in the
    /// first. `None` for a cell spanning none.
    pub(super) fn split(&mut self, r: usize, k: usize) -> Option<()> {
        let a = self.area(r, k)?;
        if a.bottom - a.top == 1 && a.right - a.left == 1 {
            return None;
        }
        // Each cell as wide as its column is in the other rows; else the merged cell's width
        // shared out.
        let columns = a.right - a.left;
        let parts = u32::try_from(columns).unwrap_or(1).max(1);
        let shared = match self.at(r, k)?.1.width {
            Some(Width::Px(w)) => Some(Width::Px(w / parts)),
            Some(Width::Percent(p)) => Some(Width::Percent(u8::try_from((u32::from(p) / parts).max(1)).unwrap_or(1))),
            None => None,
        };
        let widths: Vec<Option<Width>> = (a.left..a.right)
            .map(|col| if columns > 1 { self.column_width(col).or(shared) } else { self.at(r, k).and_then(|(_, c)| c.width) })
            .collect();
        let width_of = |col: usize| widths.get(col - a.left).copied().flatten();
        let (_, c) = self.rows.get_mut(r)?.get_mut(k)?;
        let like = Cell { span: 1, rows: 0, ..blank_like(c) };
        (c.span, c.rows, c.width) = (1, 0, width_of(a.left));
        for (row, line) in self.rows.iter_mut().enumerate().take(a.bottom).skip(a.top) {
            for col in a.left..a.right {
                if (row, col) != (a.top, a.left) {
                    line.push((col, Cell { width: width_of(col), ..like.clone() }));
                }
            }
            line.sort_by_key(|(col, _)| *col);
        }
        Some(())
    }

    /// A table whose cells' widths are shares of it (a table made here, or one pasted so) has
    /// its columns alike once one is put in or taken out; one whose cells are measured in pixels
    /// keeps them.
    pub(super) fn even_widths(&mut self) {
        if !self.in_shares() {
            return;
        }
        let n = self.columns.max(1);
        for (_, c) in self.rows.iter_mut().flatten() {
            c.width = Some(Width::Percent(share(span(c), n)));
        }
    }

    /// Whether its cells' widths are shares of the table: some are, and none is in pixels.
    fn in_shares(&self) -> bool {
        let mut all = self.rows.iter().flatten().map(|(_, c)| c);
        all.clone().any(|c| matches!(c.width, Some(Width::Percent(_)))) && !all.any(|c| matches!(c.width, Some(Width::Px(_))))
    }

    /// Each column as wide as `drawn` says, left to right, in pixels (a column's line dragged,
    /// gap 21): each cell as wide as the columns it spans, a share of the table where its cells
    /// are shares (or, with `table_in_shares`, have no widths), else in pixels. Their total, in
    /// pixels; `None` unless `drawn` has a width for each column, each in
    /// `1..=`[`COLUMN_PX_MAX`].
    pub(super) fn set_widths(&mut self, drawn: &[u32], table_in_shares: bool) -> Option<u32> {
        if drawn.len() != self.columns || drawn.iter().any(|w| !(1..=COLUMN_PX_MAX).contains(w)) {
            return None;
        }
        let total: u64 = drawn.iter().map(|w| u64::from(*w)).sum();
        let no_widths = self.rows.iter().flatten().all(|(_, c)| c.width.is_none());
        let shares = self.in_shares() || (no_widths && table_in_shares);
        for (col, c) in self.rows.iter_mut().flatten() {
            let px: u64 = drawn.get(*col..*col + span(c))?.iter().map(|w| u64::from(*w)).sum();
            c.width = Some(if shares {
                Width::Percent(u8::try_from((px.saturating_mul(100) / total.max(1)).clamp(1, 100)).unwrap_or(100))
            } else {
                Width::Px(u32::try_from(px).unwrap_or(u32::MAX))
            });
        }
        u32::try_from(total).ok()
    }

    /// Each cell's columns, row by row as written: from the first it covers to past its last.
    pub(super) fn columns_by_row(&self) -> Vec<Vec<(usize, usize)>> {
        self.rows.iter().map(|row| row.iter().map(|(col, c)| (*col, col + span(c))).collect()).collect()
    }
}
