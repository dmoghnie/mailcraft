//! Cells merged and split, and rows and columns around a merged cell (gap 21).

use super::*;

/// A table made here, `rows` × `columns`, its cells holding A, B, C… row by row.
fn lettered(rows: usize, columns: usize) -> PastedTable {
    let mut t = new_table(rows, columns).expect("a table");
    let mut letter = b'A';
    for r in 0..rows {
        for k in 0..columns {
            t = edited(&t, cell(r, k, &char::from(letter).to_string()));
            letter += 1;
        }
    }
    t
}

fn rows_of(g: &[Vec<String>]) -> Vec<Vec<&str>> {
    g.iter().map(|r| r.iter().map(String::as_str).collect()).collect()
}

/// Every cell of a drawn layout, at any depth, that knows its place: its place and rows.
fn places(blocks: &[Block], out: &mut Vec<([u32; 2], u16)>) {
    for b in blocks {
        if let Block::Table(t) = b {
            for c in t.rows.iter().flatten() {
                match c.place {
                    Some(p) => out.push((p, c.rows)),
                    None => places(&c.blocks, out),
                }
            }
        }
    }
}

/// Cells merged right and down are one cell spanning their columns and rows, their text one
/// paragraph after another, sent as `colspan` and `rowspan`; split, they're as many cells again,
/// the text in the first; a table made here keeps its columns alike.
#[test]
fn cells_are_merged_and_split() {
    let t = lettered(3, 3);
    let right = edited(&t, TableEdit::Merge { row: 0, cell: 0, down: false });
    assert_eq!(rows_of(&grid(&right)), [vec!["A\nB", "C"], vec!["D", "E", "F"], vec!["G", "H", "I"]]);
    assert!(right.code.contains("colspan=\"2\"") && right.code.contains("width=\"66%\""), "{}", right.code);
    let block = edited(&right, TableEdit::Merge { row: 0, cell: 0, down: true });
    assert_eq!(rows_of(&grid(&block)), [vec!["A\nB\nD\nE", "C"], vec!["F"], vec!["G", "H", "I"]]);
    assert!(block.code.contains("colspan=\"2\" rowspan=\"2\""), "{}", block.code);
    // Its text keeps each cell's paragraph; a draft opened again is the same table.
    assert_eq!(own_table(&block.code), Some(block.clone()));
    let split = edited(&block, TableEdit::Split { row: 0, cell: 0 });
    assert_eq!(rows_of(&grid(&split)), [vec!["A\nB\nD\nE", "", "C"], vec!["", "", "F"], vec!["G", "H", "I"]]);
    assert_eq!(split.code.matches("width=\"33%\"").count(), 9, "{}", split.code);
    assert!(!split.code.contains("colspan") && !split.code.contains("rowspan"), "{}", split.code);
    // Nothing to merge with past the last column or row; a cell spanning nothing isn't split.
    assert_eq!(edit_table(&t, &TableEdit::Merge { row: 0, cell: 2, down: false }), None);
    assert_eq!(edit_table(&t, &TableEdit::Merge { row: 2, cell: 0, down: true }), None);
    assert_eq!(edit_table(&t, &TableEdit::Split { row: 1, cell: 1 }), None);
    assert_eq!(edit_table(&t, &TableEdit::Merge { row: 9, cell: 0, down: true }), None);
    // A whole table merged: one cell, its rows one.
    let two = lettered(2, 2);
    let one = edited(&edited(&two, TableEdit::Merge { row: 0, cell: 0, down: false }), TableEdit::Merge { row: 0, cell: 0, down: true });
    assert_eq!(rows_of(&grid(&one)), [vec!["A\nB\nC\nD"]]);
    assert!(!one.code.contains("rowspan"), "{}", one.code);
}

