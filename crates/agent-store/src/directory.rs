//! Authorized run directories for the local operator and external agents.
use pglite::{Error, PGlite};

/// A row contains display metadata only. Times are Unix seconds.
#[derive(Debug, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: i64,
    pub agent: String,
    pub run: String,
    pub started: i64,
    pub last_event: i64,
    /// When the session ended, if it did.
    pub ended: Option<i64>,
}

/// Local desktop access to its own database. External clients require a separate authorization scope.
pub async fn local_page(db: &PGlite, search: &str, before: Option<i64>, limit: u8) -> Result<Vec<SessionSummary>, Error> {
    page(db, search, before, limit, None).await
}

/// Discover only runs for which the caller already holds a bearer credential, and that haven't
/// ended. Names and group membership do not grant access to a run's metadata or events.
pub async fn external_page(db: &PGlite, credentials: &[&str], search: &str, before: Option<i64>, limit: u8) -> Result<Vec<SessionSummary>, Error> {
    if !(1..=64).contains(&credentials.len()) || credentials.iter().any(|c| !super::external::valid_credential(c)) {
        return Err(Error::Protocol("invalid session directory credentials".into()));
    }
    let owners: Vec<String> = credentials.iter().map(|c| super::external::digest(c)).collect();
    page(db, search, before, limit, Some(&owners)).await
}

async fn page(db: &PGlite, search: &str, before: Option<i64>, limit: u8, owners: Option<&[String]>) -> Result<Vec<SessionSummary>, Error> {
    if !(1..=50).contains(&limit) || search.chars().count() > 160 || before.is_some_and(|id| id <= 0) {
        return Err(Error::Protocol("invalid session directory page".into()));
    }
    let rows = crate::query(
        db,
        "SELECT s.id,s.agent_name,s.run_name,floor(extract(epoch FROM s.started_at))::bigint,
                floor(extract(epoch FROM coalesce((SELECT max(e.created_at) FROM agent_events e WHERE e.session_id=s.id),s.started_at)))::bigint,
                floor(extract(epoch FROM s.ended_at))::bigint
         FROM agent_sessions s WHERE ($4::text[] IS NULL OR (s.owner=ANY($4) AND s.ended_at IS NULL)) AND ($1::bigint IS NULL OR s.id<$1)
         AND ($2='' OR s.id::text=$2 OR strpos(lower(s.agent_name),lower($2))>0 OR strpos(lower(s.run_name),lower($2))>0)
         ORDER BY s.id DESC LIMIT $3",
        &[&before, &search.trim(), &i64::from(limit), &owners],
    )
    .await?;
    rows.iter().map(summary).collect()
}

/// A page of the sessions still at work, newest first: the `live` newest that haven't ended
/// (those numbered under `before`, when it's given), and on the first page (no `before`) the
/// newest `ended` that have. The assistant's Agents view reads page after page until one holds
/// no session at work, so a session still at work is listed however many newer ones began and
/// ended; a page of the newest sessions alone left it out.
pub async fn local_agents(db: &PGlite, before: Option<i64>, live: u8, ended: u8) -> Result<Vec<SessionSummary>, Error> {
    if !(1..=50).contains(&live) || ended > 50 || before.is_some_and(|id| id <= 0) {
        return Err(Error::Protocol("invalid session directory page".into()));
    }
    let ended = if before.is_some() { 0 } else { i64::from(ended) };
    let rows = crate::query(
        db,
        "SELECT s.id,s.agent_name,s.run_name,floor(extract(epoch FROM s.started_at))::bigint,
                floor(extract(epoch FROM coalesce((SELECT max(e.created_at) FROM agent_events e WHERE e.session_id=s.id),s.started_at)))::bigint,
                floor(extract(epoch FROM s.ended_at))::bigint
         FROM agent_sessions s WHERE s.id IN (
             (SELECT id FROM agent_sessions WHERE ended_at IS NULL AND ($1::bigint IS NULL OR id<$1) ORDER BY id DESC LIMIT $2)
             UNION ALL (SELECT id FROM agent_sessions WHERE ended_at IS NOT NULL ORDER BY id DESC LIMIT $3))
         ORDER BY s.id DESC",
        &[&before, &i64::from(live), &ended],
    )
    .await?;
    rows.iter().map(summary).collect()
}

/// A session's row, as both lists read it.
fn summary(row: &pglite::Row) -> Result<SessionSummary, Error> {
    Ok(SessionSummary { id: row.get(0)?, agent: row.get(1)?, run: row.get(2)?, started: row.get(3)?, last_event: row.get(4)?, ended: row.get(5)? })
}

