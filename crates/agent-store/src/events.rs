//! Notifications wake consumers so they can read the committed event from the database.

use pglite::{Error, PGlite};

const CHANNEL: &str = "mailcraft_agent_events";

/// Register a callback for positive database row IDs and return its cancellation token.
pub async fn listen(db: &PGlite, callback: impl Fn(i64) + Send + Sync + 'static) -> Result<u64, Error> {
    db.listen(CHANNEL, move |payload| {
        if let Some(id) = payload.parse::<i64>().ok().filter(|id| *id > 0) {
            callback(id);
        }
    })
    .await
}

/// Remove just the callback associated with this token.
pub async fn unlisten(db: &PGlite, token: u64) -> Result<(), Error> {
    db.unlisten_token(CHANNEL, token).await
}

/// Resolve a notification only for the caller's session. A stale or inaccessible ID yields no event.
pub async fn event_kind(db: &PGlite, owner: &str, session: i64, event: i64) -> Result<Option<String>, Error> {
    let rows = crate::query(
        db,
        "SELECT e.kind FROM agent_events e JOIN agent_sessions s ON s.id=e.session_id
             WHERE e.id=$1 AND s.id=$2 AND s.owner=$3",
        &[&event, &session, &owner],
    )
    .await?;
    rows.first().map(|row| row.get(0)).transpose()
}
