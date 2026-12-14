//! Each session's role and schema, what other sessions' tables it may read, and their removal.
//! All of it runs on the store's own connection, never with an agent's text in its SQL: names
//! are made from session IDs, and a table's name is only ever a bound value or quoted by
//! PostgreSQL's `format('%I')`.
use pglite::{Error, PGlite, Transaction};

/// The mark `harden.sql` leaves on the store once applied.
const HARDENED: &str = "mailcraft-agent-tables-2";
/// The most tables shares one session keeps.
const SHARES: i64 = 256;

/// The role and the schema of one session: the same name, made from its ID alone.
pub(crate) fn role(session: i64) -> String {
    format!("mc_agent_{session}")
}

fn unavailable() -> Error {
    Error::Protocol("agent session unavailable".into())
}

/// Whether `name` is a name a table may have here: what PostgreSQL keeps of an identifier.
pub(super) fn valid_table(name: &str) -> bool {
    !name.is_empty() && name.len() <= 63 && !name.chars().any(char::is_control)
}

/// Make sure the session has its role and schema, its access to other sessions' tables is
/// what was shared with it, and nothing it set on its role carries into its next connection.
/// Returns the database to connect to.
pub(super) async fn prepare(db: &PGlite, session: i64) -> Result<String, Error> {
    let tx = db.transaction().await?;
    if tx.query("SELECT 1 FROM agent_sessions WHERE id=$1 AND ended_at IS NULL FOR SHARE", &[&session]).await?.is_empty() {
        tx.rollback().await?;
        return Err(unavailable());
    }
    let marked = tx
        .query("SELECT coalesce(obj_description(to_regprocedure('public.agent_tables_sync(bigint)'),'pg_proc'),'')", &[])
        .await?
        .first()
        .map(|row| row.get::<String>(0))
        .transpose()?;
    if marked.as_deref() != Some(HARDENED) {
        tx.exec(include_str!("harden.sql")).await?;
    }
    let name = role(session);
    let database = tx.query("SELECT current_database()::text", &[]).await?;
    let database = database.first().ok_or_else(unavailable)?.get::<String>(0)?;
    if tx.query("SELECT 1 FROM pg_roles WHERE rolname=$1", &[&name]).await?.is_empty() {
        // A role that may log in over the store's private socket, and nothing else.
        tx.exec(&format!("CREATE ROLE {name} LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS CONNECTION LIMIT 4"))
            .await?;
        tx.exec(&format!("CREATE SCHEMA IF NOT EXISTS {name}")).await?;
        tx.exec(&format!("GRANT USAGE, CREATE ON SCHEMA {name} TO {name}")).await?;
        let grant = tx.query(&format!("SELECT format('GRANT CONNECT ON DATABASE %I TO {name}', $1::text)"), &[&database]).await?;
        tx.exec(&grant.first().ok_or_else(unavailable)?.get::<String>(0)?).await?;
    }
    tx.query("SELECT public.agent_tables_sync($1)", &[&session]).await?;
    // A setting the agent put on its role would apply at its next login: one for every database
    // (`ALTER ROLE … SET`) or for this one (`ALTER ROLE … IN DATABASE … SET`), the only one it
    // logs in to.
    tx.exec(&format!("ALTER ROLE {name} RESET ALL")).await?;
    let reset = tx.query(&format!("SELECT format('ALTER ROLE {name} IN DATABASE %I RESET ALL', $1::text)"), &[&database]).await?;
    tx.exec(&reset.first().ok_or_else(unavailable)?.get::<String>(0)?).await?;
    tx.commit().await?;
    Ok(database)
}

/// The size of one session's schema, as the quotas count it ([`crate::scratch::schema_size`]):
/// measured the same way inside a statement's transaction, on the session's own connection.
pub(super) fn schema_bytes_sql(schema: &str) -> String {
    format!("SELECT {}", crate::scratch::schema_size(schema))
}

pub(super) async fn schema_bytes(db: &PGlite, session: i64) -> Result<i64, Error> {
    let rows = crate::query(db, &schema_bytes_sql("n.nspname = $1"), &[&role(session)]).await?;
    rows.first().ok_or_else(unavailable)?.get(0)
}

/// Where a statement that wasn't kept may have left space behind: each catalogue that holds what
/// an agent's objects say (a rolled-back row stays in its file until vacuumed, as in a table).
const CATALOGUE: &str = "pg_catalog.pg_class, pg_catalog.pg_attribute, pg_catalog.pg_attrdef, pg_catalog.pg_index, \
    pg_catalog.pg_rewrite, pg_catalog.pg_trigger, pg_catalog.pg_constraint, pg_catalog.pg_type, pg_catalog.pg_depend";

/// Give back the space a write that wasn't kept left in the session's tables and in the
/// catalogue. A rolled-back insert leaves its table's files as long as it made them, which the
/// quota counts; the session's own statements can't vacuum, since each runs in a transaction.
pub(super) async fn reclaim(db: &PGlite, session: i64) {
    let names = crate::query(
        db,
        "SELECT string_agg(format('%I.%I', n.nspname, c.relname), ', ') FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace \
         WHERE n.nspname=$1 AND c.relkind IN ('r','m')",
        &[&role(session)],
    )
    .await;
    let names = names.ok().and_then(|rows| rows.first().and_then(|row| row.get::<Option<String>>(0).ok().flatten()));
    let tables = names.map(|names| format!("{names}, ")).unwrap_or_default();
    let _ = db.exec(&format!("VACUUM {tables}{CATALOGUE}")).await;
}

