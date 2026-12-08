//! Claiming a task and what its claimer, or its offerer, does with it after.
use super::{LEASE_SECONDS, MAX_HELD_TASKS, State, VISIBLE, count, hold, record, sweep, tell, unavailable};
use pglite::{Error, PGlite};

/// What came of a claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// This session holds it until `lease_until` (Unix seconds), unless it renews.
    Claimed { lease_until: i64 },
    /// Another session holds it.
    Taken { claimer: i64 },
    /// It is finished or withdrawn.
    Closed(State),
}

/// Whether session `$1` is among those the task `t` is offered to.
const FOR_ME: &str = "(t.for_session=$1 OR (t.for_session IS NULL AND t.for_conversation IS NULL)
    OR EXISTS (SELECT 1 FROM agent_conversation_members m WHERE m.conversation=t.for_conversation AND m.session_id=$1 AND m.active))";

/// A claim this session holds and whose lease hasn't run out; `$1` is the task, `$2` the session.
const HELD: &str = "id=$1 AND state='claimed' AND claimer=$2 AND lease_until > clock_timestamp()";

fn check_lease(seconds: i32) -> Result<(), Error> {
    if !LEASE_SECONDS.contains(&seconds) {
        return Err(Error::Protocol(format!("a lease is {} to {} seconds", LEASE_SECONDS.start(), LEASE_SECONDS.end())));
    }
    Ok(())
}

/// Claim a task offered to this session. The task's row is locked, so of two sessions claiming
/// at once exactly one gets it and the other is told who did. A claim whose lease ran out is
/// taken over, and that is recorded. Claiming one already held renews nothing: it says so. A
/// session holds at most [`MAX_HELD_TASKS`] at once.
pub async fn claim(db: &PGlite, session: i64, credential: &str, id: i64, lease_seconds: i32) -> Result<Claim, Error> {
    check_lease(lease_seconds)?;
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    // Serialize this session's claims so the held-task count can't be raced past: NO KEY UPDATE,
    // as offering takes it, so the events others add for this session don't wait on it.
    hold(&tx, session, &owner, "NO KEY UPDATE").await?;
    sweep(&tx).await?;
    let sql = format!(
        "SELECT t.state,t.claimer,coalesce(t.lease_until <= clock_timestamp(),false),floor(extract(epoch FROM t.lease_until))::bigint,{FOR_ME}
         FROM agent_tasks t WHERE t.id=$2 AND {VISIBLE} FOR UPDATE OF t"
    );
    let rows = tx.query(&sql, &[&session, &id]).await?;
    let row = rows.first().ok_or_else(unavailable)?;
    let state = State::from_code(&row.get::<String>(0)?).ok_or_else(unavailable)?;
    let (claimer, lapsed, lease, for_me) = (row.get::<Option<i64>>(1)?, row.get::<bool>(2)?, row.get::<Option<i64>>(3)?, row.get::<bool>(4)?);
    match (state, claimer) {
        (State::Claimed, Some(holder)) if !lapsed => {
            let outcome =
                if holder == session { Claim::Claimed { lease_until: lease.unwrap_or_default() } } else { Claim::Taken { claimer: holder } };
            tx.commit().await?;
            return Ok(outcome);
        }
        // The sweep skipped it while another transaction held it: its lease has run out all the same.
        (State::Claimed, holder) => {
            if let Some(holder) = holder {
                record(&tx, id, "lapsed", Some(holder)).await?;
                tell(&tx, holder, "lapsed", id).await?;
            }
        }
        (State::Offered, _) => {}
        (closed, _) => {
            tx.commit().await?;
            return Ok(Claim::Closed(closed));
        }
    }
    if !for_me {
        return Err(unavailable());
    }
    let held =
        count(&tx, "SELECT count(*) FROM agent_tasks WHERE state='claimed' AND claimer=$1 AND lease_until > clock_timestamp()", session).await?;
    if held >= MAX_HELD_TASKS {
        return Err(Error::Protocol(format!("a session holds at most {MAX_HELD_TASKS} tasks at once")));
    }
    let rows = tx
        .query(
            "UPDATE agent_tasks SET state='claimed',claimer=$2,lease_until=clock_timestamp()+$3::integer*interval '1 second'
             WHERE id=$1 RETURNING floor(extract(epoch FROM lease_until))::bigint",
            &[&id, &session, &lease_seconds],
        )
        .await?;
    let lease_until = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    record(&tx, id, "claimed", Some(session)).await?;
    tx.commit().await?;
    Ok(Claim::Claimed { lease_until })
}

/// Extend this session's claim; the lease must not have run out. Gives the new end.
pub async fn renew(db: &PGlite, session: i64, credential: &str, id: i64, lease_seconds: i32) -> Result<i64, Error> {
    check_lease(lease_seconds)?;
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    let sql = format!(
        "UPDATE agent_tasks SET lease_until=clock_timestamp()+$3::integer*interval '1 second' WHERE {HELD}
         RETURNING floor(extract(epoch FROM lease_until))::bigint"
    );
    let rows = tx.query(&sql, &[&id, &session, &lease_seconds]).await?;
    let lease_until = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    tx.commit().await?;
    Ok(lease_until)
}

/// Give a claimed task back, offered again to those it was for.
pub async fn release(db: &PGlite, session: i64, credential: &str, id: i64) -> Result<(), Error> {
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    sweep(&tx).await?;
    let sql = format!("UPDATE agent_tasks SET state='offered',claimer=NULL,lease_until=NULL WHERE {HELD} RETURNING id");
    if tx.query(&sql, &[&id, &session]).await?.is_empty() {
        return Err(unavailable());
    }
    record(&tx, id, "released", Some(session)).await?;
    tx.commit().await
}

/// Finish a claimed task as done or failed, with its result, and tell the offerer.
pub async fn finish(db: &PGlite, session: i64, credential: &str, id: i64, done: bool, result: &str) -> Result<State, Error> {
    super::check_text(result, true)?;
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    sweep(&tx).await?;
    let state = if done { State::Done } else { State::Failed };
    let sql = format!("UPDATE agent_tasks SET state=$3,result=$4,lease_until=NULL WHERE {HELD} RETURNING offerer");
    let rows = tx.query(&sql, &[&id, &session, &state.code(), &result]).await?;
    let offerer = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    record(&tx, id, state.code(), Some(session)).await?;
    if offerer != session {
        tell(&tx, offerer, state.code(), id).await?;
    }
    tx.commit().await?;
    Ok(state)
}

/// The offerer takes back a task not finished yet. Its claimer, if any, is told.
pub async fn withdraw(db: &PGlite, session: i64, credential: &str, id: i64) -> Result<(), Error> {
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    sweep(&tx).await?;
    let rows = tx
        .query(
            "UPDATE agent_tasks SET state='withdrawn',lease_until=NULL WHERE id=$1 AND offerer=$2 AND state IN ('offered','claimed') RETURNING claimer",
            &[&id, &session],
        )
        .await?;
    let claimer = rows.first().ok_or_else(unavailable)?.get::<Option<i64>>(0)?;
    record(&tx, id, "withdrawn", Some(session)).await?;
    if let Some(claimer) = claimer.filter(|c| *c != session) {
        tell(&tx, claimer, "withdrawn", id).await?;
    }
    tx.commit().await
}
