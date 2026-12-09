use super::*;
use crate::backup::current::CURRENT;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A connection turned away as the server starts, as pglite words it: the server's answer is in
/// a protocol error, in the start's failure.
fn turned_away(fields: &str) -> Error {
    let answer = Error::Protocol(format!("server rejected connection: E\0\0\0\x40SFATAL\0VFATAL\0{fields}\0\0"));
    Error::PostmasterStart(format!("postmaster never became ready: {answer}"))
}

/// Only PostgreSQL's word that a page or an index is damaged counts: never a permission, a lock,
/// a server starting up or running short, or a column MailCraft's schema names that isn't there.
#[test]
fn only_postgresqls_word_on_a_damaged_page_or_index_is_damage() {
    let database = |sqlstate: &str| Error::Database { sqlstate: sqlstate.into(), message: "m".into(), detail: None, hint: None };
    let damaged = [database("XX001"), database("XX002"), turned_away("CXX001\0Minvalid page in block 0 of relation base/5/1259")];
    for error in damaged {
        assert!(Failed::from(error).damaged);
    }
    let not = [
        database("42501"),
        database("40P01"),
        database("55P03"),
        database("53100"),
        database("57P03"),
        database("23505"),
        database("42703"),
        database("XX000"),
        turned_away("C57P03\0Mthe database system is starting up"),
        turned_away("C53300\0Msorry, too many clients already"),
        Error::PostmasterStart("postmaster exited during startup: exit status: 1".into()),
        Error::PostmasterStart("postmaster exited during startup: signal: 9 (SIGKILL)".into()),
        Error::PostmasterStart("postmaster never became ready: failed to fill whole buffer".into()),
        Error::Boot("agent store requires a PostgreSQL 17 data folder".into()),
        Error::Io(io::ErrorKind::StorageFull.into()),
    ];
    for error in not {
        let said = error.to_string();
        assert!(!Failed::from(error).damaged, "{said}");
    }
    assert!(!Failed::own(database("XX001")).damaged, "MailCraft's own schema");
}

/// A folder that says it's a store but lacks what every store has (a first making cut short) is
/// damaged; one whose files can't be looked at, or that isn't a store, isn't.
#[test]
fn a_store_missing_its_control_file_is_incomplete() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let cluster = tempfile::tempdir()?;
    let cluster = cluster.path();
    assert!(!incomplete(cluster), "not a store");
    std::fs::write(cluster.join("PG_VERSION"), "17\n")?;
    assert!(incomplete(cluster), "no global/");
    std::fs::create_dir(cluster.join("global"))?;
    assert!(incomplete(cluster), "no control file");
    std::fs::write(cluster.join("global/pg_control"), [0u8; 8192])?;
    assert!(!incomplete(cluster), "whole, as far as files go");
    std::fs::remove_file(cluster.join("global/pg_control"))?;
    std::fs::set_permissions(cluster.join("global"), std::fs::Permissions::from_mode(0o000))?;
    let unreadable = incomplete(cluster);
    std::fs::set_permissions(cluster.join("global"), std::fs::Permissions::from_mode(0o700))?;
    assert!(!unreadable, "a folder that can't be looked into isn't taken for one missing its files");
    Ok(())
}

#[test]
fn a_folder_a_running_server_has_open_is_never_moved() -> io::Result<()> {
    let cluster = tempfile::tempdir()?;
    assert!(!server_running(cluster.path()), "no lock file");
    std::fs::write(cluster.path().join(SERVER_LOCK), format!("{}\n/somewhere\n", std::process::id()))?;
    assert!(server_running(cluster.path()), "this process is running");
    // A process ID no process has (above the largest any system gives).
    std::fs::write(cluster.path().join(SERVER_LOCK), "2147483646\n")?;
    assert!(!server_running(cluster.path()), "a stale lock file");
    Ok(())
}

/// A store with an agent's session in it, closed, its control file damaged as a torn write would
/// (past the bytes that say which build wrote it), with a backup beside it that doesn't restore.
async fn a_store(data: &Path) -> Result<PathBuf> {
    let cluster = data.join("agent-store");
    let db = crate::open(&cluster).await?;
    crate::external::create_named(&db, "planner", "monday").await?;
    db.close().await?;
    let control = cluster.join("global/pg_control");
    let mut bytes = std::fs::read(&control)?;
    bytes.iter_mut().skip(16).for_each(|byte| *byte ^= 0x5a);
    std::fs::write(control, bytes)?;
    std::fs::write(data.join(CURRENT), b"{\"format\":\"damaged\"}")?;
    Ok(cluster)
}

fn sessions_in(folder: &Path) -> bool {
    folder.join("PG_VERSION").is_file()
}

fn journal_there(data: &Path) -> bool {
    data.join(journal::JOURNAL).exists()
}

