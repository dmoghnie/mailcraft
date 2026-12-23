//! `local.documents`: the window keeps the store's copy of the indexed documents' records whole
//! ([`crate::documents`], fork issue 213), a batch of writes at a time, all or none. Only the
//! desktop's private connection reaches it (the window's Bridge passes no outside `local.*`
//! method on). A record names the person's own files: nothing here gives one back, only how
//! many are kept. Every bound is checked before the store is asked, so the largest batch stays
//! under the shortest line a transport carries (`meanings::LINE_MOST`).
use crate::PGlite;
use crate::documents::{self, Record, Write};
use serde_json::{Value, json};

/// A record as the window sends it: every field as it should be, or refused.
fn record(v: &Value) -> Result<Record, &'static str> {
    let text = |k: &str| match v.get(k) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err("Invalid document"),
    };
    let number = |k: &str| match v.get(k) {
        None | Some(Value::Null) => Ok(0),
        // A number past what the store counts in is its most.
        Some(n) => n.as_i64().or_else(|| n.as_u64().map(|_| i64::MAX)).ok_or("Invalid document"),
    };
    let pages = match v.get("pages") {
        None | Some(Value::Null) => None,
        Some(n) => Some(n.as_u64().map(|n| i32::try_from(n).unwrap_or(i32::MAX)).ok_or("Invalid document")?),
    };
    let cut = match v.get("cut") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(cut)) => *cut,
        Some(_) => return Err("Invalid document"),
    };
    Ok(Record {
        id: text("id")?,
        folder: text("folder")?,
        path: text("path")?,
        source: text("source")?,
        source_name: text("sourceName")?,
        source_id: text("sourceId")?,
        date: number("date")?,
        size: number("size")?.max(0),
        modified: number("modified")?,
        indexed: number("indexed")?,
        hash: text("hash")?,
        kind: text("kind")?,
        pages,
        cut,
    })
}

/// `local.documents`: the window's writes made, all or none; how many records are kept.
pub(super) async fn local(db: &PGlite, p: &Value) -> Result<Value, &'static str> {
    let rows = p["writes"].as_array().filter(|w| w.len() <= documents::WRITES_MOST).ok_or("Invalid document writes")?;
    let writes = rows
        .iter()
        .map(|w| match w["op"].as_str() {
            Some("reset") => Ok(Write::Reset),
            Some("put") => Ok(Write::Put(Box::new(record(&w["document"])?))),
            Some("drop") => Ok(Write::Drop(w["id"].as_str().ok_or("Invalid document")?.to_owned())),
            _ => Err("Invalid document write"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let kept = documents::apply(db, &writes).await.map_err(|_| "The documents' records couldn't be saved")?;
    Ok(json!({"kept": kept}))
}
