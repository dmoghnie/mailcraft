//! The task board. A session offers a task, for any session, a conversation's members or one
//! session; another claims it under a lease it renews, and finishes it as done or failed, which
//! tells the offerer. Advice is a reply on the task, its author kept. A claimer that stops renewing
//! frees the task when its lease runs out, and one whose session ends frees it at once
//! (`crate::sessions`); either is recorded in the task's history.
//!
//! Claiming gives the claimer the task alone: not the conversation it came from, nor the
//! offerer's scratch, memories or events. Every change an agent makes still asks the person, but
//! for keeping or giving back a claim the person already allowed.
use pglite::{Error, PGlite, Row, Transaction};

mod claims;
pub mod local;

pub use claims::{Claim, claim, finish, release, renew, withdraw};

/// The most tasks one session has open (offered or claimed by someone) at once.
pub const MAX_OPEN_TASKS: i64 = 32;
/// The most tasks one session holds (claimed, and not yet finished or given back) at once.
pub const MAX_HELD_TASKS: i64 = 8;
/// How deep tasks spawning tasks go: a task with no parent is at depth 0.
pub const MAX_TASK_DEPTH: i32 = 4;
/// The most replies one task takes, as the mailboxes bound a reply chain at 16.
pub const MAX_TASK_REPLIES: i64 = 16;
/// The longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 200;
/// The largest body, result or reply, in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 16_384;
/// The shortest and longest lease a claim takes or renews, in seconds.
pub const LEASE_SECONDS: std::ops::RangeInclusive<i32> = 5..=3600;
/// The lease when the claimer names none.
pub const DEFAULT_LEASE_SECONDS: i32 = 300;
/// The most entries of a task's history one read gives, the newest.
const HISTORY_SHOWN: i64 = 50;

/// Where a task is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Offered,
    Claimed,
    Done,
    Failed,
    Withdrawn,
}

impl State {
    pub const ALL: [State; 5] = [State::Offered, State::Claimed, State::Done, State::Failed, State::Withdrawn];

    /// The word the database and the control channel use.
    pub fn code(self) -> &'static str {
        match self {
            State::Offered => "offered",
            State::Claimed => "claimed",
            State::Done => "done",
            State::Failed => "failed",
            State::Withdrawn => "withdrawn",
        }
    }

    pub fn from_code(code: &str) -> Option<State> {
        State::ALL.into_iter().find(|state| state.code() == code)
    }
}

/// Who a task is offered to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// Any of the person's sessions.
    Anyone,
    /// The active members of a conversation.
    Conversation(i64),
    /// One session.
    Session(i64),
}

/// A task as its offerer writes it.
#[derive(Clone, Copy, Debug)]
pub struct Offer<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub for_whom: For,
    /// The conversation it came from; the offerer must be a member.
    pub origin: Option<i64>,
    /// The task it was spawned from; the offerer must have offered or claimed it.
    pub parent: Option<i64>,
}

/// A task as a session sees it. Times are Unix seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: i64,
    pub offerer: i64,
    pub title: String,
    pub body: String,
    pub for_whom: For,
    pub origin: Option<i64>,
    pub parent: Option<i64>,
    pub depth: i32,
    pub state: State,
    pub claimer: Option<i64>,
    pub lease_until: Option<i64>,
    /// Given only to the offerer and the claimer.
    pub result: Option<String>,
    pub offered_at: i64,
}

/// Advice on a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub id: i64,
    pub author: i64,
    pub body: String,
    pub at: i64,
}

/// An entry of a task's history: what happened, and which session did it (none: the person).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happening {
    pub kind: String,
    pub session: Option<i64>,
    pub at: i64,
}

/// One task with its replies and history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub task: Task,
    pub replies: Vec<Reply>,
    pub history: Vec<Happening>,
}

pub(crate) fn unavailable() -> Error {
    Error::Protocol("task unavailable".into())
}

/// Whether session `$1` may see the task `t`: it offered it, holds or held its claim, or it is
/// offered to it, to anyone, or to a conversation it is an active member of.
const VISIBLE: &str = "(t.offerer=$1 OR t.claimer=$1 OR t.for_session=$1 OR (t.for_session IS NULL AND t.for_conversation IS NULL)
    OR EXISTS (SELECT 1 FROM agent_conversation_members m WHERE m.conversation=t.for_conversation AND m.session_id=$1 AND m.active))";

