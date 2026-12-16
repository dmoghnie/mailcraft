use super::*;

mod spans;
mod widths;

/// The table a code is, its cells' text row by row as written (a cell spanning rows in its
/// first).
fn grid(t: &PastedTable) -> Vec<Vec<String>> {
    let Some(Block::Table(table)) = layout::grid_layout(&t.code, true).into_iter().next() else { panic!("a table: {}", t.code) };
    table.rows.iter().map(|r| r.iter().map(|c| table_cell_text(c).unwrap_or_else(|| "?".into())).collect()).collect()
}

fn edited(t: &PastedTable, e: TableEdit) -> PastedTable {
    match edit_table(t, &e) {
        Some(Edited::Table(t)) => t,
        other => panic!("{e:?}: {other:?}"),
    }
}

fn cell(row: usize, cell: usize, text: &str) -> TableEdit {
    TableEdit::Cell { row, cell, text: text.into(), styles: Styles::plain(text) }
}

/// Cell `at`'s text with its formatting, as the table lays out to.
fn rich_at(t: &PastedTable, at: (usize, usize)) -> (String, Styles) {
    let Some(Block::Table(table)) = table_blocks(&t.code).into_iter().next() else { panic!("a table: {}", t.code) };
    table_cell_rich(&table.rows[at.0][at.1]).unwrap_or_else(|| panic!("text in {at:?}"))
}

/// A table made from nothing has its empty cells, lines around them and its columns alike, is
/// a plain table (nothing but the table's own tags), and has a place in the text.
#[test]
fn a_new_table_is_empty_cells_in_lines() {
    let t = new_table(2, 3).expect("a table");
    assert_eq!(grid(&t), vec![vec![""; 3]; 2]);
    assert_eq!(t.text, "\u{a0}\t\u{a0}\t\u{a0}\n\u{a0}\t\u{a0}\t\u{a0}", "a place in the text");
    assert!(t.code.contains("width=\"100%\"") && t.code.matches("width=\"33%\"").count() == 6, "{}", t.code);
    assert!(t.code.contains("border-top:1px solid #000000"), "{}", t.code);
    for no in ["<script", "<style", "class=", "<img", "background="] {
        assert!(!t.code.contains(no), "{no}: {}", t.code);
    }
    // Read again as it's written: the same.
    assert_eq!(own_table(&t.code), Some(t.clone()));
    assert_eq!(new_table(1, 1).map(|t| grid(&t)), Some(vec![vec![String::new()]]), "one cell is a table too");
    assert_eq!(new_table(0, 3), None);
    assert_eq!(new_table(2, TABLE_COLUMNS_MAX + 1), None);
    assert_eq!(new_table(TABLE_EDIT_CELLS_MAX, 2), None);
}

/// A cell's text changed: the table's text with it; the same text again is no change.
#[test]
fn a_cells_text_is_changed_in_place() {
    let t = new_table(2, 3).expect("a table");
    let t = edited(&t, cell(0, 1, "Price"));
    assert_eq!(grid(&t)[0], ["", "Price", ""]);
    assert_eq!(t.text, "\tPrice\t", "its text: the row with words in it");
    let t = edited(&t, cell(1, 2, "12 < 13 & two\nlines"));
    assert_eq!(grid(&t)[1], ["", "", "12 < 13 & two\nlines"]);
    assert!(t.code.contains("12 &lt; 13 &amp; two"), "written as text: {}", t.code);
    assert_eq!(t.text, "\tPrice\t\n\t\t12 < 13 & two lines");
    assert_eq!(edit_table(&t, &cell(0, 1, "Price")), None, "as it was");
    assert_eq!(edit_table(&t, &cell(5, 0, "x")), None, "no such cell");
    // Emptied again: a place in the text still.
    let t = edited(&edited(&t, cell(0, 1, "")), cell(1, 2, ""));
    assert_eq!(t.text, "\u{a0}\t\u{a0}\t\u{a0}\n\u{a0}\t\u{a0}\t\u{a0}");
}

/// A pasted cell's look (a heading's bold) comes with its text, as the editor is given it: words
/// typed in its place keep it; the cells not changed keep theirs.
#[test]
fn a_cell_keeps_its_look() {
    let parts =
        crate::pasted_tables("<table border=1><tr><th>Item</th><td><i>Cost</i></td></tr><tr><td>Ink</td><td>8</td></tr></table>").expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    let (mut text, mut styles) = rich_at(&t, (0, 0));
    assert!(styles.style(0).bold, "{styles:?}");
    let typed = Styles { chars: vec![styles.chars[0]; 5], ..styles.clone() };
    rich::splice(&mut text, &mut styles, 0..4, "Thing", &typed);
    let t = edited(&t, TableEdit::Cell { row: 0, cell: 0, text, styles });
    let Some(Block::Table(table)) = table_blocks(&t.code).into_iter().next() else { panic!("a table") };
    let first = |r: usize, c: usize| match table.rows[r][c].blocks.first() {
        Some(Block::Text(lines)) => lines[0][0].clone(),
        other => panic!("{other:?}"),
    };
    assert!(first(0, 0).bold && first(0, 0).text == "Thing", "{:?}", first(0, 0));
    assert!(first(0, 1).italic, "the cell not changed keeps its look");
}

