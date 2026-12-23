//! Database objects used by the desktop agent store.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub use pglite::{Error as StoreError, PGlite};

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod runtime;

// pglite-rs 0.2.7 prepares and binds an unnamed statement in separate round trips.
// Keep both on one backend connection when other callers are using the pool.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
async fn query(db: &PGlite, sql: &str, params: &[&(dyn pglite::ToSql + Sync)]) -> Result<Vec<pglite::Row>, StoreError> {
    let tx = db.transaction().await?;
    let rows = tx.query(sql, params).await?;
    tx.commit().await?;
    Ok(rows)
}

/// Retry with restored runtime files after a PostgreSQL bootstrap failure.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub async fn open_desktop(path: &std::path::Path, executable: &std::path::Path) -> Result<pglite::PGlite, pglite::Error> {
    try_open_desktop(path, executable).await.map_err(|failed| failed.error)
}

/// [`open_desktop`], saying when it fails whether PostgreSQL said the store's files are damaged.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn try_open_desktop(path: &std::path::Path, executable: &std::path::Path) -> Result<pglite::PGlite, Failed> {
    match try_open_with(path, migrations::STEPS).await {
        Ok(db) => Ok(db),
        Err(failed) if runtime::may_be_missing(&failed.error) && runtime::repairable() => {
            // A refill that can't be made leaves the first answer standing, with PostgreSQL's own
            // word on the store's files: the refill's error says nothing of them, and a damaged
            // store would then be neither set aside nor offered its backup (fork issue 237).
            if runtime::repair(executable).is_err() {
                return Err(failed);
            }
            // Another process may have published every missing file while this one was extracting.
            try_open_with(path, migrations::STEPS).await
        }
        Err(failed) => Err(failed),
    }
}