/// The columns [`task`] reads, with `result` as the expression giving the result.
fn select(result: &str) -> String {
    format!(
        "SELECT t.id,t.offerer,t.title,t.body,t.for_session,t.for_conversation,t.origin,t.parent,t.depth,t.state,t.claimer,
         floor(extract(epoch FROM t.lease_until))::bigint,{result},floor(extract(epoch FROM t.offered_at))::bigint FROM agent_tasks t"
    )
}

fn task(row: &Row) -> Result<Task, Error> {
    let for_whom = match (row.get::<Option<i64>>(4)?, row.get::<Option<i64>>(5)?) {
        (Some(session), _) => For::Session(session),
        (None, Some(conversation)) => For::Conversation(conversation),
        (None, None) => For::Anyone,
    };
    Ok(Task {
        id: row.get(0)?,
        offerer: row.get(1)?,
        title: row.get(2)?,
        body: row.get(3)?,
        for_whom,
        origin: row.get(6)?,
        parent: row.get(7)?,
        depth: row.get(8)?,
        state: State::from_code(&row.get::<String>(9)?).ok_or_else(unavailable)?,
        claimer: row.get(10)?,
        lease_until: row.get(11)?,
        result: row.get(12)?,
        offered_at: row.get(13)?,
    })
}

/// Hold the authorized session until commit, so a restore can't swap it mid-change.
async fn hold(tx: &Transaction<'_>, session: i64, owner: &str, lock: &str) -> Result<(), Error> {
    let sql = format!("SELECT id FROM agent_sessions WHERE id=$1 AND owner=$2 AND ended_at IS NULL FOR {lock}");
    if tx.query(&sql, &[&session, &owner]).await?.is_empty() {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    Ok(())
}

/// Free every claim whose lease has run out, recording it in the task's history and telling the
/// claimer. Run at the start of each task transaction, so a lapsed claim is never acted on.
pub(crate) async fn sweep(tx: &Transaction<'_>) -> Result<(), Error> {
    tx.query(
        "WITH lapsed AS (SELECT id,claimer FROM agent_tasks WHERE state='claimed' AND lease_until <= clock_timestamp() FOR UPDATE SKIP LOCKED),
         freed AS (UPDATE agent_tasks t SET state='offered',claimer=NULL,lease_until=NULL FROM lapsed WHERE t.id=lapsed.id),
         told AS (INSERT INTO agent_events(session_id,kind) SELECT claimer,'task.lapsed.'||id FROM lapsed)
         INSERT INTO agent_task_events(task,kind,session_id) SELECT id,'lapsed',claimer FROM lapsed",
        &[],
    )
    .await?;
    Ok(())
}

/// Add to a task's history; `session` none is the person.
pub(crate) async fn record(tx: &Transaction<'_>, task: i64, kind: &str, session: Option<i64>) -> Result<(), Error> {
    tx.query("INSERT INTO agent_task_events(task,kind,session_id) VALUES ($1,$2,$3)", &[&task, &kind, &session]).await?;
    Ok(())
}

/// Tell a session something happened to a task, as an event it reads (`task.done.7`). The event
/// also wakes the window.
pub(crate) async fn tell(tx: &Transaction<'_>, session: i64, what: &str, task: i64) -> Result<(), Error> {
    tx.query("INSERT INTO agent_events(session_id,kind) VALUES ($1,$2)", &[&session, &format!("task.{what}.{task}")]).await?;
    Ok(())
}

fn check_text(text: &str, empty: bool) -> Result<(), Error> {
    if (!empty && text.is_empty()) || text.len() > MAX_TEXT_BYTES {
        return Err(Error::Protocol(format!("expected up to {MAX_TEXT_BYTES} bytes of text")));
    }
    Ok(())
}

fn check_offer(session: i64, offer: &Offer<'_>) -> Result<(), Error> {
    let title = offer.title.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS || title.chars().any(char::is_control) {
        return Err(Error::Protocol(format!("a task's title has 1 to {MAX_TITLE_CHARS} characters")));
    }
    check_text(offer.body, true)?;
    let ids = [
        offer.origin,
        offer.parent,
        match offer.for_whom {
            For::Anyone => None,
            For::Conversation(id) | For::Session(id) => Some(id),
        },
    ];
    if ids.into_iter().flatten().any(|id| id <= 0) || offer.for_whom == For::Session(session) {
        return Err(Error::Protocol("invalid task target".into()));
    }
    Ok(())
}

async fn count(tx: &Transaction<'_>, sql: &str, id: i64) -> Result<i64, Error> {
    tx.query(sql, &[&id]).await?.first().ok_or_else(unavailable)?.get(0)
}

async fn active_member(tx: &Transaction<'_>, conversation: i64, session: i64) -> Result<bool, Error> {
    let rows =
        tx.query("SELECT 1 FROM agent_conversation_members WHERE conversation=$1 AND session_id=$2 AND active", &[&conversation, &session]).await?;
    Ok(!rows.is_empty())
}

/// Offer a task. Bounded by [`MAX_OPEN_TASKS`] per session and [`MAX_TASK_DEPTH`].
pub async fn offer(db: &PGlite, session: i64, credential: &str, offer: &Offer<'_>) -> Result<i64, Error> {
    check_offer(session, offer)?;
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    // Serialize this session's offers so the open-task count can't be raced past. NO KEY UPDATE,
    // not UPDATE: events other transactions add for this session take a key-share lock on its row,
    // and two sessions offering each other a task at once must not wait on each other.
    hold(&tx, session, &owner, "NO KEY UPDATE").await?;
    sweep(&tx).await?;
    let open = count(&tx, "SELECT count(*) FROM agent_tasks WHERE offerer=$1 AND state IN ('offered','claimed')", session).await?;
    if open >= MAX_OPEN_TASKS {
        return Err(Error::Protocol(format!("a session has at most {MAX_OPEN_TASKS} open tasks")));
    }
    let (for_session, for_conversation) = match offer.for_whom {
        For::Anyone => (None, None),
        For::Session(id) => (Some(id), None),
        For::Conversation(id) => (None, Some(id)),
    };
    // Never to one that ended: only it could claim the task, and its credential works no more.
    // No lock on its row: two sessions offering each other a task at once would wait on each other.
    if let Some(target) = for_session
        && tx.query("SELECT 1 FROM agent_sessions WHERE id=$1 AND ended_at IS NULL", &[&target]).await?.is_empty()
    {
        return Err(Error::Protocol("agent session unavailable".into()));
    }
    for conversation in [for_conversation, offer.origin].into_iter().flatten() {
        if !active_member(&tx, conversation, session).await? {
            return Err(Error::Protocol("conversation unavailable".into()));
        }
    }
    let depth = match offer.parent {
        None => 0,
        Some(parent) => {
            let rows = tx
                .query(
                    "SELECT depth FROM agent_tasks WHERE id=$1 AND state IN ('offered','claimed') AND (offerer=$2 OR claimer=$2) FOR SHARE",
                    &[&parent, &session],
                )
                .await?;
            let depth = rows.first().ok_or_else(unavailable)?.get::<i32>(0)?.saturating_add(1);
            if depth > MAX_TASK_DEPTH {
                return Err(Error::Protocol(format!("tasks spawn tasks at most {MAX_TASK_DEPTH} deep")));
            }
            depth
        }
    };
    let rows = tx
        .query(
            "INSERT INTO agent_tasks(offerer,title,body,for_session,for_conversation,origin,parent,depth) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
            &[&session, &offer.title.trim(), &offer.body, &for_session, &for_conversation, &offer.origin, &offer.parent, &depth],
        )
        .await?;
    let id = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    record(&tx, id, "offered", Some(session)).await?;
    if let Some(target) = for_session {
        tell(&tx, target, "offered", id).await?;
    }
    if let Some(conversation) = for_conversation {
        tx.query(
            "INSERT INTO agent_events(session_id,kind) SELECT session_id,$2 FROM agent_conversation_members
             WHERE conversation=$1 AND active AND session_id<>$3",
            &[&conversation, &format!("task.offered.{id}"), &session],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// The tasks this session may see, newest first; `state` narrows them.
pub async fn list(db: &PGlite, session: i64, credential: &str, state: Option<State>, before: Option<i64>, limit: u8) -> Result<Vec<Task>, Error> {
    if !(1..=50).contains(&limit) || before.is_some_and(|id| id <= 0) {
        return Err(Error::Protocol("invalid task page".into()));
    }
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    sweep(&tx).await?;
    let sql = format!(
        "{} WHERE {VISIBLE} AND ($2::text IS NULL OR t.state=$2) AND ($3::bigint IS NULL OR t.id<$3) ORDER BY t.id DESC LIMIT $4",
        select("CASE WHEN t.offerer=$1 OR t.claimer=$1 THEN t.result END")
    );
    let rows = tx.query(&sql, &[&session, &state.map(State::code), &before, &i64::from(limit)]).await?;
    let tasks = rows.iter().map(task).collect::<Result<Vec<_>, _>>()?;
    tx.commit().await?;
    Ok(tasks)
}

/// One task this session may see, with its replies and its newest history.
pub async fn read(db: &PGlite, session: i64, credential: &str, id: i64) -> Result<Detail, Error> {
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    sweep(&tx).await?;
    let sql = format!("{} WHERE t.id=$2 AND {VISIBLE}", select("CASE WHEN t.offerer=$1 OR t.claimer=$1 THEN t.result END"));
    let rows = tx.query(&sql, &[&session, &id]).await?;
    let task = task(rows.first().ok_or_else(unavailable)?)?;
    let detail = read_rest(&tx, task).await?;
    tx.commit().await?;
    Ok(detail)
}

/// A task's replies and its newest history, in the order they happened.
pub(crate) async fn read_rest(tx: &Transaction<'_>, task: Task) -> Result<Detail, Error> {
    let rows = tx
        .query(
            "SELECT id,author,body,floor(extract(epoch FROM created_at))::bigint FROM agent_task_replies WHERE task=$1 ORDER BY id LIMIT $2",
            &[&task.id, &MAX_TASK_REPLIES],
        )
        .await?;
    let replies =
        rows.iter().map(|r| Ok(Reply { id: r.get(0)?, author: r.get(1)?, body: r.get(2)?, at: r.get(3)? })).collect::<Result<_, Error>>()?;
    let rows = tx
        .query(
            "SELECT kind,session_id,floor(extract(epoch FROM created_at))::bigint FROM agent_task_events WHERE task=$1 ORDER BY id DESC LIMIT $2",
            &[&task.id, &HISTORY_SHOWN],
        )
        .await?;
    let mut history = rows.iter().map(|r| Ok(Happening { kind: r.get(0)?, session: r.get(1)?, at: r.get(2)? })).collect::<Result<Vec<_>, Error>>()?;
    history.reverse();
    Ok(Detail { task, replies, history })
}

/// Reply on a task this session may see: advice asked or given. Bounded by [`MAX_TASK_REPLIES`].
/// Its offerer and claimer, other than the author, are told.
pub async fn reply(db: &PGlite, session: i64, credential: &str, id: i64, body: &str) -> Result<i64, Error> {
    check_text(body, false)?;
    let owner = super::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    hold(&tx, session, &owner, "SHARE").await?;
    sweep(&tx).await?;
    // The task's row is locked so replies are counted one writer at a time.
    let sql = format!("SELECT t.offerer,t.claimer FROM agent_tasks t WHERE t.id=$2 AND {VISIBLE} FOR UPDATE OF t");
    let rows = tx.query(&sql, &[&session, &id]).await?;
    let row = rows.first().ok_or_else(unavailable)?;
    let (offerer, claimer) = (row.get::<i64>(0)?, row.get::<Option<i64>>(1)?);
    if count(&tx, "SELECT count(*) FROM agent_task_replies WHERE task=$1", id).await? >= MAX_TASK_REPLIES {
        return Err(Error::Protocol(format!("a task takes at most {MAX_TASK_REPLIES} replies")));
    }
    let rows = tx.query("INSERT INTO agent_task_replies(task,author,body) VALUES ($1,$2,$3) RETURNING id", &[&id, &session, &body]).await?;
    let reply = rows.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    for told in [Some(offerer), claimer.filter(|c| *c != offerer)].into_iter().flatten().filter(|s| *s != session) {
        tell(&tx, told, "reply", id).await?;
    }
    tx.commit().await?;
    Ok(reply)
}

#[cfg(test)]
mod tests;