/// A cell typed in with formatting (gap 21): bold, italic, underline, struck, a link, a colour,
/// a highlight, a size and a typeface go out in the table's code and come back from it, a draft
/// opened again too; its first paragraph lines the cell up; the same again is no change.
#[test]
fn a_cells_formatting_goes_out_and_comes_back() {
    let text = "Bold italic under struck link red big Georgia\nNext line";
    let mut styles = Styles::plain(text);
    let set = |styles: &mut Styles, range: std::ops::Range<usize>, f: &dyn Fn(&mut rich::Style)| {
        styles.restyle(text, range, |s| {
            let mut s = s.clone();
            f(&mut s);
            s
        })
    };
    set(&mut styles, 0..4, &|s| s.bold = true);
    set(&mut styles, 5..11, &|s| s.italic = true);
    set(&mut styles, 12..17, &|s| s.underline = true);
    set(&mut styles, 18..24, &|s| s.strike = true);
    set(&mut styles, 25..29, &|s| s.link = Some("https://studio.example/price".into()));
    set(&mut styles, 30..33, &|s| (s.color, s.highlight) = (Some([0xC0, 0, 0]), Some([0xFF, 0xFF, 0])));
    set(&mut styles, 34..37, &|s| s.size = Some(18));
    set(&mut styles, 38..45, &|s| s.font = Some("Georgia".into()));
    styles.relayout(text, 0..1, |p| p.align = rich::Align::Center);
    let t = edited(&new_table(2, 2).expect("a table"), TableEdit::Cell { row: 0, cell: 1, text: text.into(), styles: styles.clone() });
    for tag in ["<b>Bold</b>", "<i>italic</i>", "<u>under</u>", "<s>struck</s>", "href=\"https://studio.example/price\"", "font-size:18pt"] {
        assert!(t.code.contains(tag), "{tag}: {}", t.code);
    }
    let check = |t: &PastedTable| {
        let (back, back_styles) = rich_at(t, (0, 1));
        assert_eq!(back, text);
        assert_eq!(rich::to_spans(&back, &back_styles), rich::to_spans(text, &styles), "{}", t.code);
        assert_eq!(back_styles.para(0).align, rich::Align::Center);
        let Some(Block::Table(table)) = table_blocks(&t.code).into_iter().next() else { panic!("a table") };
        assert_eq!(table.rows[0][1].align, Align::Center);
    };
    check(&t);
    // A draft opened again: the same.
    let again = own_table(&t.code).expect("a table");
    check(&again);
    assert_eq!(edit_table(&again, &TableEdit::Cell { row: 0, cell: 1, text: text.into(), styles: styles.clone() }), None, "as it was");
    // Only the look changed is a change.
    let mut plainer = styles.clone();
    plainer.restyle(text, 0..4, |s| rich::Style { bold: false, ..s.clone() });
    assert!(edit_table(&again, &TableEdit::Cell { row: 0, cell: 1, text: text.into(), styles: plainer }).is_some());
    // A picture typed in a cell isn't kept: a cell holds none.
    let pic = "A\u{FFFC}B";
    let mut pic_styles = Styles::plain(pic);
    pic_styles.restyle(pic, 1..2, |s| rich::Style { picture: Some("logo@studio.example".into()), ..s.clone() });
    let t = edited(&t, TableEdit::Cell { row: 1, cell: 0, text: pic.into(), styles: pic_styles });
    assert!(!t.code.contains("<img") && rich_at(&t, (1, 0)).0 == "AB", "{}", t.code);
}

/// Rows put in above and below, like the row they're by, and taken out; the last one taken out
/// takes the table.
#[test]
fn rows_are_put_in_and_taken_out() {
    let t = edited(&new_table(1, 2).expect("a table"), cell(0, 0, "A"));
    let t = edited(&t, TableEdit::InsertRow { row: 0, below: true });
    let t = edited(&t, cell(1, 1, "B"));
    let t = edited(&t, TableEdit::InsertRow { row: 0, below: false });
    assert_eq!(grid(&t), [["", ""], ["A", ""], ["", "B"]]);
    assert!(t.code.matches("border-bottom:1px solid #000000").count() >= 2, "its lines too: {}", t.code);
    let t = edited(&t, TableEdit::DeleteRow { row: 1 });
    assert_eq!(grid(&t), [["", ""], ["", "B"]]);
    let t = edited(&t, TableEdit::DeleteRow { row: 0 });
    assert_eq!(edit_table(&t, &TableEdit::DeleteRow { row: 0 }), Some(Edited::Gone));
    assert_eq!(edit_table(&t, &TableEdit::DeleteRow { row: 3 }), None);
}