/// Open the desktop agent database using the bundled PostgreSQL child process.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub async fn open(path: &std::path::Path) -> Result<pglite::PGlite, pglite::Error> {
    open_with(path, migrations::STEPS).await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn open_with(path: &std::path::Path, steps: &[migrations::Step]) -> Result<pglite::PGlite, pglite::Error> {
    try_open_with(path, steps).await.map_err(|failed| failed.error)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn try_open_with(path: &std::path::Path, steps: &[migrations::Step]) -> Result<pglite::PGlite, Failed> {
    check_postgres_version(path)?;
    // pglite stages its bundled runtime in a process-wide directory on first use.
    static OPEN: std::sync::LazyLock<futures::lock::Mutex<()>> = std::sync::LazyLock::new(|| futures::lock::Mutex::new(()));
    let db = {
        let _guard = OPEN.lock().await;
        let started = std::time::SystemTime::now();
        use backup::current::afresh::server_log;
        // Its log's lines say their SQLSTATE: when it turns a connection away, the answer is lost.
        let options = pglite::MultiProcessOptions { start_params: vec![server_log::LOG_LINE_PREFIX.into()], ..Default::default() };
        match pglite::PGlite::open_multi_process(path, options).await {
            Ok(db) => db,
            // Its log is read while no other server can start here: the newest is this one's.
            Err(error) => return Err(server_log::on_start(error, started, path)),
        }
    };
    initialize(db, path, steps).await
}

/// Run single-user PostgreSQL only in the packaged helper process.
#[cfg(any(target_os = "android", target_os = "ios", windows_store_helper))]
pub async fn open_phone_helper(path: &std::path::Path) -> Result<PGlite, StoreError> {
    check_postgres_version(path)?;
    initialize(PGlite::open(path).await?, path, migrations::STEPS).await.map_err(|failed| failed.error)
}

/// A store that didn't open: why, and whether PostgreSQL itself said its files are damaged.
/// Only then may they be set aside for a new store (fork issue 79); anything else (permissions,
/// a busy computer, a lock, MailCraft's own schema) leaves them as they are.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub(crate) struct Failed {
    pub(crate) error: StoreError,
    pub(crate) damaged: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
impl Failed {
    /// A failure of MailCraft's own steps (its schema, its upgrades): never the files' damage.
    pub(crate) fn own(error: StoreError) -> Self {
        Self { error, damaged: false }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
impl From<StoreError> for Failed {
    fn from(error: StoreError) -> Self {
        Self { damaged: said_damaged(&error), error }
    }
}

/// Whether PostgreSQL said, in `error`, that a page (`XX001`, data_corrupted) or an index
/// (`XX002`, index_corrupted) of the store is damaged: as an error, or turning a connection away
/// (its answer's fields each follow a NUL, the code after `C`).
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
fn said_damaged(error: &StoreError) -> bool {
    const DAMAGED: [&str; 2] = ["XX001", "XX002"];
    match error {
        pglite::Error::Database { sqlstate, .. } => DAMAGED.contains(&sqlstate.as_str()),
        pglite::Error::Protocol(said) | pglite::Error::PostmasterStart(said) => DAMAGED.iter().any(|code| said.contains(&format!("\0C{code}\0"))),
        _ => false,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
async fn initialize(db: PGlite, path: &std::path::Path, steps: &[migrations::Step]) -> Result<PGlite, Failed> {
    let transaction = db.transaction().await?;
    // A store predating the version marker has the original layout, version 1; a new one starts
    // at the newest. Stamp it only if the entire schema transaction commits, so interrupted
    // initialization can be retried.
    let fresh = transaction.query("SELECT to_regclass('agent_sessions') IS NULL", &[]).await?;
    let fresh = fresh.first().map(|row| row.get::<bool>(0)).transpose()?.unwrap_or(false);
    transaction
        .exec("CREATE TABLE IF NOT EXISTS agent_store_version (singleton boolean PRIMARY KEY CHECK (singleton), version integer NOT NULL)")
        .await?;
    let start = if fresh { migrations::latest(steps) } else { 1 };
    transaction.query("INSERT INTO agent_store_version VALUES (true, $1) ON CONFLICT (singleton) DO NOTHING", &[&start]).await?;
    let version = transaction.query("SELECT version FROM agent_store_version WHERE singleton FOR UPDATE", &[]).await?;
    let version = version.first().map(|row| row.get::<i32>(0)).transpose()?;
    let Some(version) = version.filter(|version| (1..=migrations::latest(steps)).contains(version)) else {
        transaction.rollback().await?;
        db.close().await?;
        return Err(pglite::Error::Boot(NEWER_SCHEMA.into()).into());
    };
    // Older stores have no machine marker. Record it after PostgreSQL opens the
    // cluster successfully, without replacing one already recorded on another CPU.
    transaction.exec("ALTER TABLE agent_store_version ADD COLUMN IF NOT EXISTS architecture text").await?;
    let arch = std::env::consts::ARCH;
    let rows = transaction
        .query(
            "UPDATE agent_store_version SET architecture=$1 WHERE singleton AND (architecture IS NULL OR architecture=$1) RETURNING version",
            &[&arch],
        )
        .await?;
    if rows.is_empty() {
        transaction.rollback().await?;
        db.close().await?;
        return Err(pglite::Error::Boot(OTHER_MACHINE.into()).into());
    }
    // Only a store this computer can use is moved forward, so no backup is written for another's.
    if let Err(error) = upgrade(&transaction, steps, version, path).await {
        transaction.rollback().await?;
        db.close().await?;
        return Err(Failed::own(error));
    }
    // MailCraft's own steps from here: what fails in them is MailCraft's, never the files' damage.
    let own = async {
        // iOS embeds executable modules in signed framework bundles. The blank PostgreSQL
        // template initially names the standard desktop PL/pgSQL library.
        #[cfg(target_os = "ios")]
        transaction.exec("UPDATE pg_catalog.pg_proc SET probin='$libdir/MCPLpgSQL.framework/MCPLpgSQL' WHERE probin='$libdir/plpgsql' AND pronamespace='pg_catalog'::regnamespace").await?;
        // initdb uses postgres.exe's PL/pgSQL DLL. The embedded server resolves its own copy against the helper PE.
        #[cfg(all(windows, windows_store_helper))]
        transaction.exec("UPDATE pg_catalog.pg_proc SET probin='$libdir/mailcraft_plpgsql' WHERE probin='$libdir/plpgsql' AND pronamespace='pg_catalog'::regnamespace").await?;
        transaction.exec("CREATE EXTENSION IF NOT EXISTS vector").await?;
        transaction.exec(include_str!("schema.sql")).await?;
        transaction.commit().await
    };
    own.await.map_err(Failed::own)?;
    Ok(db)
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
mod events;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub use events::{event_kind, listen, unlisten};

/// Create an agent session and announce it in the same transaction.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub async fn start_session(db: &pglite::PGlite, owner: &str) -> Result<i64, pglite::Error> {
    start_named_session(db, owner, "", "").await
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
async fn start_named_session(db: &pglite::PGlite, owner: &str, agent: &str, run: &str) -> Result<i64, pglite::Error> {
    if agent.chars().count() > 80 || run.chars().count() > 160 || agent.chars().chain(run.chars()).any(char::is_control) {
        return Err(pglite::Error::Protocol("invalid agent or run name".into()));
    }
    let tx = db.transaction().await?;
    let rows = tx
        .query("INSERT INTO agent_sessions(owner,agent_name,run_name) VALUES ($1,$2,$3) RETURNING id", &[&owner, &agent.trim(), &run.trim()])
        .await?;
    let id = rows.first().ok_or_else(|| pglite::Error::Protocol("session insert returned no row".into()))?.get::<i64>(0)?;
    tx.query("INSERT INTO agent_events(session_id, kind) VALUES ($1, 'session.started')", &[&id]).await?;
    tx.commit().await?;
    Ok(id)
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
fn check_postgres_version(path: &std::path::Path) -> Result<(), pglite::Error> {
    use std::io::{ErrorKind, Read};

    let marker = match std::fs::File::open(path.join("PG_VERSION")) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    // The bundled PostgreSQL 17 server cannot open another major version's data files.
    let mut version = Vec::new();
    marker.take(5).read_to_end(&mut version)?;
    if !matches!(version.as_slice(), b"17" | b"17\n" | b"17\r\n") {
        return Err(pglite::Error::Boot(OTHER_VERSION.into()));
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod memory;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod external;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod mailbox;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod channel;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod directory;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod scratch;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod scripts;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod tasks;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
#[path = "hub/deals.rs"]
pub mod hub;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
#[path = "sessions/end.rs"]
pub mod sessions;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
#[path = "mail/meanings.rs"]
pub mod mail;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
#[path = "documents/records.rs"]
pub mod documents;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub mod backup;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
mod migrations;

#[cfg(any(target_os = "android", target_os = "ios", windows_store_helper))]
#[path = "android_helper/tools.rs"]
pub mod phone_tools;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub mod windows_transport;

#[cfg(any(target_os = "linux", target_os = "macos", windows_store_helper))]
pub mod desktop_queries;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod unix_worker;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
const NEWER_SCHEMA: &str = "unsupported agent store schema version";
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
const OTHER_MACHINE: &str = "agent store was created on a different CPU architecture";
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
const OTHER_VERSION: &str = "agent store requires a PostgreSQL 17 data folder";

/// Why a store was not opened, in terms the window can explain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A newer MailCraft wrote it; this one leaves it untouched.
    Newer,
    /// It was made on a computer with another kind of processor.
    OtherMachine,
    /// A step to this build's version failed, and the store was left as it was.
    UpgradeFailed,
    /// Its database files are another PostgreSQL major version's than the one MailCraft has.
    OtherVersion,
}

impl Refusal {
    /// The word the helper sends for it.
    pub fn code(self) -> &'static str {
        match self {
            Self::Newer => "newer",
            Self::OtherMachine => "machine",
            Self::UpgradeFailed => "upgrade",
            Self::OtherVersion => "postgres",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Self::Newer, Self::OtherMachine, Self::UpgradeFailed, Self::OtherVersion].into_iter().find(|refusal| refusal.code() == code)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for Refusal {}

/// The helper's word that the store's own files can't be read as PostgreSQL wrote them (a page,
/// an index, its control file), and were left where they are. With a [`Refusal`] for another
/// processor or database version, the only failures to start that say the store's files can't
/// be used here, and so the only ones the window offers the backup beside them for. A start
/// that timed out, lost its connection or failed on the database program's own files never
/// says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damaged;

impl Damaged {
    /// The word the helper sends for it.
    pub const CODE: &'static str = "damaged";
}

impl std::fmt::Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(Self::CODE)
    }
}

impl std::error::Error for Damaged {}

/// The refusal behind an error from opening a store, if it was one.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
pub fn refusal(error: &StoreError) -> Option<Refusal> {
    match error {
        pglite::Error::Boot(message) if message == NEWER_SCHEMA => Some(Refusal::Newer),
        pglite::Error::Boot(message) if message == OTHER_MACHINE => Some(Refusal::OtherMachine),
        pglite::Error::Boot(message) if message == migrations::UPGRADE_FAILED => Some(Refusal::UpgradeFailed),
        pglite::Error::Boot(message) if message == OTHER_VERSION => Some(Refusal::OtherVersion),
        _ => None,
    }
}

/// Move a store recorded at `from` to the newest version, inside the opening transaction. When a
/// step changes rows already there, the whole store is first written beside its folder in the
/// backup format, so the person can go back to it from the settings page.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios", windows_store_helper))]
async fn upgrade(transaction: &pglite::Transaction<'_>, steps: &[migrations::Step], from: i32, path: &std::path::Path) -> Result<(), StoreError> {
    if migrations::changes_data(steps, from).ok_or_else(migrations::failed)? {
        let target = migrations::backup_path(path, from).ok_or_else(migrations::failed)?;
        let bytes = backup::save_before_upgrade(transaction, from).await.map_err(|_| migrations::failed())?;
        migrations::write_private(&target, &bytes).map_err(|_| migrations::failed())?;
    }
    migrations::run(transaction, steps, from).await
}
