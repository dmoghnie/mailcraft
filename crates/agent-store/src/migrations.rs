//! Numbered steps from one schema version to the next, run once each when a store opens.
//!
//! `schema.sql` lays out the newest version and is run at every start, so a step is needed only
//! for a change it can't make: a renamed or dropped column, a changed constraint, a data fix.
//! The steps run in order inside the transaction that opens the store, each moving the recorded
//! version, so a failure leaves the store as it was. A step that changes data has a backup taken
//! first, by the store's opening code.
use pglite::{Error, Transaction};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// One step, from the version before it to `to`.
pub(crate) struct Step {
    pub(crate) to: i32,
    /// Run in the opening transaction, before `schema.sql`.
    pub(crate) sql: &'static str,
    /// A step that changes or removes rows already there has a backup taken before it runs.
    pub(crate) changes_data: bool,
    /// Brings a backup taken at the version before this step to this one, so an older backup
    /// still restores. `None` when the backup can't be brought forward.
    pub(crate) backup: fn(Map<String, Value>) -> Option<Map<String, Value>>,
}

/// This build's steps. Version 1 is the first layout.
pub(crate) const STEPS: &[Step] = &[
    // Version 2: channels' tables. `schema.sql` creates them; a backup from before them restores
    // with none.
    Step { to: 2, sql: "SELECT 1", changes_data: false, backup: without_channels },
    // Version 3: the task board's tables, the same way.
    Step { to: 3, sql: "SELECT 1", changes_data: false, backup: with_task_board },
    // Version 4: agents' script drafts, whom they're shared with and their reviews, the same way.
    Step { to: 4, sql: "SELECT 1", changes_data: false, backup: with_script_tables },
    // Version 5: whom sessions share their scratch tables with, the same way. The tables
    // themselves, in each session's schema, are never in a backup.
    Step { to: 5, sql: "SELECT 1", changes_data: false, backup: with_table_shares },
    // Version 6: the business hub's deals and what they link to, the same way.
    Step { to: 6, sql: "SELECT 1", changes_data: false, backup: with_hub_tables },
    // Version 7: a session can end. `schema.sql` adds when it ended; a task's history takes
    // `ended`, which the board's older check refused. A backup from before restores with no
    // session ended.
    Step { to: 7, sql: TASK_EVENTS_TAKE_ENDED, changes_data: false, backup: Some },
    // Version 8: search by meaning's vectors, in the `mail` schema `schema.sql` creates. They are
    // never in the store's own backup, so one from before restores as it is.
    Step { to: 8, sql: "SELECT 1", changes_data: false, backup: Some },
    // Version 9: the indexed documents' records, in the `documents` schema `schema.sql` creates.
    // Never in the store's own backup either (the window makes them again from its index), so
    // one from before restores as it is.
    Step { to: 9, sql: "SELECT 1", changes_data: false, backup: Some },
];

/// A task's history may say its claimer's session ended. Only widened: no row changes. A store
/// too old to have the history yet gets it from `schema.sql`, with the check already wide.
const TASK_EVENTS_TAKE_ENDED: &str = "DO $$ BEGIN
    IF to_regclass('agent_task_events') IS NOT NULL THEN
        ALTER TABLE agent_task_events DROP CONSTRAINT IF EXISTS agent_task_events_kind_check;
        ALTER TABLE agent_task_events ADD CONSTRAINT agent_task_events_kind_check
            CHECK (kind IN ('offered','claimed','released','lapsed','done','failed','withdrawn','reassigned','ended'));
    END IF;
END $$";

/// The scratch tables' shares, empty, in a backup taken before they existed.
fn with_table_shares(tables: Map<String, Value>) -> Option<Map<String, Value>> {
    Some(with_empty(tables, &["agent_table_shares"]))
}

/// The business hub's tables, empty, in a backup taken before they existed.
fn with_hub_tables(tables: Map<String, Value>) -> Option<Map<String, Value>> {
    Some(with_empty(tables, &["agent_hub_deals", "agent_hub_links"]))
}

/// A backup taken before channels existed, with their tables empty.
fn without_channels(tables: Map<String, Value>) -> Option<Map<String, Value>> {
    Some(with_empty(tables, &["agent_channels", "agent_channel_grants"]))
}

/// The script drafts' tables, empty, in a backup taken before they existed.
fn with_script_tables(tables: Map<String, Value>) -> Option<Map<String, Value>> {
    Some(with_empty(tables, &["agent_script_drafts", "agent_script_shares", "agent_script_reviews"]))
}

/// An older backup's tables with the task board's, empty, where it had none.
fn with_task_board(tables: Map<String, Value>) -> Option<Map<String, Value>> {
    Some(with_empty(tables, &["agent_tasks", "agent_task_events", "agent_task_replies"]))
}

fn with_empty(mut tables: Map<String, Value>, names: &[&str]) -> Map<String, Value> {
    for name in names {
        tables.entry(*name).or_insert_with(|| Value::Array(Vec::new()));
    }
    tables
}

pub(crate) const UPGRADE_FAILED: &str = "agent store upgrade failed";

/// The newest version the steps reach.
pub(crate) fn latest(steps: &[Step]) -> i32 {
    steps.last().map_or(1, |step| step.to)
}

/// The steps a store recorded at `from` still needs, or `None` if the steps are out of order.
fn pending(steps: &[Step], from: i32) -> Option<&[Step]> {
    let mut expected = 2;
    for step in steps {
        if step.to != expected {
            return None;
        }
        expected = expected.checked_add(1)?;
    }
    let skip = usize::try_from(from.checked_sub(1)?).ok()?;
    steps.get(skip..)
}

/// Where the backup taken before moving from `from` is written: beside the store's folder.
pub(crate) fn backup_path(cluster: &Path, from: i32) -> Option<PathBuf> {
    Some(cluster.parent()?.join(format!("agent-store-v{from}-backup.json")))
}

/// Whether the steps a store at `from` needs change rows already there, so a backup is taken
/// first; `None` if the steps can't take it to the newest version.
pub(crate) fn changes_data(steps: &[Step], from: i32) -> Option<bool> {
    Some(pending(steps, from)?.iter().any(|step| step.changes_data))
}

/// Run the steps a store at `from` needs, inside the opening transaction.
pub(crate) async fn run(tx: &Transaction<'_>, steps: &[Step], from: i32) -> Result<(), Error> {
    for step in pending(steps, from).ok_or_else(failed)? {
        tx.exec(step.sql).await.map_err(|_| failed())?;
        tx.query("UPDATE agent_store_version SET version=$1 WHERE singleton", &[&step.to]).await.map_err(|_| failed())?;
    }
    Ok(())
}

pub(crate) fn failed() -> Error {
    Error::Boot(UPGRADE_FAILED.into())
}

/// Bring a backup's tables from `from` to the newest version.
pub(crate) fn forward_backup(tables: Map<String, Value>, from: i32, steps: &[Step]) -> Option<Map<String, Value>> {
    pending(steps, from)?.iter().try_fold(tables, |tables, step| (step.backup)(tables))
}

/// Write the file whole or not at all, readable by this user alone.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let partial = path.with_extension("json.partial");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&partial, path)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
