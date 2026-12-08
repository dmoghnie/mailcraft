//! Store and retrieve memories within one agent session and embedding model.

use pglite::{Error, PGlite};
mod nearest;

fn vector(values: &[f32]) -> Result<String, Error> {
    if values.is_empty() || values.len() > 16000 || !values.iter().all(|v| v.is_finite()) || !values.iter().any(|v| *v != 0.0) {
        return Err(Error::Protocol("expected 1 to 16000 finite embedding values with a nonzero norm".into()));
    }
    Ok(format!("[{}]", values.iter().map(f32::to_string).collect::<Vec<_>>().join(",")))
}

/// Save a memory and its event atomically. The caller supplies the authenticated owner.
pub async fn remember(db: &PGlite, owner: &str, session: i64, model: &str, body: &str, values: &[f32]) -> Result<i64, Error> {
    if body.is_empty() || body.len() > 65_536 {
        return Err(Error::Protocol("memory text must contain 1 to 65536 bytes".into()));
    }
    let embedding = vector(values)?;
    let tx = db.transaction().await?;
    // Lock the session before allocating its event ID so concurrent saves commit in cursor order.
    let rows = tx
        .query(
            "INSERT INTO agent_memories(session_id, model, body, embedding)
         SELECT id, $3, $4, $5::text::vector FROM agent_sessions WHERE owner=$1 AND id=$2 AND ended_at IS NULL FOR UPDATE RETURNING id",
            &[&owner, &session, &model, &body, &embedding],
        )
        .await?;
    let id = rows.first().ok_or_else(|| Error::Protocol("agent session unavailable".into()))?.get::<i64>(0)?;
    tx.query("INSERT INTO agent_events(session_id, kind) VALUES ($1, 'memory.saved')", &[&session]).await?;
    tx.commit().await?;
    Ok(id)
}

/// Rank memories within the authenticated session, model and dimension. Large indexed
/// collections use approximate cosine neighbours; returned rows are ordered by distance and ID.
pub async fn nearest(db: &PGlite, owner: &str, session: i64, model: &str, values: &[f32], limit: u8) -> Result<Vec<(i64, String)>, Error> {
    nearest::search(db, owner, session, model, values, limit).await
}
