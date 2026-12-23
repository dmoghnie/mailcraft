use super::*;
use crate::{Refusal, backup, open_with, refusal, start_named_session};
use pglite::PGlite;
use serde_json::json;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn with_note(mut tables: Map<String, Value>) -> Option<Map<String, Value>> {
    for row in tables.get_mut("agent_sessions")?.as_array_mut()? {
        row.as_object_mut()?.insert("note".into(), json!("from version 1"));
    }
    Some(tables)
}

/// A version 2 that changes rows already there: each run name gains a mark.
const TWO: &[Step] = &[Step {
    to: 2,
    sql: "ALTER TABLE agent_sessions ADD COLUMN note text NOT NULL DEFAULT ''; UPDATE agent_sessions SET run_name = run_name || '+'",
    changes_data: true,
    backup: with_note,
}];

/// A version 2 whose second statement fails after its first has changed a row.
const BROKEN: &[Step] = &[Step { to: 2, sql: "UPDATE agent_sessions SET run_name = 'changed'; SELECT 1/0", changes_data: false, backup: Some }];

async fn version(db: &PGlite) -> Result<i32, Error> {
    db.query("SELECT version FROM agent_store_version", &[]).await?.first().ok_or_else(failed)?.get::<i32>(0)
}

async fn run_names(db: &PGlite) -> Result<Vec<String>, Error> {
    let rows = db.query("SELECT run_name FROM agent_sessions ORDER BY id", &[]).await?;
    rows.iter().map(|row| row.get::<String>(0)).collect()
}

/// A store at version 1 with one session named `run`.
async fn version_one(cluster: &Path) -> Outcome {
    let db = open_with(cluster, &[]).await?;
    start_named_session(&db, "owner", "agent", "run").await?;
    assert_eq!(version(&db).await?, 1);
    db.close().await?;
    Ok(())
}

#[test]
fn a_version_1_store_is_moved_to_version_2_once_after_a_backup() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agent-store");
        version_one(&cluster).await?;

        let db = open_with(&cluster, TWO).await?;
        assert_eq!(version(&db).await?, 2);
        assert_eq!(run_names(&db).await?, ["run+"]);
        db.close().await?;

        // Opened again, the step has nothing left to do.
        let db = open_with(&cluster, TWO).await?;
        assert_eq!(version(&db).await?, 2);
        assert_eq!(run_names(&db).await?, ["run+"]);

        // The backup taken before the step holds the rows as they were, at version 1, and
        // restores into the version 2 store through the step's own conversion.
        let saved = std::fs::read(folder.path().join("agent-store-v1-backup.json"))?;
        let envelope: Value = serde_json::from_slice(&saved)?;
        assert_eq!(envelope["schema"], 1);
        assert_eq!(envelope["tables"]["agent_sessions"][0]["run_name"], "run");
        backup::restore_with(&db, &saved, TWO).await?;
        assert_eq!(run_names(&db).await?, ["run"]);
        let notes = db.query("SELECT note FROM agent_sessions", &[]).await?;
        assert_eq!(notes.first().ok_or_else(failed)?.get::<String>(0)?, "from version 1");

        // A backup from a version this build doesn't know is refused, and changes nothing.
        let mut newer = envelope.clone();
        newer["schema"] = json!(3);
        assert!(backup::restore_with(&db, &serde_json::to_vec(&newer)?, TWO).await.is_err());
        assert_eq!(run_names(&db).await?, ["run"]);
        db.close().await?;
        Ok(())
    })
}

#[test]
fn a_step_that_fails_half_way_leaves_the_store_as_it_was() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agent-store");
        version_one(&cluster).await?;

        let error = open_with(&cluster, BROKEN).await.err().ok_or("the broken step was taken")?;
        assert_eq!(refusal(&error), Some(Refusal::UpgradeFailed));

        let db = open_with(&cluster, &[]).await?;
        assert_eq!(version(&db).await?, 1);
        assert_eq!(run_names(&db).await?, ["run"]);
        db.close().await?;
        // The step said it changes no data, so no backup was written.
        assert!(!folder.path().join("agent-store-v1-backup.json").exists());
        Ok(())
    })
}

#[test]
fn a_new_store_starts_at_the_newest_version_without_running_steps() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agent-store");
        let db = open_with(&cluster, TWO).await?;
        assert_eq!(version(&db).await?, 2);
        let note = db.query("SELECT 1 FROM information_schema.columns WHERE table_name='agent_sessions' AND column_name='note'", &[]).await?;
        assert!(note.is_empty(), "the step did not run on a new store");
        db.close().await?;
        assert!(!folder.path().join("agent-store-v1-backup.json").exists());
        Ok(())
    })
}

