//! A local logical backup carries typed data only. Restoring it runs fixed SQL in one transaction.
use pglite::{Error, PGlite};
use serde_json::{Map, Value};
mod format;
use format::{MAX_BYTES, TABLES};

fn invalid() -> Error {
    Error::Protocol("invalid or unsupported agent backup".into())
}

async fn digest(db: &PGlite, tables: &Map<String, Value>) -> Result<String, Error> {
    let bytes = serde_json::to_vec(tables).map_err(|_| invalid())?;
    let rows = crate::query(db, "SELECT encode(sha256($1::bytea),'hex')", &[&bytes]).await?;
    rows.first().ok_or_else(invalid)?.get(0)
}

pub async fn save(db: &PGlite) -> Result<Vec<u8>, Error> {
    let tx = db.transaction().await?;
    tx.exec("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
    let mut tables = Map::new();
    let mut remaining = MAX_BYTES;
    for &(name, _) in TABLES {
        // Bound the JSON aggregation before materialising it. A backup over the limit still has the physical backup path.
        let size = tx.query(&format!("SELECT coalesce(sum(octet_length(row_to_json(r)::text)+1),0)::bigint FROM {name} r"), &[]).await?;
        let size = usize::try_from(size.first().ok_or_else(invalid)?.get::<i64>(0)?).map_err(|_| invalid())?;
        remaining = remaining.checked_sub(size).ok_or_else(|| Error::Protocol("agent backup exceeds 64 MiB".into()))?;
        let rows = tx.query(&format!("SELECT coalesce(json_agg(row_to_json(r)), '[]'::json)::text FROM {name} r"), &[]).await?;
        let text = rows.first().ok_or_else(invalid)?.get::<String>(0)?;
        tables.insert(name.into(), serde_json::from_str(&text).map_err(|_| invalid())?);
    }
    tx.commit().await?;
    let sha256 = digest(db, &tables).await?;
    let bytes =
        serde_json::to_vec(&serde_json::json!({"format":"mailcraft-agent-store-v1","tables":tables,"sha256":sha256})).map_err(|_| invalid())?;
    if bytes.len() > MAX_BYTES {
        return Err(Error::Protocol("agent backup exceeds 64 MiB".into()));
    }
    Ok(bytes)
}

pub async fn restore(db: &PGlite, bytes: &[u8]) -> Result<(), Error> {
    let (tables, checksum) = format::decode(bytes).ok_or_else(invalid)?;
    if checksum != digest(db, &tables).await? {
        return Err(invalid());
    }
    let tx = db.transaction().await?;
    let names = TABLES.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(",");
    tx.exec(&format!("TRUNCATE {names} RESTART IDENTITY")).await?;
    tx.exec("ALTER TABLE agent_events DISABLE TRIGGER agent_event_inserted").await?;
    for &(name, identity) in TABLES {
        let document = serde_json::to_string(&tables[name]).map_err(|_| invalid())?;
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
