//! Fork issue 79: a damaged store with no backup starts afresh. A start cut short at any point is
//! finished or undone from the record beside the store, never from what folders are called; the
//! folder holding the old data is named until the window says it showed it; and damage
//! PostgreSQL finds as a connection starts, in a relation map, or a store missing its control
//! file, counts. Synthetic data only.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use mailcraft_agent_store::backup::current::{self, Keeper, Opened};
use mailcraft_agent_store::{external, open};
use std::error::Error;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// Beside the store: the record of starting afresh.
const JOURNAL: &str = "agent-store-afresh.json";
/// In the old store's folder: says it's that one.
const OLD: &str = "the-old-store";

fn exe() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

fn identity(folder: &Path) -> Result<u64> {
    Ok(std::fs::symlink_metadata(folder)?.ino())
}

/// A store with an agent's session in it, closed, its control file damaged as a torn write would
/// (past the bytes that say which build wrote it), and a file saying it's the old one.
async fn a_damaged_store(cluster: &Path) -> Result {
    let db = open(cluster).await?;
    external::create_named(&db, "planner", "monday").await?;
    db.close().await?;
    let control = cluster.join("global/pg_control");
    let mut bytes = std::fs::read(&control)?;
    bytes.iter_mut().skip(16).for_each(|byte| *byte ^= 0x5a);
    std::fs::write(control, bytes)?;
    std::fs::write(cluster.join(OLD), "")?;
    Ok(())
}

/// A new, empty store, closed.
async fn a_new_store(folder: &Path) -> Result {
    open(folder).await?.close().await?;
    Ok(())
}

fn record(data: &Path, step: &str, old: u64, new: u64) -> Result {
    let said = format!("{{\"swap\":{{\"step\":\"{step}\",\"n\":1,\"old\":{old},\"new\":{new}}},\"owed\":[]}}");
    Ok(std::fs::write(data.join(JOURNAL), said)?)
}

async fn count_sessions(db: &pglite::PGlite) -> Result<i64> {
    let rows = db.query("SELECT count(*) FROM agent_sessions", &[]).await?;
    Ok(rows.first().ok_or("no count")?.get::<i64>(0)?)
}

/// Cut short once the new store took the old one's place (before it opened, or once it had and
/// before the window showed the notice): the next start still names the folder set aside.
#[test]
fn a_swap_cut_short_after_the_new_store_took_its_place_is_still_announced() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let aside = data.path().join("agent-store-set-aside-1");
        a_damaged_store(&cluster).await?;
        let made = data.path().join("agent-store-afresh-1");
        a_new_store(&made).await?;
        record(data.path(), "swapping", identity(&cluster)?, identity(&made)?)?;
        std::fs::rename(&cluster, &aside)?;
        std::fs::rename(&made, &cluster)?;

        let (db, opened) = current::open(&cluster, &exe()?).await?;
        assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "the swap is finished, and said");
        assert_eq!(count_sessions(&db).await?, 0);
        db.close().await?;
        // The window never showed it: said again.
        let (db, opened) = current::open(&cluster, &exe()?).await?;
        db.close().await?;
        assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "said again until shown");
        assert!(aside.join(OLD).is_file(), "the old store is kept");
        Ok(())
    })
}

/// Putting the old store back, cut short with its place empty, or with the new store that didn't
/// open still in it: the old one goes back first, and the folder then named holds its data.
#[test]
fn putting_back_cut_short_names_the_folder_with_the_old_data() -> Result {
    pollster::block_on(async {
        for new_in_place in [false, true] {
            let data = tempfile::tempdir()?;
            let cluster = data.path().join("agent-store");
            let aside = data.path().join("agent-store-set-aside-1");
            a_damaged_store(&cluster).await?;
            std::fs::rename(&cluster, &aside)?;
            std::fs::write(aside.join(current::CURRENT), b"{\"format\":\"damaged\"}")?;
            let new = if new_in_place {
                a_new_store(&cluster).await?;
                identity(&cluster)?
            } else {
                // Already gone, as the old put back removed it.
                u64::MAX
            };
            record(data.path(), "puttingBack", identity(&aside)?, new)?;

            let (db, opened) = current::open(&cluster, &exe()?).await?;
            db.close().await?;
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "{new_in_place}");
            assert!(aside.join(OLD).is_file(), "{new_in_place}: the folder named holds the old store");
            assert_eq!(std::fs::read(aside.join(current::CURRENT))?, b"{\"format\":\"damaged\"}", "{new_in_place}: its backup with it");
            assert!(!data.path().join("agent-store-set-aside-2").exists(), "{new_in_place}");
            assert!(!data.path().join("agent-store-afresh-1").exists(), "{new_in_place}: the failed new store is gone");
        }
        Ok(())
    })
}

