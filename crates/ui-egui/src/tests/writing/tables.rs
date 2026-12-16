//! Tables pasted into a message (issue #268): cells copied in Excel, pasted, are a table in the
//! message, drawn as it will be sent where its text stands; Backspace after it takes it out
//! whole.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Cells copied in Excel, as its clipboard HTML has them (lines and alignment in a `<style>`).
const EXCEL: &str = "<html><head><style>.xl65 {border:.5pt solid windowtext; text-align:right}</style></head><body><table>\
    <tr><td class=xl65 style='text-align:left'>Paper</td><td class=xl65>12.50</td></tr>\
    <tr><td class=xl65 style='text-align:left'>Ink</td><td class=xl65>8.00</td></tr></table></body></html>";

#[test]
fn cells_pasted_from_excel_are_a_table_in_the_message() {
    let (mut a, _) = app("paste-table");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Prices", "body": "Prices below"}));
    frame(&ctx, &mut a, vec![]);
    let id = crate::rich_edit::body_id(a.session.compose.as_ref().expect("a message is written"));
    ctx.memory_mut(|m| m.request_focus(id));
    let mut state = egui::TextEdit::load_state(&ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(12))));
    state.store(&ctx, id);
    frame(&ctx, &mut a, vec![]);

    crate::TEST_CLIPBOARD_HTML.with(|h| *h.borrow_mut() = Some(EXCEL.to_string()));
    frame(&ctx, &mut a, vec![Event::Paste("Paper\t12.50\nInk\t8.00".into())]);
    crate::TEST_CLIPBOARD_HTML.with(|h| *h.borrow_mut() = None);
    let c = a.session.compose.clone().expect("a message is written");
    assert_eq!(c.body, "Prices below\nPaper\t12.50\nInk\t8.00");
    assert_eq!(c.table_places().len(), 1, "kept as a table");
    assert!(c.bodies().1.is_some_and(|h| h.contains("<table") && h.contains("border-top:1px solid #000000")));

    // Drawn as a table: each cell's text on its own (its text in the message unseen under it).
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let drawn = drawn_strings(&ctx, &mut a, SIZE);
    for cell in ["Paper", "12.50", "Ink", "8.00"] {
        assert!(drawn.iter().any(|d| d.trim() == cell), "{cell} drawn in its cell: {drawn:?}");
    }

    // Backspace right after it takes it out whole.
    frame(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    let c = a.session.compose.clone().expect("a message is written");
    assert_eq!(c.body, "Prices below");
    assert!(c.table_places().is_empty());
}

/// In the signature editor (a signature keeps its text, or code of its own) a table pasted is its
/// text, as before: only a message's own text keeps tables.
#[test]
fn a_table_pasted_into_a_signature_is_its_text() {
    let (mut a, _) = app("paste-table-signature");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Dialog(crate::Dialog::Signature(Box::new(crate::dialogs::SignatureForm::new(&a.session, "sample", false)))));
    frame(&ctx, &mut a, vec![]);
    let form = |a: &MailApp| match &a.ui.dialog {
        Some(crate::Dialog::Signature(f)) => Some(f.compose.clone()),
        _ => None,
    };
    let id = crate::rich_edit::body_id(&form(&a).expect("the signature editor"));
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut a, vec![]);
    crate::TEST_CLIPBOARD_HTML.with(|h| *h.borrow_mut() = Some(EXCEL.to_string()));
    frame(&ctx, &mut a, vec![Event::Paste("Paper\t12.50\nInk\t8.00".into())]);
    crate::TEST_CLIPBOARD_HTML.with(|h| *h.borrow_mut() = None);
    let c = form(&a).expect("the signature editor");
    assert!(c.body.contains("Paper") && c.body.contains("8.00"), "{:?}", c.body);
    assert!(c.tables.is_empty(), "no table kept");
}

