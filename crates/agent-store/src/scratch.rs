//! Replaceable session working data. Quotas count UTF-8 bytes of keys and values, and the size
//! of the run's scratch tables: their files, and what their schema keeps in the catalogue.
use pglite::{Error, PGlite};

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod tables;

pub const QUOTA_EXCEEDED: &str = "scratch quota exceeded; remove working data or raise the limit in local settings";

#[derive(Debug, PartialEq, Eq)]
pub struct Usage {
    pub run_bytes: i64,
    pub agent_bytes: i64,
    pub run_limit: i64,
    pub agent_limit: i64,
    /// Of `run_bytes`, the run's scratch tables.
    pub tables: i64,
}

/// The catalogue's rows that belong to a schema's objects, and what they hold: a view's query,
/// a column's default, a constraint's or an index's expression, a trigger's arguments, a type's
/// definition. Each is kept outside any table's files, so a schema's size counts them.
const CATALOGUE: [(&str, &str); 16] = [
    ("pg_namespace", "oid IN (SELECT oid FROM ns)"),
    ("pg_class", "oid IN (SELECT oid FROM rels)"),
    ("pg_attribute", "attrelid IN (SELECT oid FROM rels)"),
    ("pg_attrdef", "adrelid IN (SELECT oid FROM rels)"),
    ("pg_index", "indrelid IN (SELECT oid FROM rels)"),
    ("pg_rewrite", "ev_class IN (SELECT oid FROM rels)"),
    ("pg_trigger", "tgrelid IN (SELECT oid FROM rels)"),
    ("pg_partitioned_table", "partrelid IN (SELECT oid FROM rels)"),
    ("pg_sequence", "seqrelid IN (SELECT oid FROM rels)"),
    ("pg_constraint", "connamespace IN (SELECT oid FROM ns)"),
    ("pg_type", "typnamespace IN (SELECT oid FROM ns)"),
    ("pg_enum", "enumtypid IN (SELECT oid FROM pg_catalog.pg_type WHERE typnamespace IN (SELECT oid FROM ns))"),
    ("pg_statistic_ext", "stxnamespace IN (SELECT oid FROM ns)"),
    ("pg_collation", "collnamespace IN (SELECT oid FROM ns)"),
    ("pg_ts_dict", "dictnamespace IN (SELECT oid FROM ns)"),
    ("pg_ts_config", "cfgnamespace IN (SELECT oid FROM ns)"),
];

/// The size of the schemas `which` picks (a condition on `n`, a row of `pg_namespace`): its
/// tables', indexes', TOAST's and sequences' files, and its rows in the catalogue (as stored,
/// so compressed where PostgreSQL compressed them). Zero when there is no such schema; more than
/// zero once it exists. Every name is the system's own, so it reads the same whichever role
/// asks and whatever its search path finds first.
pub(crate) fn schema_size(which: &str) -> String {
    let rows: Vec<String> = CATALOGUE
        .iter()
        .map(|(table, belongs)| format!("coalesce((SELECT sum(pg_catalog.pg_column_size(x.*)) FROM pg_catalog.{table} x WHERE {belongs}),0)"))
        .collect();
    format!(
        "(WITH ns AS (SELECT n.oid FROM pg_catalog.pg_namespace n WHERE {which}), \
         rels AS (SELECT c.oid FROM pg_catalog.pg_class c WHERE c.relnamespace IN (SELECT oid FROM ns)) \
         SELECT (coalesce((SELECT sum(pg_catalog.pg_total_relation_size(c.oid)) FROM pg_catalog.pg_class c \
         WHERE c.oid IN (SELECT oid FROM rels) AND c.relkind IN ('r','m','S')),0) + {})::pg_catalog.int8)",
        rows.join(" + ")
    )
}

/// Each peer's working data and tables (the run itself, and the other runs of its agent), and
/// the limits. A run's tables are its schema, named as `tables::role` names it.
static USAGE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "WITH scope AS (SELECT id, agent_name FROM agent_sessions WHERE id=$1),
    peers AS (SELECT p.id FROM agent_sessions p, scope WHERE p.id=scope.id OR (scope.agent_name<>'' AND p.agent_name=scope.agent_name)),
    used AS (SELECT peers.id,
        coalesce((SELECT sum(octet_length(v.name)+octet_length(v.value)) FROM agent_scratch v WHERE v.session_id=peers.id),0)::bigint AS working,
        {} AS tables
        FROM peers)
    SELECT coalesce(sum(u.working+u.tables) FILTER (WHERE u.id=$1),0)::bigint, coalesce(sum(u.working+u.tables),0)::bigint,
        limits.run_bytes, limits.agent_bytes, coalesce(sum(u.tables) FILTER (WHERE u.id=$1),0)::bigint
    FROM scope CROSS JOIN agent_scratch_limits limits LEFT JOIN used u ON true GROUP BY limits.run_bytes, limits.agent_bytes",
        schema_size("n.nspname = 'mc_agent_'||peers.id")
    )
});

fn unavailable() -> Error {
    Error::Protocol("agent session unavailable".into())
}

fn usage(rows: &[pglite::Row]) -> Result<Usage, Error> {
    let r = rows.first().ok_or_else(unavailable)?;
    Ok(Usage { run_bytes: r.get(0)?, agent_bytes: r.get(1)?, run_limit: r.get(2)?, agent_limit: r.get(3)?, tables: r.get(4)? })
}

/// The person can inspect another run from the local desktop.
pub async fn local_usage(db: &PGlite, session: i64) -> Result<Usage, Error> {
    usage(&crate::query(db, &USAGE, &[&session]).await?)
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
    if tx.query("SELECT id FROM agent_sessions WHERE id=$1 AND owner=$2 AND ended_at IS NULL FOR SHARE", &[&session, &owner]).await?.is_empty() {
        return Err(unavailable());
    }
    tx.query("SELECT singleton FROM agent_scratch_limits WHERE singleton FOR UPDATE", &[]).await?;
    let old =
        tx.query("SELECT octet_length(name)+octet_length(value) FROM agent_scratch WHERE session_id=$1 AND name=$2", &[&session, &name]).await?;
    let existing = old.first().map(|r| r.get::<i32>(0)).transpose()?.map_or(0, i64::from);
    if let Some(value) = value {
        let delta = (name.len() + value.len()) as i64 - existing;
        if delta > 0 {
            let used = usage(&tx.query(&USAGE, &[&session]).await?)?;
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