/// A new store left beside the store by some earlier start, with no record naming it, is never
/// taken for one: a store set aside for its backup carries on from that backup.
#[test]
fn a_stale_new_store_is_never_paired_with_a_carry_ons_folder() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let db = open(&cluster).await?;
        let (session, credential) = external::create_named(&db, "planner", "monday").await?;
        Keeper::new(&cluster).keep(&db).await?;
        db.close().await?;
        a_new_store(&data.path().join("agent-store-afresh-1")).await?;
        // A carry-on cut short once it set the store aside.
        std::fs::rename(&cluster, data.path().join("agent-store-set-aside-1"))?;

        let (db, opened) = current::open(&cluster, &exe()?).await?;
        assert!(matches!(opened, Opened::FromBackup { .. }), "{opened:?}");
        assert!(external::resume(&db, session, &credential).await?.is_some(), "the backup's session");
        db.close().await?;
        assert!(data.path().join("agent-store-afresh-1/PG_VERSION").is_file(), "not the record's: left as it is");
        Ok(())
    })
}

/// Where a store's files are, inside it: a catalogue's index, the catalogue of tables, the
/// database's relation map.
struct Files {
    index: PathBuf,
    catalogue: PathBuf,
    map: PathBuf,
}

async fn file_of(db: &pglite::PGlite, relation: &str) -> Result<String> {
    let rows = db.query(&format!("SELECT pg_relation_filepath('{relation}')"), &[]).await?;
    Ok(rows.first().ok_or("no file")?.get::<String>(0)?)
}

/// A store damaged as `damage` does, with no backup, starts afresh, the old folder kept.
fn starts_afresh(what: &str, damage: impl FnOnce(&Path, &Files) -> std::io::Result<()>) -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let db = open(&cluster).await?;
        external::create_named(&db, "planner", "monday").await?;
        let rows = db.query("SELECT oid::text FROM pg_database WHERE datname=current_database()", &[]).await?;
        let database = rows.first().ok_or("no database")?.get::<String>(0)?;
        let files = Files {
            index: cluster.join(file_of(&db, "pg_class_oid_index").await?),
            catalogue: cluster.join(file_of(&db, "pg_class").await?),
            map: cluster.join("base").join(database).join("pg_filenode.map"),
        };
        db.close().await?;
        damage(&cluster, &files)?;
        let (db, opened) = current::open(&cluster, &exe()?).await?;
        let aside = data.path().join("agent-store-set-aside-1");
        assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "{what}");
        assert_eq!(count_sessions(&db).await?, 0, "{what}: a new, empty store");
        db.close().await?;
        assert!(aside.join("PG_VERSION").is_file(), "{what}: the damaged folder is kept");
        Ok(())
    })
}

/// A catalogue's index with a page of zeros, as a power cut leaves one: PostgreSQL turns every
/// connection away with XX002 as it reads it, and pglite loses the answer.
#[test]
fn an_index_page_of_zeros_found_as_a_connection_starts_is_damage() -> Result {
    starts_afresh("index", |_, files| {
        let mut bytes = std::fs::read(&files.index)?;
        let block = if bytes.len() >= 2 * 8192 { 8192 } else { 0 };
        bytes.iter_mut().skip(block).take(8192).for_each(|byte| *byte = 0);
        std::fs::write(&files.index, bytes)
    })
}

/// The database's relation map garbled: XX000, "relation mapping file … contains invalid data".
#[test]
fn a_damaged_relation_map_is_damage() -> Result {
    starts_afresh("relation map", |_, files| {
        let bytes = std::fs::read(&files.map)?.into_iter().map(|byte| byte ^ 0x5a).collect::<Vec<_>>();
        std::fs::write(&files.map, bytes)
    })
}

/// A catalogue's file gone: "could not open file "base/…": No such file or directory".
#[test]
fn a_missing_catalogue_file_is_damage() -> Result {
    starts_afresh("catalogue file", |_, files| std::fs::remove_file(&files.catalogue))
}

/// A store with its version file but no control file, or no folder for it, as a first making
/// cut short leaves one.
#[test]
fn a_store_missing_its_control_file_is_damage() -> Result {
    starts_afresh("control file", |cluster, _| std::fs::remove_file(cluster.join("global/pg_control")))?;
    starts_afresh("global", |cluster, _| std::fs::remove_dir_all(cluster.join("global")))
}