/// The table's cells a screen reader is told of, row by row (in English or German).
fn cells(ctx: &egui::Context, a: &mut MailApp) -> Vec<egui::Pos2> {
    let cell = |n: &Named| matches!(n.label.as_deref(), Some("Table cell" | "Tabellenzelle"));
    let mut found: Vec<egui::Pos2> = named(ctx, a, SIZE).into_iter().filter(cell).filter_map(|n| n.centre()).collect();
    found.sort_by(|p, q| (p.y, p.x).partial_cmp(&(q.y, q.x)).unwrap_or(std::cmp::Ordering::Equal));
    found
}

/// Insert › Table (gap 21): a 3 × 2 table picked on the grid goes in at the cursor; a click on a
/// cell types in it; a row put in from a cell's right-click menu, and Undo takes it out again;
/// and the message goes out with the table as it is: a plain table, its cells' text in it.
#[test]
fn a_table_is_made_typed_in_and_sent() {
    let (mut a, _) = app("insert-table-ui");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Rota", "body": "Rota"}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    if let Some(ed) = a.ui.editor.as_mut() {
        ed.refocus = Some(4..4);
    }
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "More actions");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Table");
    frame(&ctx, &mut a, vec![]);
    let grid = named(&ctx, &mut a, SIZE).into_iter().find(|n| n.label.as_deref() == Some("Insert table")).and_then(|n| n.rect).expect("the grid");
    // Three columns across, two rows down (a square and its gap: 20 points).
    click(&ctx, &mut a, grid.min + egui::vec2(2.0 * 20.0 + 8.0, 20.0 + 8.0));
    frame(&ctx, &mut a, vec![]);
    let c = a.session.compose.clone().expect("a message is written");
    assert_eq!(c.body, "Rota\n\u{a0}\t\u{a0}\t\u{a0}\n\u{a0}\t\u{a0}\t\u{a0}", "a 2 × 3 table after the text");
    assert_eq!(c.table_places().len(), 1);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }

    // Typed in its second cell.
    let at = cells(&ctx, &mut a);
    assert_eq!(at.len(), 6, "{at:?}");
    click(&ctx, &mut a, at[1]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![Event::Text("Mon".into())]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("Rota\n\tMon\t"));
    // Tab to the next cell, typed in too.
    frame(&ctx, &mut a, vec![key(Key::Tab, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![Event::Text("Tue".into())]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("Rota\n\tMon\tTue"));

    // A row put in below the second, from its right-click menu.
    let at = cells(&ctx, &mut a);
    click_at(&ctx, &mut a, at[4], egui::PointerButton::Secondary, Modifiers::NONE);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Insert row below");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(cells(&ctx, &mut a).len(), 9, "a row more");
    // Undo in the text takes it out; Redo puts it back.
    let id = crate::rich_edit::body_id(a.session.compose.as_ref().expect("a message is written"));
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(cells(&ctx, &mut a).len(), 6, "undone");
    frame(&ctx, &mut a, vec![key(Key::Y, Modifiers::COMMAND)]);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(cells(&ctx, &mut a).len(), 9, "done again");

    // Sent: the table in its place, as plain HTML.
    a.run("compose.send", json!({"checked": true}));
    a.run("folder.open", json!({"account": "sample", "folder": "Sent"}));
    let k = a.session.list.iter().find(|m| m.subject == "Rota").map(|m| m.key.clone()).expect("sent");
    let raw = a.session.store.as_ref().and_then(|s| s.read_body(&k)).expect("its source");
    let html = mailcraft_engine::mime::html_body(&raw).expect("HTML");
    let table = html.split_once("<table").map(|(_, t)| t).unwrap_or_default();
    assert_eq!(table.matches("<tr>").count(), 3, "{html}");
    assert_eq!(table.matches("<td ").count(), 9, "{html}");
    assert!(table.contains("Mon") && table.contains("Tue") && table.contains("border-top:1px solid #000000"), "{html}");
    for no in ["<script", "<style", "class=\"x", "<img"] {
        assert!(!table.contains(no), "{no}: {html}");
    }
    assert!(html.find("Rota").zip(html.find("<table")).is_some_and(|(r, t)| r < t), "the text before it: {html}");
}

/// A new message in the main window holding "Rota" and a 2 × 3 table after it, drawn, its AccessKit
/// on; with `typing`, its second cell clicked to type in it.
fn a_table(name: &str, typing: bool) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Rota", "body": "Rota"}));
    a.run("compose.insertTable", json!({"rows": 2, "columns": 3}));
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    if typing {
        let at = cells(&ctx, &mut a);
        assert_eq!(at.len(), 6, "{at:?}");
        click(&ctx, &mut a, at[1]);
        frame(&ctx, &mut a, vec![]);
        assert!(a.ui.table_cell.is_some(), "a cell typed in");
    }
    (a, ctx)
}

