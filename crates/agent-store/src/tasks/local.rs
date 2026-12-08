//! The person's view of the task board, from the window over the private desktop channel: every
//! task by state, and their own withdraw and reassign. These are the person's actions, so no
//! approval is asked; agents can't reach them.
use super::{For, State, record, sweep, tell, unavailable};
use pglite::{Error, PGlite};

/// A task as the board lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardRow {
    pub id: i64,
    pub title: String,
    pub state: State,
    pub offerer: i64,
    /// The offerer's agent name.
    pub agent: String,
    pub for_whom: For,
    pub claimer: Option<i64>,
    pub result: Option<String>,
}

/// The tasks in `state`, newest first.
pub async fn local_page(db: &PGlite, state: State, before: Option<i64>, limit: u8) -> Result<Vec<BoardRow>, Error> {
    if !(1..=50).contains(&limit) || before.is_some_and(|id| id <= 0) {
        return Err(Error::Protocol("invalid task page".into()));
    }
    let tx = db.transaction().await?;
    sweep(&tx).await?;
    let rows = tx
        .query(
            "SELECT t.id,t.title,t.offerer,s.agent_name,t.for_session,t.for_conversation,t.claimer,t.result
             FROM agent_tasks t JOIN agent_sessions s ON s.id=t.offerer
             WHERE t.state=$1 AND ($2::bigint IS NULL OR t.id<$2) ORDER BY t.id DESC LIMIT $3",
            &[&state.code(), &before, &i64::from(limit)],
        )
        .await?;
    let page = rows
        .iter()
        .map(|r| {
            let for_whom = match (r.get::<Option<i64>>(4)?, r.get::<Option<i64>>(5)?) {
                (Some(session), _) => For::Session(session),
                (None, Some(conversation)) => For::Conversation(conversation),
                (None, None) => For::Anyone,
            };
            Ok(BoardRow {
                id: r.get(0)?,
                title: r.get(1)?,
                state,
                offerer: r.get(2)?,
                agent: r.get(3)?,
                for_whom,
                claimer: r.get(6)?,
                result: r.get(7)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    tx.commit().await?;
    Ok(page)
}

/// Withdraw a task not finished yet. Its offerer and claimer are told.
pub async fn local_withdraw(db: &PGlite, id: i64) -> Result<(), Error> {
    let tx = db.transaction().await?;
    sweep(&tx).await?;
    let rows = tx
        .query(
            "UPDATE agent_tasks SET state='withdrawn',lease_until=NULL WHERE id=$1 AND state IN ('offered','claimed') RETURNING offerer,claimer",
            &[&id],
        )
        .await?;
    let row = rows.first().ok_or_else(unavailable)?;
    let (offerer, claimer) = (row.get::<i64>(0)?, row.get::<Option<i64>>(1)?);
    record(&tx, id, "withdrawn", None).await?;
    for told in [Some(offerer), claimer.filter(|c| *c != offerer)].into_iter().flatten() {
        tell(&tx, told, "withdrawn", id).await?;
    }
    tx.commit().await
}

/// Offer a task not finished yet to one session instead, taking it from its claimer, who is told.
/// The session must claim it as any other would.
pub async fn local_reassign(db: &PGlite, id: i64, session: i64) -> Result<(), Error> {
    if session <= 0 {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    let tx = db.transaction().await?;
    sweep(&tx).await?;
    if tx.query("SELECT 1 FROM agent_sessions WHERE id=$1", &[&session]).await?.is_empty() {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    // Read the claimer before the change: the update clears it.
    let rows = tx.query("SELECT claimer FROM agent_tasks WHERE id=$1 AND state IN ('offered','claimed') FOR UPDATE", &[&id]).await?;
    let claimer = rows.first().ok_or_else(unavailable)?.get::<Option<i64>>(0)?;
    tx.query(
        "UPDATE agent_tasks SET state='offered',for_session=$2,for_conversation=NULL,claimer=NULL,lease_until=NULL WHERE id=$1",
        &[&id, &session],
    )
    .await?;
    record(&tx, id, "reassigned", None).await?;
    if let Some(claimer) = claimer.filter(|c| *c != session) {
        tell(&tx, claimer, "reassigned", id).await?;
    }
    tell(&tx, session, "offered", id).await?;
    tx.commit().await
}
