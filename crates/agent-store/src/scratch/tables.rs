//! Scratch tables: each session's own PostgreSQL schema, where its statements create, change,
//! query and drop tables.
//!
//! What keeps a session inside its schema is PostgreSQL's own privilege system, not reading the
//! statement: every statement runs on a connection logged in as the session's role, which may
//! use and create in its schema (the store owns the schema itself, so the role can neither drop
//! it nor grant it), owns nothing outside it and was granted nothing else (`harden.sql` takes
//! away what the default privileges give every role). That connection never had more privileges, so
//! `RESET ROLE`, `SET ROLE` and `SET SESSION AUTHORIZATION` have nothing to go back to. The
//! extended protocol takes one statement per call; the command tag the server reports, and the
//! transaction state it reports after it, are what is checked of it.
//!
//! Only the desktop's multi-process store has the socket a role logs in on: the phones' and
//! Windows' single-process stores have no scratch tables.
use super::{Usage, local_usage};
use pglite::PGlite;
use std::time::{Duration, Instant};

mod access;
mod expiry;
mod wire;

pub use access::{Grantee, local_drop, share, unshare};
pub(crate) use access::{forget_all, role};
pub use expiry::{Expiry, KEPT_DAYS, drop_expired, local_expiry, local_keep};
use wire::{Bounds, Connection, Failure};

/// The longest a statement may run, the most rows and bytes of text an answer may carry.
pub const TIME_LIMIT: Duration = Duration::from_secs(10);
pub const ROW_LIMIT: usize = 500;
pub const BYTE_LIMIT: usize = 512 * 1024;
/// The longest statement taken.
pub const STATEMENT_BYTES: usize = 100_000;
/// After its time limit, how long a statement is given to stop before its connection is ended.
const GRACE: Duration = Duration::from_secs(2);
/// How long logging in may take.
const LOGIN_WAIT: Duration = Duration::from_secs(5);
/// What a server message is cut to.
const MESSAGE_CHARS: usize = 2000;

/// The limits one call runs under; [`Limits::default`] are the most a call may ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub time: Duration,
    pub rows: usize,
    pub bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { time: TIME_LIMIT, rows: ROW_LIMIT, bytes: BYTE_LIMIT }
    }
}

/// Why a statement was refused or stopped. Each says which limit or rule, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The arguments were wrong.
    Invalid(&'static str),
    /// The session or its credential isn't valid.
    Session,
    /// This store has no scratch tables, or couldn't be reached.
    Unavailable,
    Time(Duration),
    Rows(usize),
    Bytes(usize),
    /// The change would pass the run's quota, or the agent's: the limit, in bytes.
    RunQuota(i64),
    AgentQuota(i64),
    /// PostgreSQL refused it: its message.
    Statement(String),
    Copy,
    /// It ended or began a transaction: each call is one of its own.
    Transaction,
    /// LISTEN, NOTIFY or LOAD.
    Signal,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(what) => f.write_str(what),
            Self::Session => f.write_str("The session or its credential isn't valid."),
            Self::Unavailable => f.write_str("Scratch tables are unavailable: they need MailCraft's agents' store on macOS or Linux."),
            Self::Time(limit) => {
                write!(f, "The statement ran past the time limit of {} ms and was stopped: nothing it changed was kept.", limit.as_millis())
            }
            Self::Rows(limit) => write!(f, "The answer has more than {limit} rows, the row limit: add a LIMIT or narrow the query."),
            Self::Bytes(limit) => {
                write!(f, "The answer is larger than {limit} bytes, the result size limit: select fewer rows or smaller columns.")
            }
            Self::RunQuota(limit) => write!(
                f,
                "The change would put this run over its scratch quota of {limit} bytes (its tables and working data together): nothing was kept. Drop or empty tables, or ask the person to raise the limit."
            ),
            Self::AgentQuota(limit) => write!(
                f,
                "The change would put this agent's runs over their scratch quota of {limit} bytes (their tables and working data together): nothing was kept. Drop or empty tables, or ask the person to raise the limit."
            ),
            Self::Statement(message) => write!(f, "PostgreSQL refused the statement: {message}"),
            Self::Copy => f.write_str("COPY isn't available to agents: read with SELECT and write with INSERT."),
            Self::Transaction => f.write_str(
                "Each call runs in a transaction of its own: BEGIN, COMMIT, ROLLBACK and the like aren't available, and nothing was kept.",
            ),
            Self::Signal => f.write_str("LISTEN, NOTIFY and LOAD aren't available to agents: nothing was kept."),
        }
    }
}