/// Escape in a cell goes back to the text after the table: the message stays open (egui let go
/// of the keyboard as Escape came, before the cell could take it, and the message was closed).
#[test]
fn escape_in_a_cell_goes_back_to_the_text() {
    let (mut a, ctx) = a_table("table-cell-escape", true);
    frame(&ctx, &mut a, vec![Event::Text("Mon".into())]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.ui.dialog.is_none(), "nothing asked about closing it");
    let c = a.session.compose.clone().expect("still being written");
    assert_eq!(c.body, "Rota\n\tMon\t", "what was typed kept");
    assert!(a.ui.table_cell.is_none(), "the cell let go of");
    assert_eq!(ctx.memory(|m| m.focused()), Some(crate::rich_edit::body_id(&c)), "the keyboard in the text");
}

/// The text box a cell turns into when it's typed in is named for a screen reader, as the cell
/// was before (it was read as "edit" alone).
#[test]
fn a_cell_typed_in_is_named() {
    let (mut a, ctx) = a_table("table-cell-named", true);
    let boxes: Vec<Named> = named(&ctx, &mut a, SIZE).into_iter().filter(|n| n.role == egui::accesskit::Role::MultilineTextInput).collect();
    assert!(boxes.iter().any(|n| n.label.as_deref() == Some("Table cell")), "the cell's text box named");
    let unnamed: Vec<_> = boxes.iter().filter(|n| n.label.as_deref().is_none_or(|l| l.trim().is_empty())).map(|n| n.rect).collect();
    assert!(unnamed.is_empty(), "text boxes with no name: {unnamed:?}");
}

/// The Insert › Table grid tells a screen reader the size picked with the arrow keys (it was
/// only painted: the grid was "Insert table" whatever was picked), and Enter puts it in.
#[test]
fn the_size_picked_on_the_grid_is_said() {
    let (mut a, ctx) = a_table("table-grid-said", false);
    click_named(&ctx, &mut a, "More actions");
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Table");
    let out = sized_frame(&ctx, &mut a, SIZE, vec![]);
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    let grid = tree.nodes.iter().find(|(_, n)| n.label() == Some("Insert table")).map(|(id, _)| *id).expect("the grid");
    let focus = egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Focus,
        target_node: grid,
        target_tree: egui::accesskit::TreeId::ROOT,
        data: None,
    };
    frame(&ctx, &mut a, vec![Event::AccessKitActionRequest(focus)]);
    for k in [Key::ArrowRight, Key::ArrowRight, Key::ArrowDown] {
        frame(&ctx, &mut a, vec![key(k, Modifiers::NONE)]);
    }
    let said = named(&ctx, &mut a, SIZE).into_iter().find(|n| n.label.as_deref() == Some("Insert table")).and_then(|n| n.value);
    assert_eq!(said.as_deref(), Some("3 × 2 table"), "the size picked");
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().map(|c| c.table_places().len()), Some(2), "a table put in");
}

