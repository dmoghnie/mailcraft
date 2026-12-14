//! An ended session's tables are dropped [`KEPT_DAYS`] days after it ended, unless the person
//! keeps them; the person may still drop them sooner ([`super::local_drop`]). The store's
//! maintenance pass ([`drop_expired`]) does it, at start and every few minutes after, one session
//! at a time, each in a transaction of its own with the session's row locked: a session that
//! hasn't ended, or that the person keeps, is never touched.
use super::access::forget;
use pglite::{Error, PGlite};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many days after its session ended a session's tables are kept.
pub const KEPT_DAYS: i32 = 30;
/// The most sessions one pass drops the tables of: the next pass takes the rest.
const PASS: i64 = 64;

/// What the person chose for a session's tables, and when they go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expiry {
    /// The person keeps them.
    pub kept: bool,
    /// When they are dropped (Unix seconds): for an ended session the person doesn't keep them for.
    pub drops_at: Option<i64>,
}

/// An ended session whose tables are due at `$1` (Unix seconds), and its days kept `$2`.
const DUE: &str = "ended_at IS NOT NULL AND ended_at + $2::integer * interval '1 day' <= to_timestamp($1::bigint::double precision) \
    AND tables_kept IS NOT TRUE";

/// Drop the tables of every session that ended [`KEPT_DAYS`] days before `now` and that the
/// person doesn't keep. Returns how many sessions' tables were dropped.
pub async fn drop_expired(db: &PGlite, now: SystemTime) -> Result<usize, Error> {
    let now = now.duration_since(UNIX_EPOCH).ok().and_then(|since| i64::try_from(since.as_secs()).ok()).unwrap_or(0);
    // Only those that still have a schema or a role: tables dropped already aren't looked at again.
    let due = crate::query(
        db,
        &format!(
            "SELECT s.id FROM agent_sessions s WHERE {DUE} AND (EXISTS (SELECT 1 FROM pg_namespace WHERE nspname='mc_agent_'||s.id)
             OR EXISTS (SELECT 1 FROM pg_roles WHERE rolname='mc_agent_'||s.id)) ORDER BY s.id LIMIT {PASS}"
        ),
        &[&now, &KEPT_DAYS],
    )
    .await?;
    let mut dropped = 0;
    for row in &due {
        let session = row.get::<i64>(0)?;
        let tx = db.transaction().await?;
        // Checked again with its row held: the person may have kept them since.
        let still = tx.query(&format!("SELECT 1 FROM agent_sessions WHERE id=$3 AND {DUE} FOR UPDATE"), &[&now, &KEPT_DAYS, &session]).await?;
        if still.is_empty() {
            tx.rollback().await?;
            continue;
        }
        forget(&tx, session).await?;
        tx.query("DELETE FROM agent_table_shares WHERE session_id=$1", &[&session]).await?;
        tx.commit().await?;
        dropped += 1;
    }
    Ok(dropped)
}

/// The person keeps a session's tables past [`KEPT_DAYS`], or stops keeping them.
pub async fn local_keep(db: &PGlite, session: i64, keep: bool) -> Result<(), Error> {
    let rows = crate::query(db, "UPDATE agent_sessions SET tables_kept=$2 WHERE id=$1 RETURNING 1", &[&session, &keep]).await?;
    if rows.is_empty() {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    Ok(())
}

/// What the person chose for a session's tables, and when they go.
pub async fn local_expiry(db: &PGlite, session: i64) -> Result<Expiry, Error> {
    let rows = crate::query(
        db,
        "SELECT tables_kept IS TRUE, CASE WHEN tables_kept IS NOT TRUE THEN floor(extract(epoch FROM ended_at + $2::integer * interval '1 day'))::bigint END
         FROM agent_sessions WHERE id=$1",
        &[&session, &KEPT_DAYS],
    )
    .await?;
    let row = rows.first().ok_or_else(|| Error::Protocol("agent session unavailable".into()))?;
    Ok(Expiry { kept: row.get(0)?, drops_at: row.get(1)? })
}
