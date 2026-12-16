//! Columns made wider or narrower by dragging their lines (gap 21).

use super::*;

/// A table made here keeps its widths as shares of it: the columns as drawn, each cell's share
/// of their total, a merged cell the share of the columns it spans; the same widths again are no
/// change, and a draft opened again keeps them.
#[test]
fn a_tables_columns_are_resized_as_shares() {
    let t = new_table(2, 3).expect("a table");
    let wide = edited(&t, TableEdit::Widths(vec![200, 100, 100]));
    assert_eq!(wide.code.matches("width=\"50%\"").count(), 2, "{}", wide.code);
    assert_eq!(wide.code.matches("width=\"25%\"").count(), 4, "{}", wide.code);
    assert_eq!(edit_table(&wide, &TableEdit::Widths(vec![400, 200, 200])), None, "the same shares");
    assert_eq!(own_table(&wide.code), Some(wide.clone()));
    let merged = edited(&wide, TableEdit::Merge { row: 0, cell: 1, down: false });
    let again = edited(&merged, TableEdit::Widths(vec![100, 100, 200]));
    assert_eq!(again.code.matches("width=\"75%\"").count(), 1, "the merged cell: {}", again.code);
    assert_eq!(table_columns(&again), Some(vec![vec![(0, 1), (1, 3)], vec![(0, 1), (1, 2), (2, 3)]]));
}

/// A table whose cells are measured in pixels (pasted from Excel) keeps pixels, the table as
/// wide as its columns; one with no widths in a table that's a share of its room gets shares.
#[test]
fn a_pasted_tables_columns_are_resized_in_pixels() {
    let parts = crate::pasted_tables("<table width=300 border=1><tr><td width=100>a</td><td width=200>b</td></tr></table>").expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    let resized = edited(&t, TableEdit::Widths(vec![150, 90]));
    assert!(resized.code.contains("width=\"150\"") && resized.code.contains("width=\"90\""), "{}", resized.code);
    assert!(resized.code.contains("width=\"240\""), "the table as wide as its columns: {}", resized.code);
    let parts = crate::pasted_tables("<table width=\"100%\" border=1><tr><td>a</td><td>b</td></tr></table>").expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    let resized = edited(&t, TableEdit::Widths(vec![300, 100]));
    assert!(resized.code.contains("width=\"75%\"") && resized.code.contains("width=\"25%\""), "{}", resized.code);
}

/// Widths asked of a command (hostile): one for each column or none taken, none of nothing or
/// wider than any screen.
#[test]
fn widths_that_dont_fit_change_nothing() {
    let t = new_table(1, 2).expect("a table");
    for drawn in [vec![], vec![100], vec![100, 100, 100], vec![0, 100], vec![100, grid::COLUMN_PX_MAX + 1], vec![u32::MAX, u32::MAX]] {
        assert_eq!(edit_table(&t, &TableEdit::Widths(drawn.clone())), None, "{drawn:?}");
    }
    assert!(edit_table(&t, &TableEdit::Widths(vec![grid::COLUMN_PX_MAX, 1])).is_some());
}
