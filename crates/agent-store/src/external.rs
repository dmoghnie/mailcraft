//! Resumable sessions for clients of the authenticated desktop control channel.
use pglite::{Error, PGlite};

/// Issue a random bearer credential once. Only its digest is kept in the database.
pub async fn create(db: &PGlite) -> Result<(i64, String), Error> {
    create_named(db, "", "").await
}

/// Display names describe a run. Only the credential authorizes access to it.
pub async fn create_named(db: &PGlite, agent: &str, run: &str) -> Result<(i64, String), Error> {
    let rows = crate::query(db, "SELECT gen_random_uuid()::text", &[]).await?;
    let token = rows.first().ok_or_else(|| Error::Protocol("session credential unavailable".into()))?.get::<String>(0)?;
    let owner = digest(&token);
    let session = super::start_named_session(db, &owner, agent, run).await?;
    Ok((session, token))
}

/// Resolve a credential to the owner used by store operations, scoped to the named session. A
/// session that ended resolves to none: its credential works no more.
pub async fn resume(db: &PGlite, session: i64, token: &str) -> Result<Option<String>, Error> {
    if !valid_credential(token) {
        return Ok(None);
    }
    let owner = digest(token);
    let rows = crate::query(db, "SELECT owner FROM agent_sessions WHERE id=$1 AND owner=$2 AND ended_at IS NULL", &[&session, &owner]).await?;
    rows.first().map(|row| row.get(0)).transpose()
}

pub(super) fn valid_credential(token: &str) -> bool {
    token.len() == 36 && token.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

// Hash before binding to a query so database diagnostics never receive a bearer credential.
pub(super) fn digest(token: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    format!("external:{hash}")
}

/// Save a memory after resolving the caller's session credential.
pub async fn remember(db: &PGlite, session: i64, token: &str, model: &str, body: &str, values: &[f32]) -> Result<i64, Error> {
    let owner = authorized_owner(db, session, token).await?;
    super::memory::remember(db, &owner, session, model, body, values).await
}

/// Search only the memories belonging to the session that issued the credential.
pub async fn nearest(db: &PGlite, session: i64, token: &str, model: &str, values: &[f32], limit: u8) -> Result<Vec<(i64, String)>, Error> {
    let owner = authorized_owner(db, session, token).await?;
    super::memory::nearest(db, &owner, session, model, values, limit).await
}

pub(super) async fn authorized_owner(db: &PGlite, session: i64, token: &str) -> Result<String, Error> {
    resume(db, session, token).await?.ok_or_else(|| Error::Protocol("agent session unavailable".into()))
}

/// Read committed events after the last ID the client processed, in cursor order.
pub async fn events_after(db: &PGlite, session: i64, token: &str, after: i64, limit: u8) -> Result<Vec<(i64, String)>, Error> {
    let owner = authorized_owner(db, session, token).await?;
    let rows = crate::query(
        db,
        "SELECT e.id, e.kind FROM agent_events e JOIN agent_sessions s ON s.id=e.session_id
             WHERE s.owner=$1 AND s.id=$2 AND e.id>$3 ORDER BY e.id LIMIT $4",
        &[&owner, &session, &after, &i64::from(limit)],
    )
    .await?;
    rows.iter().map(|row| Ok((row.get(0)?, row.get(1)?))).collect()
}
