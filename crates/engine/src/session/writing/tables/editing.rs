//! Tables made and changed in a message being written (gap 21): Insert › Table puts an empty
//! one in at the cursor; a cell's text, a row or a column changed in one is written again
//! ([`mime::edit_table`]), and its text in the message with it, so it still stands where it is.

use std::ops::Range;

use mime::rich::{self, Styles};

use super::*;

impl Compose {
    /// An empty table of `rows` × `columns` in place of the characters `sel`, on lines of its
    /// own; where the cursor goes after it. `None` in a message sent as plain text, with
    /// [`TABLES_MAX`] tables in it already, or a size not made ([`mime::new_table`]).
    pub fn insert_table(&mut self, sel: Range<usize>, rows: usize, columns: usize) -> Option<usize> {
        if self.plain || self.table_places().len() >= TABLES_MAX {
            return None;
        }
        let table = mime::new_table(rows, columns)?;
        Some(self.paste_parts(sel, vec![mime::Pasted::Table(table)]))
    }

    /// Table `i` ([`Compose::tables`]) changed by `e`, its text in the message with it: whether
    /// anything changed. Its last row or column taken out takes it out.
    pub fn edit_table(&mut self, i: usize, e: &mime::TableEdit) -> bool {
        let Some(range) = self.table_place(i) else { return false };
        let Some(table) = self.tables.get(i) else { return false };
        match mime::edit_table(table, e) {
            None => false,
            Some(mime::Edited::Gone) => self.delete_table(i),
            Some(mime::Edited::Table(new)) => {
                self.styles.fit(&self.body);
                let styles = Styles::plain(&new.text);
                rich::splice(&mut self.body, &mut self.styles, range, &new.text, &styles);
                if let Some(t) = self.tables.get_mut(i) {
                    *t = new;
                }
                true
            }
        }
    }

    /// Table `i` taken out, with its text and the line break after it (before it, at the end of
    /// the message): whether it was there.
    pub fn delete_table(&mut self, i: usize) -> bool {
        let Some(range) = self.table_place(i) else { return false };
        self.styles.fit(&self.body);
        let n = self.body.chars().count();
        let next = self.body.chars().nth(range.end);
        let range = if next == Some('\n') {
            range.start..range.end + 1
        } else if range.start > 0 && range.end >= n {
            range.start - 1..range.end
        } else {
            range
        };
        rich::splice(&mut self.body, &mut self.styles, range, "", &Styles::plain(""));
        if i < self.tables.len() {
            self.tables.remove(i);
        }
        true
    }

    /// Where table `i` stands in the text (characters), when it does.
    fn table_place(&self, i: usize) -> Option<Range<usize>> {
        self.table_places().into_iter().find_map(|(n, r)| (n == i).then_some(r))
    }
}
