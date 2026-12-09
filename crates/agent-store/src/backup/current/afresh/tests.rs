use super::*;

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

/// A new store that doesn't open in its place: the folder set aside, and its backup, are back.
#[test]
fn putting_back_leaves_the_folder_and_its_backup_as_they_were() -> io::Result<()> {
    let parent = tempfile::tempdir()?;
    let cluster = parent.path().join("agent-store");
    std::fs::create_dir(&cluster)?;
    std::fs::write(cluster.join("PG_VERSION"), "17\n")?;
    let backup = parent.path().join(CURRENT);
    std::fs::write(&backup, "kept")?;
    let (aside, _) = free_names(&cluster)?;
    std::fs::rename(&cluster, &aside)?;
    keep_backup(&cluster, &aside)?;
    assert!(!backup.exists());
    // What a new store that failed left.
    std::fs::create_dir_all(cluster.join("base"))?;
    put_back(&cluster, &aside);
    assert_eq!(std::fs::read_to_string(cluster.join("PG_VERSION"))?, "17\n");
    assert!(!cluster.join("base").exists(), "the new store is gone");
    assert!(!cluster.join(CURRENT).exists());
    assert_eq!(std::fs::read_to_string(&backup)?, "kept");
    assert!(!aside.exists());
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

/// A store with an agent's session in it, closed, with a backup beside it that doesn't restore.
async fn a_store(data: &Path) -> Result<PathBuf> {
    let cluster = data.join("agent-store");
    let db = crate::open(&cluster).await?;
    crate::external::create_named(&db, "planner", "monday").await?;
    db.close().await?;
    std::fs::write(data.join(CURRENT), b"{\"format\":\"damaged\"}")?;
    Ok(cluster)
}

fn sessions_in(folder: &Path) -> bool {
    folder.join("PG_VERSION").is_file()
}

/// Starting afresh cut short (the power goes, the helper is killed) never leaves a new store in
/// the old one's place unannounced: before the old folder is set aside it's still there, and
/// after, the next start puts the new store in its place and says where the old one is.
#[test]
fn starting_afresh_cut_short_still_says_where_the_old_store_is() -> Result {
    pollster::block_on(async {
        let exe = std::env::current_exe()?;
        // Cut short once the new store is made beside it: the old folder is where it was.
        let data = tempfile::tempdir()?;
        let cluster = a_store(data.path()).await?;
        assert!(start_afresh_until(&cluster, &exe, Some(Step::Made)).await.is_err());
        assert!(sessions_in(&cluster), "the old store is still in its place");
        assert!(!data.path().join("agent-store-set-aside-1").exists());
        assert!(data.path().join(CURRENT).is_file(), "its backup is still beside it");
        let (db, opened) = start_afresh(&cluster, &exe).await?;
        db.close().await?;
        assert_eq!(opened, Opened::Afresh { aside: data.path().join("agent-store-set-aside-1") });
        assert!(!data.path().join("agent-store-afresh-1").exists(), "the unfinished new store is gone");

        // Cut short once the old folder is set aside: the next start finishes, and says so.
        let data = tempfile::tempdir()?;
        let cluster = a_store(data.path()).await?;
        assert!(start_afresh_until(&cluster, &exe, Some(Step::SetAside)).await.is_err());
        assert!(!cluster.exists());
        let (db, opened) = super::super::open(&cluster, &exe).await?;
        let aside = data.path().join("agent-store-set-aside-1");
        assert_eq!(opened, Opened::Afresh { aside: aside.clone() }, "the window is told where it is");
        let sessions = crate::query(&db, "SELECT count(*) FROM agent_sessions", &[]).await?;
        assert_eq!(sessions.first().ok_or("no count")?.get::<i64>(0)?, 0, "a new, empty store");
        db.close().await?;
        assert!(sessions_in(&aside), "the old store is kept");
        assert_eq!(std::fs::read(aside.join(CURRENT))?, b"{\"format\":\"damaged\"}", "its backup with it");
        assert!(!data.path().join("agent-store-afresh-1").exists());
        assert!(!data.path().join("agent-store-set-aside-2").exists(), "set aside once");
        Ok(())
    })
}
