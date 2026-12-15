//! The `view.listColumns` command: the message list's columns as chosen.

use super::*;

/// The single-line list's columns (issue #345): one shown or hidden, one's width as dragged (or
/// back to its own), or every width back.
pub(super) fn list_columns(s: &mut Session, v: &Value) -> CmdResult {
    let mut cols = s.prefs.list_columns.clone();
    if p::bool(v, "resetWidths") == Some(true) {
        cols.widths.clear();
    }
    if p::bool(v, "resetOrder") == Some(true) {
        cols.order.clear();
    }
    // Moved (issue #358): those named first, the rest after them as they stand.
    if let Some(order) = v.get("order") {
        let codes = order.as_array().ok_or_else(|| CmdError::Params("`order` is a list of columns".into()))?;
        let mut first = Vec::with_capacity(codes.len());
        for code in codes {
            let c = code
                .as_str()
                .and_then(crate::ListColumn::from_code)
                .ok_or_else(|| CmdError::Params(format!("`{code}` in `order` isn't one of {}", crate::ListColumn::codes())))?;
            first.push(c);
        }
        cols.reorder(&first);
    }
    let column = match p::str(v, "column") {
        Some(code) => Some(
            crate::ListColumn::from_code(code).ok_or_else(|| CmdError::Params(format!("`{code}` isn't one of {}", crate::ListColumn::codes())))?,
        ),
        None => None,
    };
    if column.is_none() && (v.get("shown").is_some() || v.get("width").is_some()) {
        return Err(CmdError::Params("say which `column`".into()));
    }
    if let Some(c) = column {
        if let Some(shown) = v.get("shown") {
            let shown = shown.as_bool().ok_or_else(|| CmdError::Params("`shown` is true or false".into()))?;
            cols.show(c, shown);
            if cols.hidden.contains(&crate::ListColumn::From) && cols.hidden.contains(&crate::ListColumn::Subject) {
                return Err(CmdError::Params("From and Subject can't both be hidden".into()));
            }
        }
        match v.get("width") {
            None => {}
            Some(Value::Null) => {
                cols.widths.remove(&c);
            }
            Some(w) => {
                let w = crate::ListColumns::width_of(w).ok_or_else(|| CmdError::Params("`width` is a number of points, or null".into()))?;
                cols.widths.insert(c, w);
            }
        }
    }
    s.prefs.list_columns = cols.tidy();
    let c = &s.prefs.list_columns;
    let hidden: Vec<&str> = c.hidden.iter().map(|c| c.code()).collect();
    let added: Vec<&str> = c.added.iter().map(|c| c.code()).collect();
    let widths: serde_json::Map<String, Value> = c.widths.iter().map(|(c, w)| (c.code().to_string(), json!(w))).collect();
    let order: Vec<&str> = c.ordered().into_iter().map(|c| c.code()).collect();
    Ok(json!({"hidden": hidden, "added": added, "widths": widths, "order": order, "checkboxes": c.checkboxes}))
}
