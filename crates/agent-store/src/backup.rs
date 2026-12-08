//! A local logical backup carries typed data only. Restoring it runs fixed SQL in one transaction.
use crate::migrations::{self, Step};
use pglite::{Error, PGlite, Transaction};
use serde_json::{Map, Value};
mod format;
use format::{MAX_BYTES, TABLES};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod current;

fn invalid() -> Error {
    Error::Protocol("invalid or unsupported agent backup".into())
}

fn too_big() -> Error {
    Error::Protocol("agent backup exceeds 64 MiB".into())
}

fn digest(tables: &Map<String, Value>) -> Result<String, Error> {
    use sha2::Digest;
    use std::fmt::Write;
    let bytes = serde_json::to_vec(tables).map_err(|_| invalid())?;
    Ok(sha2::Sha256::digest(&bytes).iter().fold(String::with_capacity(64), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

pub async fn save(db: &PGlite) -> Result<Vec<u8>, Error> {
    save_made(db, None).await
}

/// A backup that says when it was `made` (Unix seconds), as the store's current backup does: a
/// copy of the file keeps that, where a copy's modified time may not.
pub(crate) async fn save_made(db: &PGlite, made: Option<i64>) -> Result<Vec<u8>, Error> {
    let tx = db.transaction().await?;
    tx.exec("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
    let version = tx.query("SELECT version FROM agent_store_version WHERE singleton", &[]).await?;
    let version = version.first().ok_or_else(invalid)?.get::<i32>(0)?;
    let names = TABLES.iter().map(|&(name, _)| name.to_owned()).collect::<Vec<_>>();
    let bytes = save_tables(&tx, version, &names, made).await?;
    tx.commit().await?;
    Ok(bytes)
}

/// Every table of the store as it is at `version`, before a step changes it. Its tables are
/// read from the catalogue, since an older layout may name tables this build doesn't.
pub(crate) async fn save_before_upgrade(tx: &Transaction<'_>, version: i32) -> Result<Vec<u8>, Error> {
    let rows = tx
        .query(
            "SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace \
             WHERE n.nspname='public' AND c.relkind='r' AND c.relname LIKE 'agent\\_%' AND c.relname<>'agent_store_version' ORDER BY 1",
            &[],
        )
        .await?;
    let names = rows.iter().map(|row| row.get::<String>(0)).collect::<Result<Vec<_>, _>>()?;
    // The names go into SQL text below: only the store's own lower-case names are taken.
    if !names.iter().all(|name| name.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_')) {
        return Err(invalid());
    }
    save_tables(tx, version, &names, None).await
}

async fn save_tables(tx: &Transaction<'_>, version: i32, names: &[String], made: Option<i64>) -> Result<Vec<u8>, Error> {
    let mut tables = Map::new();
    let mut remaining = MAX_BYTES;
    for name in names {
        // Bound the JSON aggregation before materialising it. A backup over the limit still has the physical backup path.
        let size = tx.query(&format!("SELECT coalesce(sum(octet_length(row_to_json(r)::text)+1),0)::bigint FROM {name} r"), &[]).await?;
        let size = usize::try_from(size.first().ok_or_else(invalid)?.get::<i64>(0)?).map_err(|_| invalid())?;
        remaining = remaining.checked_sub(size).ok_or_else(too_big)?;
        let rows = tx.query(&format!("SELECT coalesce(json_agg(row_to_json(r)), '[]'::json)::text FROM {name} r"), &[]).await?;
        let text = rows.first().ok_or_else(invalid)?.get::<String>(0)?;
        tables.insert(name.clone(), serde_json::from_str(&text).map_err(|_| invalid())?);
    }
    let sha256 = digest(&tables)?;
    let mut archive = serde_json::json!({"format":format::FORMAT,"schema":version,"tables":tables,"sha256":sha256});
    // Outside the checksum, which covers the tables: a backup restores the same without it.
    if let (Some(made), Value::Object(fields)) = (made, &mut archive) {
        fields.insert("made".into(), made.into());
    }
    let bytes = serde_json::to_vec(&archive).map_err(|_| invalid())?;
    if bytes.len() > MAX_BYTES {
        return Err(too_big());
    }
    Ok(bytes)
}

/// Restore a backup taken by this build or an older one; an older one's tables are brought
/// forward through the same steps the store took.
pub async fn restore(db: &PGlite, bytes: &[u8]) -> Result<(), Error> {
    restore_with(db, bytes, migrations::STEPS).await
}

/// A backup's tables brought forward to this build's version, once its envelope and checksum
/// are checked; any database work comes after.
fn checked(bytes: &[u8], steps: &[Step]) -> Result<Map<String, Value>, Error> {
    let (schema, tables, checksum) = format::decode(bytes).ok_or_else(invalid)?;
    if checksum != digest(&tables)? {
        return Err(invalid());
    }
    let tables = migrations::forward_backup(tables, schema, steps).ok_or_else(invalid)?;
    if !format::complete(&tables) {
        return Err(invalid());
    }
    Ok(tables)
}

/// Whether `bytes` are a backup this build restores, checked without a database.
pub fn restorable(bytes: &[u8]) -> bool {
    checked(bytes, migrations::STEPS).is_ok()
}

pub(crate) async fn restore_with(db: &PGlite, bytes: &[u8], steps: &[Step]) -> Result<(), Error> {
    let tables = checked(bytes, steps)?;
    let tx = db.transaction().await?;
    // Scratch tables are working data, never in a backup; the sessions they belonged to are
    // replaced, and their IDs may name other sessions now, so every session's tables go.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    crate::scratch::tables::forget_all(&tx).await?;
    let names = TABLES.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(",");
    tx.exec(&format!("TRUNCATE {names} RESTART IDENTITY")).await?;
    tx.exec("ALTER TABLE agent_events DISABLE TRIGGER agent_event_inserted").await?;
    for &(name, identity) in TABLES {
        let document = serde_json::to_string(tables.get(name).ok_or_else(invalid)?).map_err(|_| invalid())?;
        // Names come only from TABLES. Every restored value is a bound parameter and goes through normal constraints.
        tx.query(
            &format!("INSERT INTO {name} OVERRIDING SYSTEM VALUE SELECT * FROM json_populate_recordset(NULL::{name},$1::text::json)"),
            &[&document],
        )
        .await?;
        if identity {
            let rows = tx.query(&format!("SELECT coalesce(max(id),0)+1 FROM {name}"), &[]).await?;
            let next = rows.first().ok_or_else(invalid)?.get::<i64>(0)?;
            if next < 1 {
                return Err(invalid());
            }
            tx.exec(&format!("ALTER TABLE {name} ALTER COLUMN id RESTART WITH {next}")).await?;
        }
    }
    tx.exec("ALTER TABLE agent_events ENABLE TRIGGER agent_event_inserted").await?;
    tx.commit().await
}

#[cfg(test)]
mod tests;