/// A right-click in the cell being typed in opens one menu: Cut, Copy, Paste and Select all, then
/// its rows and columns. The text boxes' own menu opened as well, over the cell's and under the
/// same id. Cut and Copy are there for what was selected in the cell before the right-click.
#[test]
fn a_cell_typed_in_has_one_menu() {
    let (mut a, ctx) = a_table("table-cell-menu", true);
    frame(&ctx, &mut a, vec![Event::Text("Mon".into())]);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let at = cells(&ctx, &mut a);
    click_at(&ctx, &mut a, at[1], egui::PointerButton::Secondary, Modifiers::NONE);
    frame(&ctx, &mut a, vec![]);
    let shown = named(&ctx, &mut a, SIZE);
    let items = [
        "Cut Ctrl+X",
        "Copy Ctrl+C",
        "Paste Ctrl+V",
        "Select all Ctrl+A",
        "Insert row above",
        "Insert row below",
        "Insert column to the left",
        "Insert column to the right",
        "Delete row",
        "Delete column",
        "Delete table",
    ];
    let mut rects = Vec::new();
    for item in items {
        let found: Vec<&Named> = shown.iter().filter(|n| n.label.as_deref() == Some(item)).collect();
        assert_eq!(found.len(), 1, "{item} once");
        assert!(!found.iter().any(|n| n.disabled), "{item} can be picked");
        rects.extend(found.iter().filter_map(|n| n.rect).map(|r| (item, r)));
    }
    for (i, (one, r)) in rects.iter().enumerate() {
        for (other, q) in rects.iter().skip(i + 1) {
            assert!(r.intersect(*q).area() < 1.0, "{one} and {other} drawn over each other");
        }
    }
    assert!(a.ui.table_cell.is_some(), "still typed in");
}

/// Whether the item `label` of the menu shown can be picked.
fn can_pick(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Option<bool> {
    named(ctx, a, SIZE).into_iter().find(|n| n.label.as_deref() == Some(label)).map(|n| !n.disabled)
}

/// The cell drawn between the first row's top and the last's: one merged down both.
fn merged(at: &[egui::Pos2]) -> egui::Pos2 {
    let (first, last) = (at.first().map_or(0.0, |p| p.y), at.last().map_or(0.0, |p| p.y));
    at.iter().copied().find(|p| p.y > first + 1.0 && p.y < last - 1.0).unwrap_or_else(|| panic!("the merged cell: {at:?}"))
}

/// A cell merged with the one below it from its right-click menu (gap 21) is one cell drawn as
/// tall as both, typed in where it stands; Split cell makes them two again, its text in the
/// first. Split cell can't be picked on a cell spanning nothing, nor a merge past the table.
#[test]
fn cells_are_merged_and_split_from_the_menu() {
    let (mut a, ctx) = a_table("table-cell-merge", false);
    let at = cells(&ctx, &mut a);
    click_at(&ctx, &mut a, at[1], egui::PointerButton::Secondary, Modifiers::NONE);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(can_pick(&ctx, &mut a, "Split cell"), Some(false));
    assert_eq!(can_pick(&ctx, &mut a, "Merge with the cell to the right"), Some(true));
    click_named(&ctx, &mut a, "Merge with the cell below");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let c = a.session.compose.clone().expect("a message is written");
    assert!(c.tables[0].code.contains("rowspan=\"2\""), "{}", c.tables[0].code);
    // Drawn beside the rows it spans: five cells, the merged one between the rows' tops.
    let at = cells(&ctx, &mut a);
    assert_eq!(at.len(), 5, "{at:?}");
    let tall = merged(&at);
    click(&ctx, &mut a, tall);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![Event::Text("Both".into())]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("Rota\n\tBoth\t"), "typed in the merged cell");
    // The last row's cells have nothing below them.
    let at = cells(&ctx, &mut a);
    click_at(&ctx, &mut a, at[4], egui::PointerButton::Secondary, Modifiers::NONE);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(can_pick(&ctx, &mut a, "Merge with the cell below"), Some(false));
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    // Split again.
    let tall = merged(&cells(&ctx, &mut a));
    click_at(&ctx, &mut a, tall, egui::PointerButton::Secondary, Modifiers::NONE);
    frame(&ctx, &mut a, vec![]);
    click_named(&ctx, &mut a, "Split cell");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(cells(&ctx, &mut a).len(), 6, "two cells again");
    let c = a.session.compose.clone().expect("a message is written");
    assert_eq!(c.body, "Rota\n\tBoth\t");
    assert!(!c.tables[0].code.contains("rowspan"), "{}", c.tables[0].code);
}