#[test]
fn steps_out_of_order_are_refused() {
    let gap: &[Step] = &[Step { to: 3, sql: "SELECT 1", changes_data: false, backup: Some }];
    assert!(pending(gap, 1).is_none());
    assert_eq!(pending(TWO, 1).map(<[Step]>::len), Some(1));
    assert_eq!(pending(TWO, 2).map(<[Step]>::len), Some(0));
    assert!(pending(TWO, 3).is_none());
    assert!(pending(TWO, 0).is_none());
}

#[test]
fn a_version_7_store_moves_to_8_and_its_backups_hold_no_vectors() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agent-store");
        let seven = STEPS.get(..6).ok_or_else(failed)?;
        assert_eq!(latest(seven), 7);
        let db = open_with(&cluster, &[]).await?;
        start_named_session(&db, "owner", "agent", "run").await?;
        db.close().await?;
        let db = open_with(&cluster, seven).await?;
        assert_eq!(version(&db).await?, 7);
        let at_seven = backup::save(&db).await?;
        db.close().await?;

        // To version 8, as the build that brought the vectors took it.
        let eight = STEPS.get(..7).ok_or_else(failed)?;
        assert_eq!(latest(eight), 8);
        let db = open_with(&cluster, eight).await?;
        assert_eq!(version(&db).await?, 8);
        assert_eq!(run_names(&db).await?, ["run"]);
        // Nothing changed rows, so no backup was written for the step.
        assert!(!folder.path().join("agent-store-v7-backup.json").exists());
        crate::mail::add(&db, "account", "model", &[(1, vec![1, 2, 3])]).await?;

        // A backup holds the store's own tables alone: no vectors, no mail schema.
        let saved = backup::save(&db).await?;
        let envelope: Value = serde_json::from_slice(&saved)?;
        assert_eq!(envelope["schema"], 8);
        let tables = envelope["tables"].as_object().ok_or_else(failed)?;
        assert!(tables.keys().all(|name| name.starts_with("agent_")), "{:?}", tables.keys());
        assert!(!String::from_utf8_lossy(&saved).contains("meaning"));

        // A version 7 backup restores, and the vectors, never in one, are left as they were.
        backup::restore_with(&db, &at_seven, eight).await?;
        assert_eq!(run_names(&db).await?, ["run"]);
        assert_eq!(crate::mail::state(&db, "account").await?.count, 1);
        db.close().await?;
        Ok(())
    })
}

/// Version 9 brings the indexed documents' records (fork issue 213): a version 8 store moves to
/// it with no row changed, its backups hold none of them (the window makes them again from its
/// index), and a backup from before restores with those kept as they were.
#[test]
fn a_version_8_store_moves_to_9_and_its_backups_hold_no_documents() -> Outcome {
    use crate::documents::{Record, Write, apply, count};
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let cluster = folder.path().join("agent-store");
        let eight = STEPS.get(..7).ok_or_else(failed)?;
        let db = open_with(&cluster, eight).await?;
        start_named_session(&db, "owner", "agent", "run").await?;
        assert_eq!(version(&db).await?, 8);
        let at_eight = backup::save(&db).await?;
        db.close().await?;

        assert_eq!(latest(STEPS), 9);
        let db = open_with(&cluster, STEPS).await?;
        assert_eq!(version(&db).await?, 9);
        assert_eq!(run_names(&db).await?, ["run"]);
        assert!(!folder.path().join("agent-store-v8-backup.json").exists(), "no row changed: no backup for the step");
        let record = Record {
            id: "s0123456789".into(),
            folder: "a1b2c3d4".into(),
            path: "2026/Quartz/ledger.pdf".into(),
            source: "postscan-mail".into(),
            source_name: "PostScan Mail".into(),
            source_id: "197299".into(),
            kind: "pdf".into(),
            pages: Some(2),
            ..Record::default()
        };
        assert_eq!(apply(&db, &[Write::Reset, Write::Put(Box::new(record))]).await?, 1);

        let saved = backup::save(&db).await?;
        let envelope: Value = serde_json::from_slice(&saved)?;
        assert_eq!(envelope["schema"], 9);
        let tables = envelope["tables"].as_object().ok_or_else(failed)?;
        assert!(tables.keys().all(|name| name.starts_with("agent_")), "{:?}", tables.keys());
        assert!(!String::from_utf8_lossy(&saved).contains("Quartz"), "no document's path in a backup");

        backup::restore_with(&db, &at_eight, STEPS).await?;
        assert_eq!(run_names(&db).await?, ["run"]);
        assert_eq!(count(&db).await?, 1);
        db.close().await?;
        Ok(())
    })
}
