//! Commands: tables in the message being written (gap 21), made from nothing and changed.

use mailcraft_mime::rich::Styles;

use super::*;

pub(in crate::cmd) fn commands() -> Vec<CommandSpec> {
    vec![
        // Insert › Table (gap 21): an empty table at the cursor.
        CommandSpec::new("compose.insertTable", "Insert table", "Message › Insert", insert_table)
            .params(r#"{"rows": number, "columns": number (at most 63, and 1500 cells), "at"?: number (the character it goes in at; default the end)} (answers {"at": where the cursor goes, "tables": the message's tables})"#)
            .when(has_compose),
        CommandSpec::new("compose.editTable", "Change table", "Message › Table", edit_table)
            .params(r#"{"table": number (the message's tables in order, 0 the first), "do": "text"|"rowAbove"|"rowBelow"|"columnLeft"|"columnRight"|"deleteRow"|"deleteColumn"|"mergeRight"|"mergeDown"|"split"|"widths"|"deleteTable", "row"?: number, "cell"?: number (in its row as written, a cell merged down in its first; both from 0, default 0), "text"?: string (the cell's, for "text"), "marks"?: bool (the text written with light marks: **bold**, *italic*, ~~struck~~, `code`, [text](url)), "widths"?: [number] (each column's width as drawn, left to right, in pixels, for "widths")} (answers {"changed": bool, "tables": the message's tables})"#)
            .when(has_compose),
    ]
}

/// Insert › Table (gap 21): an empty table of `rows` × `columns` at `at` (the end by default).
fn insert_table(s: &mut Session, v: &Value) -> Result<Value, CmdError> {
    let size = |k: &str| p::u64(v, k).and_then(|n| usize::try_from(n).ok()).ok_or_else(|| CmdError::Params(format!("`{k}` (number) is required")));
    let (rows, columns) = (size("rows")?, size("columns")?);
    let c = s.composing_mut()?;
    let n = c.body.chars().count();
    let at = p::u64(v, "at").map_or(n, |a| usize::try_from(a).unwrap_or(n).min(n));
    if c.plain {
        return Err(CmdError::Disabled("a message sent as plain text has no tables".into()));
    }
    let cursor = c.insert_table(at..at, rows, columns).ok_or_else(|| {
        CmdError::Params(format!(
            "a table is 1 to {} columns and at most {} cells, in a message not yet holding its most tables",
            mailcraft_mime::TABLE_COLUMNS_MAX,
            mailcraft_mime::TABLE_EDIT_CELLS_MAX,
        ))
    })?;
    Ok(json!({ "at": cursor, "tables": c.table_places().len() }))
}

/// A table in the message changed (gap 21): a cell's text, a row or column put in or taken out,
/// a cell merged with the one after it or below it or split again, its columns' widths, or the
/// table taken out.
fn edit_table(s: &mut Session, v: &Value) -> Result<Value, CmdError> {
    use mailcraft_mime::TableEdit as E;
    let number = |k: &str| p::u64(v, k).map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let (row, cell) = (number("row"), number("cell"));
    let what = p::req_str(v, "do")?;
    let c = s.composing_mut()?;
    let which = p::u64(v, "table").ok_or_else(|| CmdError::Params("`table` (number) is required".into()))?;
    let places = c.table_places();
    let Some(&(i, _)) = usize::try_from(which).ok().and_then(|n| places.get(n)) else {
        return Err(CmdError::Params(format!("the message has {} tables", places.len())));
    };
    let e = match what {
        "text" => {
            // No longer than a table's code can be: past it, no table is written anyway.
            let text: String = p::req_str(v, "text")?.chars().take(mailcraft_mime::TABLE_CODE_MAX).collect();
            let (text, styles) =
                if p::bool(v, "marks") == Some(true) { mailcraft_mime::rich::from_markup(&text) } else { (text.clone(), Styles::plain(&text)) };
            E::Cell { row, cell, text, styles }
        }
        "rowAbove" => E::InsertRow { row, below: false },
        "rowBelow" => E::InsertRow { row, below: true },
        "columnLeft" => E::InsertColumn { row, cell, right: false },
        "columnRight" => E::InsertColumn { row, cell, right: true },
        "deleteRow" => E::DeleteRow { row },
        "deleteColumn" => E::DeleteColumn { row, cell },
        "mergeRight" => E::Merge { row, cell, down: false },
        "mergeDown" => E::Merge { row, cell, down: true },
        "split" => E::Split { row, cell },
        "widths" => E::Widths(widths(v)?),
        "deleteTable" => {
            let changed = c.delete_table(i);
            return Ok(json!({ "changed": changed, "tables": c.table_places().len() }));
        }
        other => return Err(CmdError::Params(format!("`do` can't be {other:?}"))),
    };
    let changed = c.edit_table(i, &e);
    Ok(json!({ "changed": changed, "tables": c.table_places().len() }))
}

/// The columns' widths asked for: whole pixels, no more of them than a table has places.
fn widths(v: &Value) -> Result<Vec<u32>, CmdError> {
    let bad = || CmdError::Params("`widths` is a list of each column's width in pixels".into());
    let list = v.get("widths").and_then(Value::as_array).ok_or_else(bad)?;
    if list.len() > mailcraft_mime::TABLE_EDIT_CELLS_MAX {
        return Err(bad());
    }
    list.iter().map(|w| w.as_u64().and_then(|w| u32::try_from(w).ok()).ok_or_else(bad)).collect()
}
