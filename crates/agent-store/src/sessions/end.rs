//! Ending an agent session: by its agent, with its credential, once the person allowed it, or by
//! the person in the window. It can't be undone. An ended session's credential works no more, so
//! it changes nothing again. All of an end is one transaction, so a crash can't leave a session
//! half ended:
//! - the tasks it held go back to the board at once, each one's history saying so (`ended`) and
//!   each one's offerer told (`task.ended.<id>`), with no lease to wait out; one that was offered
//!   to it alone is opened to anyone;
//! - the tasks it offered that no one has claimed are withdrawn (`withdrawn`, by it): no one is
//!   left to answer for them;
//! - a task offered to it alone that it hadn't claimed goes back to its offerer, offered to that
//!   session (`ended` in its history, the offerer told with `task.ended.<id>`), or to anyone if
//!   the offerer has ended too;
//! - it leaves its conversations and channels; what it posted there stays, and the person still
//!   finds those conversations on its page.
//!
//! Ending one that ended already does nothing. What it made stays: its messages, the tasks
//! others hold of its offers, its scratch values and its memories. Its scratch tables are dropped
//! 30 days after it ended, unless the person keeps them (`crate::scratch::tables`).
use pglite::{Error, PGlite, Transaction};

/// What ending a session did. Each list is in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// The tasks it held, offered again.
    pub freed: Vec<i64>,
    /// The tasks it offered that no one had claimed, withdrawn.
    pub withdrawn: Vec<i64>,
    /// The tasks offered to it alone that it hadn't claimed, back with their offerers.
    pub returned: Vec<i64>,
    /// The conversations and channels it left.
    pub left: Vec<i64>,
}

fn unavailable() -> Error {
    Error::Protocol("agent session unavailable".into())
}

/// The agent ends its own session.
pub async fn end(db: &PGlite, session: i64, credential: &str) -> Result<Ended, Error> {
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    end_as(db, session, Some(&owner)).await
}

/// The person ends a session from the window, over the private desktop channel.
pub async fn local_end(db: &PGlite, session: i64) -> Result<Ended, Error> {
    if session <= 0 {
        return Err(unavailable());
    }
    end_as(db, session, None).await
}

/// End `session`, held by `owner` when its agent asks (none: the person).
async fn end_as(db: &PGlite, session: i64, owner: Option<&str>) -> Result<Ended, Error> {
    let tx = db.transaction().await?;
    // The session's row first, as every task change takes it before the tasks': a change of its
    // own under way finishes before this, and one after finds it ended.
    let rows = tx
        .query(
            "UPDATE agent_sessions SET ended_at=clock_timestamp() WHERE id=$1 AND ($2::text IS NULL OR owner=$2) AND ended_at IS NULL RETURNING id",
            &[&session, &owner],
        )
        .await?;
    if rows.is_empty() {
        // One that ended already (its agent ended it after the person's list was read) is done:
        // the person's End then shows it ended instead of failing.
        let ended = tx
            .query("SELECT 1 FROM agent_sessions WHERE id=$1 AND ($2::text IS NULL OR owner=$2) AND ended_at IS NOT NULL", &[&session, &owner])
            .await?;
        tx.rollback().await?;
        return if ended.is_empty() { Err(unavailable()) } else { Ok(Ended::default()) };
    }
    // A claim whose lease ran out already is recorded as lapsed, as it would have been anyway.
    crate::tasks::sweep(&tx).await?;
    // Its own offers first, while those it holds are still claimed: a task it offered and holds
    // itself is freed below, as any it holds, not withdrawn.
    let withdrawn = ids(tx
        .query(
            "WITH gone AS (UPDATE agent_tasks SET state='withdrawn' WHERE offerer=$1 AND state='offered' RETURNING id)
             INSERT INTO agent_task_events(task,kind,session_id) SELECT id,'withdrawn',$1 FROM gone RETURNING task",
            &[&session],
        )
        .await?)?;
    let returned = give_back(&tx, session).await?;
    let freed = free(&tx, session).await?;
    // Its memberships stay, inactive, so what it posted keeps its sender.
    let left = ids(tx
        .query(
            "UPDATE agent_conversation_members SET active=false,left_on_end=true WHERE session_id=$1 AND active RETURNING conversation",
            &[&session],
        )
        .await?)?;
    tx.query("INSERT INTO agent_events(session_id,kind) VALUES ($1,'session.ended')", &[&session]).await?;
    tx.commit().await?;
    Ok(Ended { freed, withdrawn, returned, left })
}

/// Tasks offered to `session` alone that it hadn't claimed go back to their offerers: offered to
/// that session, which is told, or to anyone when it has ended too.
async fn give_back(tx: &Transaction<'_>, session: i64) -> Result<Vec<i64>, Error> {
    ids(tx
        .query(
            "WITH back AS (UPDATE agent_tasks t SET for_session=CASE WHEN o.ended_at IS NULL THEN t.offerer END FROM agent_sessions o
                 WHERE o.id=t.offerer AND t.for_session=$1 AND t.state='offered' RETURNING t.id,t.for_session),
             told AS (INSERT INTO agent_events(session_id,kind) SELECT for_session,'task.ended.'||id FROM back WHERE for_session IS NOT NULL)
             INSERT INTO agent_task_events(task,kind,session_id) SELECT id,'ended',$1 FROM back RETURNING task",
            &[&session],
        )
        .await?)
}

/// The tasks `session` held go back to the board, each offerer told. A freed task offered to it
/// alone is opened to anyone: no one else could claim it. Its history's `ended` says why.
async fn free(tx: &Transaction<'_>, session: i64) -> Result<Vec<i64>, Error> {
    ids(tx
        .query(
            "WITH freed AS (UPDATE agent_tasks SET state='offered',claimer=NULL,lease_until=NULL,for_session=NULLIF(for_session,$1) WHERE state='claimed' AND claimer=$1 RETURNING id,offerer),
             told AS (INSERT INTO agent_events(session_id,kind) SELECT offerer,'task.ended.'||id FROM freed WHERE offerer<>$1)
             INSERT INTO agent_task_events(task,kind,session_id) SELECT id,'ended',$1 FROM freed RETURNING task",
            &[&session],
        )
        .await?)
}

/// The first column of each row, in order.
fn ids(rows: Vec<pglite::Row>) -> Result<Vec<i64>, Error> {
    let mut ids = rows.iter().map(|row| row.get::<i64>(0)).collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    Ok(ids)
}