impl std::error::Error for Refusal {}

/// A statement's answer: its columns, its rows as text (`None` for NULL), and the server's
/// command tag (`SELECT 2`, `INSERT 0 1`, `CREATE TABLE`…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub command: String,
}

/// Run a statement that only reads, in a read-only transaction. Not asked about.
pub async fn query(db: &PGlite, session: i64, credential: &str, sql: &str, limits: Limits) -> Result<Answer, Refusal> {
    run(db, session, credential, sql, limits, false).await
}

/// Run a statement that may change the session's tables; it is kept only within the quotas.
pub async fn execute(db: &PGlite, session: i64, credential: &str, sql: &str, limits: Limits) -> Result<Answer, Refusal> {
    run(db, session, credential, sql, limits, true).await
}

/// What the quotas leave a run: its working data and its peers' use, apart from its tables.
struct Room {
    tables: i64,
    run_rest: i64,
    agent_rest: i64,
    usage: Usage,
}

async fn room(db: &PGlite, session: i64) -> Result<Room, Refusal> {
    let usage = local_usage(db, session).await.map_err(|_| Refusal::Session)?;
    let tables = access::schema_bytes(db, session).await.map_err(|_| Refusal::Unavailable)?;
    Ok(Room { tables, run_rest: usage.run_bytes.saturating_sub(tables), agent_rest: usage.agent_bytes.saturating_sub(tables), usage })
}

async fn run(db: &PGlite, session: i64, credential: &str, sql: &str, limits: Limits, write: bool) -> Result<Answer, Refusal> {
    if sql.trim().is_empty() || sql.len() > STATEMENT_BYTES || sql.contains('\0') {
        return Err(Refusal::Invalid("The statement must be 1 to 100000 bytes of text."));
    }
    let most = Limits::default();
    if limits.time.is_zero() || limits.time > most.time {
        return Err(Refusal::Invalid("The time limit must be between 1 and 10000 ms."));
    }
    if limits.rows > most.rows || limits.bytes > most.bytes {
        return Err(Refusal::Invalid("A call's limits can only be lower than the store's."));
    }
    crate::external::authorized_owner(db, session, credential).await.map_err(|_| Refusal::Session)?;
    let socket = db.socket_path().ok_or(Refusal::Unavailable)?.to_path_buf();
    let database = access::prepare(db, session).await.map_err(|_| Refusal::Unavailable)?;
    let room = if write { Some(room(db, session).await?) } else { None };
    let role = role(session);
    let mut connection = Connection::open(&socket, &role, &database, LOGIN_WAIT).map_err(|_| Refusal::Unavailable)?;
    let outcome = within(&mut connection, &role, sql, limits, room.as_ref());
    let refusal = match outcome {
        Ok(answer) => return Ok(answer),
        Err(Stop::Refused(refusal)) => {
            let _ = connection.simple("ROLLBACK");
            drop(connection);
            refusal
        }
        Err(Stop::Abandon(refusal)) => {
            abandon(db, connection, &role).await;
            refusal
        }
    };
    if write {
        access::reclaim(db, session).await;
    }
    Err(refusal)
}

/// How a call ended without an answer: refused with the connection in order, or with it
/// to be ended.
enum Stop {
    Refused(Refusal),
    Abandon(Refusal),
}