/// Merging takes in the cells sticking out of the block two cells make: merged down beside a
/// cell spanning two columns, the block is as wide as it.
#[test]
fn a_merge_takes_in_what_sticks_out() {
    let t = lettered(2, 3);
    let wide = edited(&t, TableEdit::Merge { row: 1, cell: 0, down: false });
    assert_eq!(rows_of(&grid(&wide)), [vec!["A", "B", "C"], vec!["D\nE", "F"]]);
    let block = edited(&wide, TableEdit::Merge { row: 0, cell: 0, down: true });
    assert_eq!(rows_of(&grid(&block)), [vec!["A\nB\nD\nE", "C"], vec!["F"]]);
}

/// Rows and columns put in and taken out around a cell merged down: a row put in below it goes
/// after the rows it spans, one put in between them makes it span one more, and one taken out
/// spans one fewer (the cell moving down when its first row goes); a column beside it is a cell
/// in each row.
#[test]
fn rows_and_columns_go_around_a_merged_cell() {
    let m = edited(&lettered(3, 2), TableEdit::Merge { row: 0, cell: 0, down: true });
    assert_eq!(rows_of(&grid(&m)), [vec!["A\nC", "B"], vec!["D"], vec!["E", "F"]]);
    let below = edited(&m, TableEdit::InsertRow { row: 0, below: true });
    assert_eq!(rows_of(&grid(&below)), [vec!["A\nC", "B"], vec!["D"], vec!["", ""], vec!["E", "F"]]);
    let between = edited(&m, TableEdit::InsertRow { row: 1, below: false });
    assert_eq!(rows_of(&grid(&between)), [vec!["A\nC", "B"], vec![""], vec!["D"], vec!["E", "F"]]);
    assert!(between.code.contains("rowspan=\"3\""), "{}", between.code);
    let first_gone = edited(&m, TableEdit::DeleteRow { row: 0 });
    assert_eq!(rows_of(&grid(&first_gone)), [vec!["A\nC", "D"], vec!["E", "F"]]);
    assert!(!first_gone.code.contains("rowspan"), "{}", first_gone.code);
    let second_gone = edited(&m, TableEdit::DeleteRow { row: 1 });
    assert_eq!(rows_of(&grid(&second_gone)), [vec!["A\nC", "B"], vec!["E", "F"]]);
    let column = edited(&m, TableEdit::InsertColumn { row: 1, cell: 0, right: false });
    assert_eq!(rows_of(&grid(&column)), [vec!["A\nC", "", "B"], vec!["", "D"], vec!["E", "", "F"]]);
    assert_eq!(column.code.matches("width=\"33%\"").count(), 8, "{}", column.code);
    let no_first = edited(&m, TableEdit::DeleteColumn { row: 0, cell: 0 });
    assert_eq!(rows_of(&grid(&no_first)), [vec!["B"], vec!["D"], vec!["F"]]);
}

/// Drawn, a cell merged down stands beside a table of the rows it spans; each cell, there or in
/// it, is still known by its place, the merged one with its rows.
#[test]
fn a_drawn_cell_knows_its_place() {
    let m = edited(&lettered(3, 2), TableEdit::Merge { row: 0, cell: 0, down: true });
    let mut seen = Vec::new();
    places(&table_blocks(&m.code), &mut seen);
    seen.sort_unstable();
    assert_eq!(seen, [([0, 0], 2), ([0, 1], 1), ([1, 0], 1), ([2, 0], 1), ([2, 1], 1)]);
}