/// Starting afresh cut short (the power goes, the helper is killed) at any step never leaves a
/// new store in the old one's place unannounced, nor the old one lost: the next start goes on
/// from what the record says, and says where the old store is until the window says it showed
/// that.
#[test]
fn starting_afresh_cut_short_still_says_where_the_old_store_is() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        for stop in [Stop::Made, Stop::Recorded, Stop::InPlace] {
            let data = tempfile::tempdir()?;
            let cluster = a_store(data.path()).await?;
            assert!(start_afresh_until(&cluster, &exe, Some(stop)).await.is_err());
            assert!(journal_there(data.path()), "{stop:?}: recorded before the first rename");
            let aside = data.path().join("agent-store-set-aside-1");
            let (db, opened) = super::super::open(&cluster, &exe).await?;
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "{stop:?}: the window is told where it is");
            let sessions = crate::query(&db, "SELECT count(*) FROM agent_sessions", &[]).await?;
            assert_eq!(sessions.first().ok_or("no count")?.get::<i64>(0)?, 0, "{stop:?}: a new, empty store");
            db.close().await?;
            assert!(sessions_in(&aside), "{stop:?}: the old store is kept");
            assert_eq!(std::fs::read(aside.join(CURRENT))?, b"{\"format\":\"damaged\"}", "{stop:?}: its backup with it");
            assert!(!data.path().join("agent-store-afresh-1").exists(), "{stop:?}");
            assert!(!data.path().join("agent-store-afresh-2").exists(), "{stop:?}");
            assert!(!data.path().join("agent-store-set-aside-2").exists(), "{stop:?}: set aside once");

            // Not yet shown: said again at the next start.
            let (db, opened) = super::super::open(&cluster, &exe).await?;
            db.close().await?;
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "{stop:?}: said again");
            assert_eq!(owed(&cluster), std::slice::from_ref(&aside));
            acknowledge(&cluster, std::slice::from_ref(&aside))?;
            assert!(!journal_there(data.path()), "{stop:?}: nothing more to say");
            let (db, opened) = super::super::open(&cluster, &exe).await?;
            db.close().await?;
            assert_eq!(opened, Opened::AsItWas, "{stop:?}");
        }
        Ok(())
    })
}

/// While a start afresh is under way, nothing is carried on into its folders' names; nor is a
/// second one started.
#[test]
fn nothing_else_moves_folders_a_start_afresh_has_under_way() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        let data = tempfile::tempdir()?;
        let cluster = a_store(data.path()).await?;
        assert!(start_afresh_until(&cluster, &exe, Some(Stop::Recorded)).await.is_err());
        assert!(under_way(&cluster));
        assert!(super::super::carry_on(&cluster, &exe).await.is_err(), "carrying on waits");
        assert!(start_afresh(&cluster, &exe).await.is_err(), "so does a second start afresh");
        assert!(sessions_in(&cluster) && data.path().join("agent-store-afresh-1").is_dir(), "nothing moved");
        Ok(())
    })
}

/// A copy of the folder `from` at `to`, as a backup restored or a move to another disk makes:
/// every folder in it another on the disk.
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// A folder owed its notice that the person removed, and whose name a carry-on's folder set
/// aside later took, is never said to be a damaged store set aside.
#[test]
fn a_carry_ons_folder_under_an_owed_name_is_not_announced() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        let data = tempfile::tempdir()?;
        let cluster = a_store(data.path()).await?;
        let (db, opened) = start_afresh(&cluster, &exe).await?;
        db.close().await?;
        let aside = data.path().join("agent-store-set-aside-1");
        assert_eq!(opened, Opened::Afresh { aside: aside.clone() });
        // Told where it is, the person removes it; the window's word that it showed it never came.
        std::fs::remove_dir_all(&aside)?;
        // A carry-on sets the store aside under the first free name: that one.
        assert_eq!(super::super::set_aside(&cluster)?, aside);
        assert_eq!(owed(&cluster), Vec::<PathBuf>::new(), "a carry-on's folder, not the damaged store");
        acknowledge(&cluster, &[])?;
        assert!(!journal_there(data.path()), "nothing more owed");
        Ok(())
    })
}