/// Who a table is shared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grantee {
    Session(i64),
    /// Every active member of a conversation (a direct one, a group or a channel), as its
    /// membership is when each of them next runs a statement.
    Conversation(i64),
}

/// Share one of the session's own tables (or views) to read; `false` if it already was.
pub async fn share(db: &PGlite, session: i64, credential: &str, table: &str, with: Grantee) -> Result<bool, Error> {
    if !valid_table(table) {
        return Err(Error::Protocol("invalid table name".into()));
    }
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let tx = db.transaction().await?;
    if tx.query("SELECT 1 FROM agent_sessions WHERE id=$1 AND owner=$2 AND ended_at IS NULL FOR UPDATE", &[&session, &owner]).await?.is_empty() {
        tx.rollback().await?;
        return Err(unavailable());
    }
    let found = tx
        .query(
            "SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname=$1 AND c.relname=$2 AND c.relkind IN ('r','p','v','m')",
            &[&role(session), &table],
        )
        .await?;
    let allowed = match with {
        Grantee::Session(other) => other != session && !tx.query("SELECT 1 FROM agent_sessions WHERE id=$1", &[&other]).await?.is_empty(),
        Grantee::Conversation(conversation) => !tx
            .query("SELECT 1 FROM agent_conversation_members WHERE conversation=$1 AND session_id=$2 AND active", &[&conversation, &session])
            .await?
            .is_empty(),
    };
    let count = tx.query("SELECT count(*) FROM agent_table_shares WHERE session_id=$1", &[&session]).await?;
    let count = count.first().ok_or_else(unavailable)?.get::<i64>(0)?;
    if found.is_empty() || !allowed || count >= SHARES {
        tx.rollback().await?;
        return Err(Error::Protocol("table share refused".into()));
    }
    let (to_session, to_conversation) = match with {
        Grantee::Session(id) => (Some(id), None),
        Grantee::Conversation(id) => (None, Some(id)),
    };
    let added = tx
        .query(
            "INSERT INTO agent_table_shares(session_id,table_name,grantee_session,grantee_conversation) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING RETURNING 1",
            &[&session, &table, &to_session, &to_conversation],
        )
        .await?;
    tx.commit().await?;
    Ok(!added.is_empty())
}

/// Take a share back; `false` if there was none. It holds from the other session's next
/// statement; one already running ends with the access it started with.
pub async fn unshare(db: &PGlite, session: i64, credential: &str, table: &str, with: Grantee) -> Result<bool, Error> {
    if !valid_table(table) {
        return Err(Error::Protocol("invalid table name".into()));
    }
    let owner = crate::external::authorized_owner(db, session, credential).await?;
    let (sql, id) = match with {
        Grantee::Session(id) => (
            "DELETE FROM agent_table_shares t USING agent_sessions s WHERE s.id=t.session_id AND s.owner=$1 AND t.session_id=$2 AND t.table_name=$3 AND t.grantee_session=$4 RETURNING 1",
            id,
        ),
        Grantee::Conversation(id) => (
            "DELETE FROM agent_table_shares t USING agent_sessions s WHERE s.id=t.session_id AND s.owner=$1 AND t.session_id=$2 AND t.table_name=$3 AND t.grantee_conversation=$4 RETURNING 1",
            id,
        ),
    };
    Ok(!crate::query(db, sql, &[&owner, &session, &table, &id]).await?.is_empty())
}

/// Remove a session's tables, its role and the shares it made, inside `tx`.
pub(super) async fn forget(tx: &Transaction<'_>, session: i64) -> Result<(), Error> {
    let name = role(session);
    tx.exec(&format!("DROP SCHEMA IF EXISTS {name} CASCADE")).await?;
    if !tx.query("SELECT 1 FROM pg_roles WHERE rolname=$1", &[&name]).await?.is_empty() {
        tx.exec(&format!("DROP OWNED BY {name} CASCADE")).await?;
        tx.exec(&format!("DROP ROLE {name}")).await?;
    }
    Ok(())
}

/// The person drops a run's tables from the settings page.
pub async fn local_drop(db: &PGlite, session: i64) -> Result<(), Error> {
    let tx = db.transaction().await?;
    forget(&tx, session).await?;
    tx.query("DELETE FROM agent_table_shares WHERE session_id=$1", &[&session]).await?;
    tx.commit().await
}

/// Every session's tables and role go, inside a restore: the sessions they belonged to are
/// replaced by the backup's, which may reuse their IDs. Scratch tables aren't backed up.
pub(crate) async fn forget_all(tx: &Transaction<'_>) -> Result<(), Error> {
    let rows = tx
        .query(
            "SELECT substr(nspname,10)::bigint FROM pg_namespace WHERE nspname ~ '^mc_agent_[0-9]{1,18}$' \
             UNION SELECT substr(rolname,10)::bigint FROM pg_roles WHERE rolname ~ '^mc_agent_[0-9]{1,18}$'",
            &[],
        )
        .await?;
    for row in &rows {
        forget(tx, row.get::<i64>(0)?).await?;
    }
    Ok(())
}