/// A committed event from the run opened in the local directory.
#[derive(Debug, PartialEq, Eq)]
pub struct SessionEvent {
    pub id: i64,
    pub kind: String,
    pub at: i64,
}

/// Show the newest events first. The last displayed ID opens the next page of older events.
pub async fn local_events(db: &PGlite, session: i64, before: Option<i64>, limit: u8) -> Result<Vec<SessionEvent>, Error> {
    if session <= 0 || !(1..=50).contains(&limit) || before.is_some_and(|id| id <= 0) {
        return Err(Error::Protocol("invalid session event page".into()));
    }
    let rows = crate::query(
        db,
        "SELECT id,kind,floor(extract(epoch FROM created_at))::bigint FROM agent_events
         WHERE session_id=$1 AND ($2::bigint IS NULL OR id<$2) ORDER BY id DESC LIMIT $3",
        &[&session, &before, &i64::from(limit)],
    )
    .await?;
    rows.iter().map(|row| Ok(SessionEvent { id: row.get(0)?, kind: row.get(1)?, at: row.get(2)? })).collect()
}

/// Conversations of an active participant, with a channel's name, and those a session left as
/// it ended. The operator uses these from the local directory.
pub async fn local_conversations(db: &PGlite, session: i64, before: Option<i64>, limit: u8) -> Result<Vec<(i64, bool, Option<String>)>, Error> {
    check_mailbox_page(session, before, limit)?;
    let rows = crate::query(
        db,
        "SELECT c.id,c.is_group,ch.name FROM agent_conversation_members m JOIN agent_conversations c ON c.id=m.conversation
         LEFT JOIN agent_channels ch ON ch.conversation=c.id WHERE (m.active OR m.left_on_end) AND m.session_id=$1 AND ($2::bigint IS NULL OR c.id<$2) ORDER BY c.id DESC LIMIT $3",
        &[&session, &before, &i64::from(limit)],
    )
    .await?;
    rows.iter().map(|r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).collect()
}

/// The channels a session is subscribed to, by conversation and name, newest first: the
/// assistant's Agents view reads every page of them (fork issue 143), where the conversations'
/// newest page left out a channel behind newer direct conversations.
pub async fn local_channels(db: &PGlite, session: i64, before: Option<i64>, limit: u8) -> Result<Vec<(i64, String)>, Error> {
    check_mailbox_page(session, before, limit)?;
    let rows = crate::query(
        db,
        "SELECT ch.conversation,ch.name FROM agent_conversation_members m JOIN agent_channels ch ON ch.conversation=m.conversation
         WHERE m.active AND m.session_id=$1 AND ($2::bigint IS NULL OR ch.conversation<$2) ORDER BY ch.conversation DESC LIMIT $3",
        &[&session, &before, &i64::from(limit)],
    )
    .await?;
    rows.iter().map(|r| Ok((r.get(0)?, r.get(1)?))).collect()
}

pub struct TranscriptMessage {
    pub id: i64,
    pub sender: i64,
    pub agent: String,
    pub body: String,
    pub reply_to: Option<i64>,
}

/// Recheck membership in the same query that reads the page, including on refresh. A session
/// that left the conversation as it ended still shows it.
pub async fn local_transcript(db: &PGlite, session: i64, conversation: i64, before: Option<i64>, limit: u8) -> Result<Vec<TranscriptMessage>, Error> {
    check_mailbox_page(session, before, limit)?;
    if conversation < 1 {
        return Err(Error::Protocol("invalid conversation".into()));
    }
    let rows = crate::query(
        db,
        "SELECT m.id,m.sender,s.agent_name,m.body,m.reply_to FROM agent_messages m
         JOIN agent_sessions s ON s.id=m.sender
         JOIN agent_conversation_members member ON member.conversation=m.conversation AND (member.active OR member.left_on_end) AND member.session_id=$1
         WHERE m.conversation=$2 AND ($3::bigint IS NULL OR m.id<$3) ORDER BY m.id DESC LIMIT $4",
        &[&session, &conversation, &before, &i64::from(limit)],
    )
    .await?;
    rows.iter().map(|r| Ok(TranscriptMessage { id: r.get(0)?, sender: r.get(1)?, agent: r.get(2)?, body: r.get(3)?, reply_to: r.get(4)? })).collect()
}

fn check_mailbox_page(session: i64, before: Option<i64>, limit: u8) -> Result<(), Error> {
    if session <= 0 || !(1..=50).contains(&limit) || before.is_some_and(|id| id <= 0) {
        return Err(Error::Protocol("invalid conversation page".into()));
    }
    Ok(())
}