/// A table with a merged cell, its menu open, drawn in German in light and dark: the menu's
/// merge and split items in German, the cells all there.
#[test]
fn a_merged_table_is_drawn_in_german_light_and_dark() {
    for dark in [false, true] {
        let _german = crate::tests::windows::layout::Dressed::new(SIZE, "de");
        let (mut a, ctx) = a_table(if dark { "table-merge-de-dark" } else { "table-merge-de-light" }, false);
        a.ui.dark = Some(dark);
        a.run("compose.editTable", json!({"table": 0, "do": "mergeRight", "row": 0, "cell": 0}));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let at = cells(&ctx, &mut a);
        assert_eq!(at.len(), 5, "{at:?}");
        click_at(&ctx, &mut a, at[0], egui::PointerButton::Secondary, Modifiers::NONE);
        frame(&ctx, &mut a, vec![]);
        let texts = drawn_strings(&ctx, &mut a, SIZE);
        for said in ["Mit der Zelle rechts verbinden", "Mit der Zelle darunter verbinden", "Zelle teilen"] {
            assert!(has(&texts, said), "{said} (dark: {dark}): {texts:?}");
        }
    }
}

/// The line between a table's first two columns dragged 60 points to the right (gap 21), in
/// light and dark: the first column wider and the second narrower, the third as it was, kept as
/// shares of the table; Undo puts them back.
#[test]
fn a_columns_line_is_dragged() {
    for dark in [false, true] {
        let (mut a, ctx) = a_table(if dark { "table-column-drag-dark" } else { "table-column-drag" }, false);
        a.ui.dark = Some(dark);
        for _ in 0..2 {
            frame(&ctx, &mut a, vec![]);
        }
        drag_first_line(&ctx, &mut a);
    }
}

fn drag_first_line(ctx: &egui::Context, a: &mut MailApp) {
    let at = cells(ctx, a);
    let line = egui::pos2((at[0].x + at[1].x) / 2.0, at[0].y);
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(ctx, a, vec![Event::PointerMoved(line)]);
    frame(ctx, a, vec![press(line, true)]);
    for k in 1..=6 {
        frame(ctx, a, vec![Event::PointerMoved(line + egui::vec2(10.0 * k as f32, 0.0))]);
    }
    frame(ctx, a, vec![press(line + egui::vec2(60.0, 0.0), false)]);
    for _ in 0..2 {
        frame(ctx, a, vec![]);
    }
    let code = a.session.compose.as_ref().map(|c| c.tables[0].code.clone()).unwrap_or_default();
    let shares: Vec<u32> = code.split("width=\"").skip(2).take(3).filter_map(|w| w.split('%').next()?.parse().ok()).collect();
    assert_eq!(shares.len(), 3, "{code}");
    assert!(shares[0] > 33 && shares[1] < 33 && (32..=34).contains(&shares[2]), "{shares:?}: {code}");
    assert!(a.ui.table_cell.is_none(), "no cell typed in by the drag");
    // Undone from the message's text.
    let body = crate::rich_edit::body_id(a.session.compose.as_ref().expect("a message is written"));
    ctx.memory_mut(|m| m.request_focus(body));
    frame(ctx, a, vec![key(Key::Z, Modifiers::COMMAND)]);
    frame(ctx, a, vec![]);
    let code = a.session.compose.as_ref().map(|c| c.tables[0].code.clone()).unwrap_or_default();
    assert_eq!(code.matches("width=\"33%\"").count(), 6, "{code}");
}