/// Hostile spans (a draft changed on the server, HTML pasted): a row span past the table's end
/// spans to its end, a column span is at most 50, nonsense is one; a table whose spans would
/// make too big a grid isn't changed but for its cells' text.
#[test]
fn hostile_spans_are_capped() {
    let parts = crate::pasted_tables(
        "<table border=1><tr><td rowspan=99999 colspan=9999>a</td><td>b</td></tr><tr><td rowspan=-3 colspan=0>c</td></tr></table>",
    )
    .expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    assert!(t.code.contains("colspan=\"50\" rowspan=\"2\""), "{}", t.code);
    assert_eq!(rows_of(&grid(&t)), [vec!["a", "b"], vec!["c"]]);
    assert_eq!(edit_table(&t, &TableEdit::Merge { row: 0, cell: 0, down: true }), None, "nothing below it");
    let split = edited(&t, TableEdit::Split { row: 0, cell: 0 });
    assert_eq!(grid(&split).iter().map(Vec::len).sum::<usize>(), 102);
    let own = own_table(&t.code.replace("rowspan=\"2\"", "rowspan=\"4000000000\"")).expect("a table");
    assert!(own.code.contains("rowspan=\"2\""), "{}", own.code);
    // 1,400 cells 50 columns wide, the first row's spanning the second's: 140,000 places.
    let wide = "<td colspan=50 rowspan=2>w</td>".repeat(700);
    let next = "<td colspan=50>n</td>".repeat(700);
    let parts = crate::pasted_tables(&format!("<table border=1><tr>{wide}</tr><tr>{next}</tr></table>")).expect("a table");
    let Some(crate::Pasted::Table(big)) = parts.into_iter().next() else { panic!("a table") };
    assert_eq!(edit_table(&big, &TableEdit::InsertRow { row: 0, below: true }), None);
    assert_eq!(edit_table(&big, &TableEdit::Merge { row: 0, cell: 0, down: false }), None);
    assert!(edit_table(&big, &cell(1, 0, "x")).is_some(), "its text still");
}

/// A pasted table whose columns are shares of it, 70% and 30% (a web page's): cells merged keep
/// those shares, the merged one the share of both, and split again each is its column's share,
/// as the other rows have it. They were made alike, 50% each.
#[test]
fn a_merge_keeps_the_columns_widths() {
    let parts = crate::pasted_tables(
        "<table width=\"100%\" border=1><tr><td width=\"70%\">a</td><td width=\"30%\">b</td></tr>\
         <tr><td width=\"70%\">c</td><td width=\"30%\">d</td></tr></table>",
    )
    .expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    let merged = edited(&t, TableEdit::Merge { row: 1, cell: 0, down: false });
    assert!(merged.code.contains("width=\"70%\"") && merged.code.contains("width=\"30%\""), "{}", merged.code);
    assert!(merged.code.contains("width=\"100%\" colspan=\"2\""), "{}", merged.code);
    assert!(!merged.code.contains("width=\"50%\""), "{}", merged.code);
    let split = edited(&merged, TableEdit::Split { row: 1, cell: 0 });
    assert_eq!(split.code.matches("width=\"70%\"").count(), 2, "{}", split.code);
    assert_eq!(split.code.matches("width=\"30%\"").count(), 2, "{}", split.code);
    // Merged down, a cell keeps its column's share.
    let down = edited(&t, TableEdit::Merge { row: 0, cell: 1, down: true });
    assert_eq!(down.code.matches("width=\"70%\"").count(), 2, "{}", down.code);
    assert_eq!(down.code.matches("width=\"30%\"").count(), 1, "{}", down.code);
}

/// A table's text (the message's plain text, sent beside its HTML) keeps each cell under its
/// column: a merged cell's text stands for all its columns, and a row beside a cell merged down
/// leaves its column empty. They were each moved a column to the left.
#[test]
fn a_merged_tables_text_keeps_its_columns() {
    let down = edited(&lettered(2, 3), TableEdit::Merge { row: 0, cell: 1, down: true });
    assert_eq!(down.text, "A\tB E\tC\nD\t\tF");
    let right = edited(&lettered(2, 3), TableEdit::Merge { row: 0, cell: 0, down: false });
    assert_eq!(right.text, "A B\t\tC\nD\tE\tF");
    // A draft opened again has the same text, so the table is found in it again.
    assert_eq!(own_table(&down.code).map(|t| t.text), Some(down.text.clone()));
}