/// Columns put in left and right of a cell and taken out; a table made here keeps its columns
/// alike; the last one taken out takes the table.
#[test]
fn columns_are_put_in_and_taken_out() {
    let t = edited(&edited(&new_table(2, 2).expect("a table"), cell(0, 0, "A")), cell(1, 1, "D"));
    let t = edited(&t, TableEdit::InsertColumn { row: 0, cell: 0, right: true });
    assert_eq!(grid(&t), [["A", "", ""], ["", "", "D"]]);
    assert_eq!(t.code.matches("width=\"33%\"").count(), 6, "alike: {}", t.code);
    let t = edited(&t, TableEdit::InsertColumn { row: 1, cell: 0, right: false });
    assert_eq!(grid(&t), [["", "A", "", ""], ["", "", "", "D"]]);
    assert_eq!(t.code.matches("width=\"25%\"").count(), 8, "{}", t.code);
    let t = edited(&t, TableEdit::DeleteColumn { row: 0, cell: 1 });
    assert_eq!(grid(&t), [["", "", ""], ["", "", "D"]]);
    let t = edited(&edited(&t, TableEdit::DeleteColumn { row: 0, cell: 0 }), TableEdit::DeleteColumn { row: 0, cell: 0 });
    assert_eq!(grid(&t), [[""], ["D"]], "one column is a table still");
    assert_eq!(edit_table(&t, &TableEdit::DeleteColumn { row: 1, cell: 0 }), Some(Edited::Gone));
}

/// A merged cell (across two columns) spans one more for a column put in through it, and one
/// fewer for one of its columns taken out; a column put in beside it is a cell of its own.
#[test]
fn a_merged_cell_spans_the_columns_it_covers() {
    let parts = crate::pasted_tables("<table border=1><tr><td colspan=2>Head</td></tr><tr><td>a</td><td>b</td></tr></table>").expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    let spans = |t: &PastedTable| -> Vec<Vec<u16>> {
        let Some(Block::Table(table)) = table_blocks(&t.code).into_iter().next() else { panic!("a table") };
        table.rows.iter().map(|r| r.iter().map(|c| c.span.max(1)).collect()).collect()
    };
    assert_eq!(spans(&t), [vec![2], vec![1, 1]]);
    let wider = edited(&t, TableEdit::InsertColumn { row: 1, cell: 0, right: true });
    assert_eq!(spans(&wider), [vec![3], vec![1, 1, 1]]);
    let beside = edited(&t, TableEdit::InsertColumn { row: 0, cell: 0, right: true });
    assert_eq!(spans(&beside), [vec![2, 1], vec![1, 1, 1]]);
    let narrower = edited(&t, TableEdit::DeleteColumn { row: 1, cell: 1 });
    assert_eq!(spans(&narrower), [vec![1], vec![1]]);
    assert_eq!(grid(&narrower), [["Head"], ["a"]]);
}

/// A cell merged down two rows is pasted as it was written, spanning them: it and the cells
/// beside it are typed in. A cell holding a table of its own keeps it, its text not changed here.
#[test]
fn a_cell_merged_down_is_typed_in() {
    let parts = crate::pasted_tables("<table border=1><tr><td rowspan=2>Tall</td><td>b</td></tr><tr><td>c</td></tr></table>").expect("a table");
    let Some(crate::Pasted::Table(t)) = parts.into_iter().next() else { panic!("a table") };
    assert_eq!(grid(&t), [vec!["Tall", "b"], vec!["c"]]);
    assert!(t.code.contains("rowspan=\"2\""), "{}", t.code);
    let t = edited(&edited(&t, cell(0, 0, "Taller")), cell(1, 0, "x"));
    assert_eq!(grid(&t), [vec!["Taller", "b"], vec!["x"]]);
    let inner = crate::pasted_tables("<table border=1><tr><td><table><tr><td>in</td><td>side</td></tr></table></td><td>b</td></tr></table>")
        .expect("a table");
    let Some(crate::Pasted::Table(t)) = inner.into_iter().next() else { panic!("a table") };
    assert_eq!(edit_table(&t, &cell(0, 0, "x")), None);
    assert!(matches!(edit_table(&t, &TableEdit::InsertRow { row: 0, below: true }), Some(Edited::Table(_))));
}

/// Hostile code (a draft changed on the server) is read as any message's: no script, style or
/// picture comes back out.
#[test]
fn a_tables_code_read_again_is_written_again() {
    let code = "<style>td{color:red}</style><table onclick=\"x()\" background=\"http://x.example/a.png\"><tr>\
        <td style=\"background-image:url(http://x.example/b.png)\"><script>alert(1)</script><img src=\"http://x.example/c.png\">Hi</td>\
        <td class=\"evil\">there</td></tr></table>";
    let t = own_table(code).expect("a table");
    for no in ["<script", "<style", "onclick", "class=", "<img", "x.example", "alert"] {
        assert!(!t.code.contains(no), "{no}: {}", t.code);
    }
    assert_eq!(t.text, "Hi\tthere");
    assert_eq!(own_table("<p>no table</p>"), None);
    assert_eq!(own_table(""), None);
}