/// A table pasted 1,800 pixels wide, its columns 600 each, drawn narrower in the message: its
/// first line dragged right makes the first column wider and the second narrower, the third and
/// the table as wide as they were written (each column was written as narrow as it was drawn).
#[test]
fn a_wide_tables_line_is_dragged_as_it_was_written() {
    let (mut a, ctx) = a_table("table-column-drag-wide", false);
    let code = "<table width=\"1800\" border=\"1\"><tr><td width=\"600\"></td><td width=\"600\"></td><td width=\"600\"></td></tr>\
        <tr><td width=\"600\"></td><td width=\"600\"></td><td width=\"600\"></td></tr></table>";
    let wide = mailcraft_engine::mime::own_table(code).expect("a table");
    if let Some(c) = a.session.compose.as_mut() {
        assert_eq!(c.tables[0].text, wide.text, "in the same place in the text");
        c.tables[0] = wide;
    }
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let at = cells(&ctx, &mut a);
    assert!(at[2].x - at[0].x < 1200.0, "drawn narrower than written: {at:?}");
    drag(&ctx, &mut a, egui::pos2((at[0].x + at[1].x) / 2.0, at[0].y), 60.0);
    let code = a.session.compose.as_ref().map(|c| c.tables[0].code.clone()).unwrap_or_default();
    let widths: Vec<u32> = code.split("width=\"").skip(1).filter_map(|w| w.split('"').next()?.parse().ok()).collect();
    assert_eq!(widths.len(), 7, "{code}");
    assert_eq!(widths[0], 1800, "the table as wide as it was: {code}");
    assert!(widths[1] > 600 && widths[2] < 600 && (599..=601).contains(&widths[3]), "{widths:?}: {code}");
    assert_eq!(widths[1] + widths[2] + widths[3], 1800, "{widths:?}");
}

/// The pointer pressed at `from`, moved `by` points right in six steps, and let go.
fn drag(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, by: f32) {
    drag_via(ctx, a, from, by, by);
}

/// The pointer pressed at `from`, moved `via` points right in six steps, and let go `by` points
/// right of it.
fn drag_via(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, via: f32, by: f32) {
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(ctx, a, vec![Event::PointerMoved(from)]);
    frame(ctx, a, vec![press(from, true)]);
    for k in 1..=6 {
        frame(ctx, a, vec![Event::PointerMoved(from + egui::vec2(via * k as f32 / 6.0, 0.0))]);
    }
    frame(ctx, a, vec![Event::PointerMoved(from + egui::vec2(by, 0.0))]);
    frame(ctx, a, vec![press(from + egui::vec2(by, 0.0), false)]);
    frame(ctx, a, vec![]);
}

/// A column's line dragged a point, its widths as they were (shares of the table, rounded),
/// takes no undo step: Undo then takes back the drag before it. One Undo did nothing.
#[test]
fn a_line_dragged_to_no_change_takes_no_undo_step() {
    let (mut a, ctx) = a_table("table-column-drag-none", false);
    for _ in 0..2 {
        frame(&ctx, &mut a, vec![]);
    }
    let code = |a: &MailApp| a.session.compose.as_ref().map(|c| c.tables[0].code.clone()).unwrap_or_default();
    let at = cells(&ctx, &mut a);
    drag(&ctx, &mut a, egui::pos2((at[0].x + at[1].x) / 2.0, at[0].y), 60.0);
    let dragged = code(&a);
    assert_eq!(dragged.matches("width=\"33%\"").count(), 2, "only the third column as it was: {dragged}");
    // The line where the first cell (now wider) ends.
    let first = named(&ctx, &mut a, SIZE)
        .into_iter()
        .filter(|n| n.label.as_deref() == Some("Table cell"))
        .filter_map(|n| n.rect)
        .min_by(|p, q| (p.min.y, p.min.x).partial_cmp(&(q.min.y, q.min.x)).unwrap_or(std::cmp::Ordering::Equal))
        .expect("the first cell");
    // Dragged away and back, let go a point and a little left of where it was.
    drag_via(&ctx, &mut a, egui::pos2(first.right(), first.center().y), 30.0, -1.2);
    assert_eq!(code(&a), dragged, "a point is no change");
    let body = crate::rich_edit::body_id(a.session.compose.as_ref().expect("a message is written"));
    ctx.memory_mut(|m| m.request_focus(body));
    frame(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(code(&a).matches("width=\"33%\"").count(), 6, "the drag before undone: {}", code(&a));
}