fn stopped(failure: Failure, limits: Limits) -> Stop {
    match failure {
        Failure::Time => Stop::Abandon(Refusal::Time(limits.time)),
        Failure::Rows => Stop::Abandon(Refusal::Rows(limits.rows)),
        Failure::Bytes => Stop::Abandon(Refusal::Bytes(limits.bytes)),
        // 57014: cancelled, which only the statement timeout does here.
        Failure::Server(error) if error.code == "57014" => Stop::Refused(Refusal::Time(limits.time)),
        Failure::Server(error) => Stop::Refused(Refusal::Statement(error.message.chars().take(MESSAGE_CHARS).collect())),
        Failure::Copy => Stop::Refused(Refusal::Copy),
        Failure::Broken => Stop::Abandon(Refusal::Unavailable),
    }
}

/// The statement in its transaction on the session's own connection, its quota checked before
/// it commits. Blocking, for the statement's time limit and its grace at most: the desktop's
/// helper runs statements on a thread of their own (`unix_worker`'s statements), one at a time.
fn within(connection: &mut Connection, role: &str, sql: &str, limits: Limits, room: Option<&Room>) -> Result<Answer, Stop> {
    let deadline = Instant::now() + limits.time + GRACE;
    let ms = limits.time.as_millis();
    let mode = if room.is_some() { "READ WRITE" } else { "READ ONLY" };
    let fail = |failure| stopped(failure, limits);
    connection.until(deadline).map_err(|_| Stop::Abandon(Refusal::Unavailable))?;
    connection
        .simple(&format!(
            "BEGIN ISOLATION LEVEL READ COMMITTED {mode}; SET LOCAL statement_timeout = {ms}; SET LOCAL lock_timeout = {ms}; \
             SET search_path TO {role}, public"
        ))
        .map_err(fail)?;
    let answer = connection.statement(sql, Bounds { rows: limits.rows, bytes: limits.bytes }).map_err(fail)?;
    if answer.status != b'T' {
        return Err(Stop::Refused(Refusal::Transaction));
    }
    let verb = answer.tag.split(' ').next().unwrap_or_default();
    if matches!(verb, "NOTIFY" | "LISTEN" | "UNLISTEN" | "LOAD") {
        return Err(Stop::Refused(Refusal::Signal));
    }
    let Some(room) = room else {
        connection.simple("ROLLBACK").map_err(fail)?;
        return Ok(Answer { columns: answer.columns, rows: answer.rows, command: answer.tag });
    };
    // Sized in the statement's own transaction, where its changes are, its tables and what its
    // objects keep in the catalogue; with only the system's names in the search path, so nothing
    // of the agent's stands in for them.
    let size = access::schema_bytes_sql(&format!("n.nspname = '{role}'"));
    let sized = connection.simple(&format!("SET LOCAL search_path TO pg_catalog; {size}")).map_err(fail)?;
    let tables = sized.rows.first().and_then(|row| row.first().cloned().flatten()).and_then(|n| n.parse::<i64>().ok());
    let tables = tables.ok_or(Stop::Abandon(Refusal::Unavailable))?;
    // A change that doesn't grow the tables is kept even over a quota, so space can be freed.
    if tables > room.tables {
        if room.run_rest.saturating_add(tables) > room.usage.run_limit {
            return Err(Stop::Refused(Refusal::RunQuota(room.usage.run_limit)));
        }
        if room.agent_rest.saturating_add(tables) > room.usage.agent_limit {
            return Err(Stop::Refused(Refusal::AgentQuota(room.usage.agent_limit)));
        }
    }
    let committed = connection.simple("COMMIT").map_err(fail)?;
    if committed.tag != "COMMIT" {
        return Err(Stop::Refused(Refusal::Transaction));
    }
    Ok(Answer { columns: answer.columns, rows: answer.rows, command: answer.tag })
}

/// End a connection whose statement may still be running: ask it to stop, close it, and end its
/// server process from the store's side, which rolls back whatever it hadn't committed. Waits
/// (a few seconds at most) for the process to be gone, so its locks are too.
async fn abandon(db: &PGlite, connection: Connection, role: &str) {
    connection.cancel();
    let pid = connection.pid();
    drop(connection);
    let _ = crate::query(db, "SELECT pg_terminate_backend(pid, 5000) FROM pg_stat_activity WHERE pid=$1 AND usename=$2", &[&pid, &role]).await;
}