/// A folder owed its notice that the person removed before the window said it showed it is
/// forgotten: when a carry-on's folder later takes its name (after the next start, or as the
/// carry-on itself does it), a copy of the data folder never says that one is the damaged store.
#[test]
fn an_owed_folder_that_is_gone_is_never_taken_for_another_in_a_copy() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        for carry_on in [false, true] {
            let data = tempfile::tempdir()?;
            let cluster = a_store(data.path()).await?;
            let (db, opened) = start_afresh(&cluster, &exe).await?;
            // A backup to carry on from.
            super::super::Keeper::new(&cluster).keep(&db).await?;
            db.close().await?;
            let aside = data.path().join("agent-store-set-aside-1");
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "carry on {carry_on}");
            // The window's word that it showed it never came, and the person removes it.
            std::fs::remove_dir_all(&aside)?;
            let taken = if carry_on {
                // Carrying on sets the store aside under the first free name: that one.
                match super::super::carry_on(&cluster, &exe).await? {
                    (db, Opened::FromBackup { aside: taken, .. }) => {
                        db.close().await?;
                        taken
                    }
                    (db, other) => {
                        db.close().await?;
                        return Err(format!("carried on: {other:?}").into());
                    }
                }
            } else {
                let (db, opened) = super::super::open(&cluster, &exe).await?;
                db.close().await?;
                assert_eq!(opened, Opened::AsItWas, "nothing there to say");
                Some(super::super::set_aside(&cluster)?)
            };
            assert_eq!(taken.as_ref(), Some(&aside), "carry on {carry_on}: a carry-on's folder under the owed name");
            assert!(!journal_there(data.path()), "carry on {carry_on}: nothing more owed");

            let copies = tempfile::tempdir()?;
            let copy = copies.path().join("data");
            copy_folder(data.path(), &copy)?;
            drop(data);
            assert_eq!(
                owed(&copy.join("agent-store")),
                Vec::<PathBuf>::new(),
                "carry on {carry_on}: the copy of a carry-on's folder, not the damaged store"
            );
        }
        Ok(())
    })
}

/// A start afresh cut short, then the data folder copied (restored from a backup, moved to
/// another computer or disk) before the next start: the copy's folders are never moved as the
/// record's, but the folder set aside under its number is still said to be where the old store
/// is, and a store opens.
#[test]
fn a_copy_of_a_start_afresh_cut_short_still_says_where_the_old_store_is() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        // How many of the swap's renames were done before it stopped: the store set aside, its
        // backup with it, the new store in its place.
        for renamed in 0..=3 {
            let data = tempfile::tempdir()?;
            let cluster = a_store(data.path()).await?;
            assert!(start_afresh_until(&cluster, &exe, Some(Stop::Recorded)).await.is_err());
            let (aside, made) = (data.path().join("agent-store-set-aside-1"), data.path().join("agent-store-afresh-1"));
            if renamed >= 1 {
                std::fs::rename(&cluster, &aside)?;
            }
            if renamed >= 2 {
                std::fs::rename(data.path().join(CURRENT), aside.join(CURRENT))?;
            }
            if renamed >= 3 {
                std::fs::rename(&made, &cluster)?;
            }
            let copies = tempfile::tempdir()?;
            let copy = copies.path().join("data");
            copy_folder(data.path(), &copy)?;
            drop(data);
            let cluster = copy.join("agent-store");
            // Not cut short before the store was set aside: it's set aside now, under the next number.
            let n = if renamed == 0 { 2 } else { 1 };
            let aside = copy.join(format!("agent-store-set-aside-{n}"));
            let (db, opened) = super::super::open(&cluster, &exe).await?;
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "after {renamed}: the window is told where it is");
            db.close().await?;
            assert!(sessions_in(&aside), "after {renamed}: the old store is kept");
            assert_eq!(std::fs::read(aside.join(CURRENT))?, b"{\"format\":\"damaged\"}", "after {renamed}: its backup with it");
            let (db, opened) = super::super::open(&cluster, &exe).await?;
            db.close().await?;
            assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "after {renamed}: said again");
            acknowledge(&cluster, std::slice::from_ref(&aside))?;
            assert!(!journal_there(&copy), "after {renamed}: nothing more to say");
        }
        Ok(())
    })
}

/// A data folder copied after a start afresh, before the window said it showed where the old
/// store is: the copy still says where its copy of the old store is.
#[test]
fn a_copied_data_folder_still_owes_its_notice() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        let data = tempfile::tempdir()?;
        let cluster = a_store(data.path()).await?;
        start_afresh(&cluster, &exe).await?.0.close().await?;
        let copies = tempfile::tempdir()?;
        let copy = copies.path().join("data");
        copy_folder(data.path(), &copy)?;
        drop(data);
        let (cluster, aside) = (copy.join("agent-store"), copy.join("agent-store-set-aside-1"));
        let (db, opened) = super::super::open(&cluster, &exe).await?;
        db.close().await?;
        assert_eq!(opened, Opened::Afresh { aside: aside.clone() });
        assert_eq!(owed(&cluster), std::slice::from_ref(&aside));
        Ok(())
    })
}

/// A lock file written by a standalone backend (initdb's) names its process negated: it is that
/// process, still running, and never a process group nor a panic.
#[test]
fn a_negated_process_in_the_lock_file_is_that_process() {
    let dir = std::env::temp_dir().join(format!("afresh-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let me = i32::try_from(std::process::id()).unwrap();
    std::fs::write(dir.join(SERVER_LOCK), format!("-{me}\n/some/data\n")).unwrap();
    assert!(server_running(&dir), "our own process, negated, is running");
    for (said, pid) in [("-12345\n", Some(12345)), ("12345", Some(12345)), ("0", None), ("-0", None), ("-2147483648", None), ("x", None), ("", None)]
    {
        assert_eq!(lock_pid(said), pid, "{said:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
