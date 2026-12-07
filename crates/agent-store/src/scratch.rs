//! Replaceable session working data. Quotas count UTF-8 bytes of keys and values.
use pglite::{Error, PGlite};

pub const QUOTA_EXCEEDED: &str = "scratch quota exceeded; remove working data or raise the limit in local settings";

#[derive(Debug, PartialEq, Eq)]
pub struct Usage {
    pub run_bytes: i64,
    pub agent_bytes: i64,
    pub run_limit: i64,
    pub agent_limit: i64,
}

const USAGE: &str = "SELECT
    coalesce(sum(octet_length(v.name)+octet_length(v.value)) FILTER (WHERE v.session_id=scope.id),0)::bigint,
    coalesce(sum(octet_length(v.name)+octet_length(v.value)),0)::bigint,
    limits.run_bytes,limits.agent_bytes FROM agent_sessions scope
    JOIN agent_sessions peers ON peers.id=scope.id OR (scope.agent_name<>'' AND peers.agent_name=scope.agent_name)
    LEFT JOIN agent_scratch v ON v.session_id=peers.id CROSS JOIN agent_scratch_limits limits
    WHERE scope.id=$1 GROUP BY scope.id,limits.run_bytes,limits.agent_bytes";

fn unavailable() -> Error {
    Error::Protocol("agent session unavailable".into())
}

fn usage(rows: &[pglite::Row]) -> Result<Usage, Error> {
    let r = rows.first().ok_or_else(unavailable)?;
    Ok(Usage { run_bytes: r.get(0)?, agent_bytes: r.get(1)?, run_limit: r.get(2)?, agent_limit: r.get(3)? })
}

/// The person can inspect another run from the local desktop.
pub async fn local_usage(db: &PGlite, session: i64) -> Result<Usage, Error> {
    usage(&crate::query(db, USAGE, &[&session]).await?)
}

/// Only local settings can change limits. Lowering them preserves existing values.
pub async fn local_set_limits(db: &PGlite, run: i64, agent: i64) -> Result<(), Error> {
    if !(1..=1_073_741_824).contains(&run) || !(run..=10_737_418_240).contains(&agent) {
        return Err(Error::Protocol("invalid agent scratch limits".into()));
    }
    crate::query(db, "UPDATE agent_scratch_limits SET run_bytes=$1,agent_bytes=$2 WHERE singleton", &[&run, &agent]).await?;
    Ok(())
}

fn check_name(name: &str) -> Result<(), Error> {
    if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err(Error::Protocol("invalid scratch key".into()));
    }
    Ok(())
}

pub async fn read(db: &PGlite, session: i64, credential: &str, name: &str) -> Result<Option<String>, Error> {
    check_name(name)?;
    let owner = super::external::authorized_owner(db, session, credential).await?;
    // Restoring a backup can replace a session while a request is in flight.
    let rows = crate::query(
        db,
        "SELECT v.value FROM agent_sessions s LEFT JOIN agent_scratch v ON v.session_id=s.id AND v.name=$3 WHERE s.id=$1 AND s.owner=$2",
        &[&session, &owner, &name],
    )
    .await?;
    rows.first().ok_or_else(unavailable)?.get(0)
}

/// Replace or delete one value. All writers lock the limits row before calculating available space.
pub async fn write(db: &PGlite, session: i64, credential: &str, name: &str, value: Option<&str>) -> Result<(), Error> {
    check_name(name)?;
    if value.is_some_and(|v| v.len() > 65536) {
        return Err(Error::Protocol("scratch value exceeds 65536 bytes".into()));
    }
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    // Hold the authorized session until commit so restore cannot replace its identity mid-write.
    if tx.query("SELECT id FROM agent_sessions WHERE id=$1 AND owner=$2 FOR SHARE", &[&session, &owner]).await?.is_empty() {
        return Err(unavailable());
    }
    tx.query("SELECT singleton FROM agent_scratch_limits WHERE singleton FOR UPDATE", &[]).await?;
    let old =
        tx.query("SELECT octet_length(name)+octet_length(value) FROM agent_scratch WHERE session_id=$1 AND name=$2", &[&session, &name]).await?;
    let existing = old.first().map(|r| r.get::<i32>(0)).transpose()?.map_or(0, i64::from);
    if let Some(value) = value {
        let delta = (name.len() + value.len()) as i64 - existing;
        if delta > 0 {
            let used = usage(&tx.query(USAGE, &[&session]).await?)?;
            if used.run_bytes + delta > used.run_limit || used.agent_bytes + delta > used.agent_limit {
                tx.rollback().await?;
                return Err(Error::Protocol(QUOTA_EXCEEDED.into()));
            }
        }
        tx.query(
            "INSERT INTO agent_scratch(session_id,name,value) VALUES ($1,$2,$3) ON CONFLICT(session_id,name) DO UPDATE SET value=EXCLUDED.value",
            &[&session, &name, &value],
        )
        .await?;
    } else {
        tx.query("DELETE FROM agent_scratch WHERE session_id=$1 AND name=$2", &[&session, &name]).await?;
    }
    tx.commit().await
}
