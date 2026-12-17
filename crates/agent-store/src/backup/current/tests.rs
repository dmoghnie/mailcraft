use super::*;
use std::os::unix::ffi::OsStrExt;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const HERE: &str = "0123456789abcdef0123456789abcdef";
const ELSEWHERE: &str = "fedcba9876543210fedcba9876543210";

#[test]
fn a_folder_is_set_aside_under_the_first_free_name() -> io::Result<()> {
    let parent = tempfile::tempdir()?;
    let cluster = parent.path().join("agent-store");
    std::fs::create_dir(&cluster)?;
    std::fs::write(cluster.join("PG_VERSION"), "17\n")?;
    std::fs::create_dir(parent.path().join("agent-store-set-aside-1"))?;
    let aside = set_aside(&cluster)?;
    assert_eq!(aside, parent.path().join("agent-store-set-aside-2"));
    assert_eq!(std::fs::read_to_string(aside.join("PG_VERSION"))?, "17\n");
    assert!(!cluster.exists());
    Ok(())
}

#[test]
fn a_marker_says_the_folder_was_copied_when_it_names_another_path_computer_or_folder() -> io::Result<()> {
    let parent = tempfile::tempdir()?;
    let cluster = parent.path().join("agent-store");
    std::fs::create_dir(&cluster)?;
    assert!(!copied_while_open(&cluster, Some(HERE)), "no marker: closed properly");
    mark_open_on(&cluster, Some(HERE))?;
    assert!(!copied_while_open(&cluster, Some(HERE)), "this folder on this computer: after a crash");
    assert!(!copied_while_open(&cluster, None), "this computer's id unknown: the folder still says");
    assert!(copied_while_open(&cluster, Some(ELSEWHERE)), "the same path on another computer");
    // A copy put back where it was taken from, on the same computer: another folder.
    std::fs::rename(&cluster, parent.path().join("original"))?;
    std::fs::create_dir(&cluster)?;
    assert!(copied_while_open(&cluster, Some(HERE)), "a copy at the same path");
    mark_open_on(&cluster, Some(HERE))?;
    assert!(!copied_while_open(&cluster, Some(HERE)));
    std::fs::write(parent.path().join(OPEN_MARKER), br#"{"path":"/elsewhere/agent-store"}"#)?;
    assert!(copied_while_open(&cluster, Some(HERE)), "another path");
    // A marker that names only the path, as the first ones did.
    std::fs::write(parent.path().join(OPEN_MARKER), cluster.as_os_str().as_bytes())?;
    assert!(!copied_while_open(&cluster, Some(HERE)));
    std::fs::write(parent.path().join(OPEN_MARKER), b"/elsewhere/agent-store")?;
    assert!(copied_while_open(&cluster, Some(HERE)));
    mark_closed(&cluster);
    assert!(!copied_while_open(&cluster, Some(ELSEWHERE)));
    Ok(())
}

#[test]
fn the_marker_is_private() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let parent = tempfile::tempdir()?;
    let cluster = parent.path().join("agent-store");
    mark_open(&cluster)?;
    let mode = std::fs::metadata(parent.path().join(OPEN_MARKER))?.permissions().mode();
    assert_eq!(mode & 0o077, 0, "{mode:o}");
    Ok(())
}

/// A carry-on cut short (the power goes, the helper is killed) leaves the store's folder as it
/// was, or none once it's set aside: never a new, empty database in its place, which the next
/// start would open as it is and whose backup would replace the only one there is.
#[test]
fn carrying_on_cut_short_never_leaves_an_empty_store_in_its_place() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let exe = std::env::current_exe()?;
        let db = crate::open(&cluster).await?;
        let (session, credential) = crate::external::create_named(&db, "planner", "monday").await?;
        Keeper::new(&cluster).keep(&db).await?;
        db.exec("UPDATE agent_store_version SET architecture='fixture-other-cpu'").await?;
        db.close().await?;
        let backup = path(&cluster).ok_or("no backup path")?;
        let kept = std::fs::read(&backup)?;

        // Cut short once the backup is restored beside it: the refused folder is still there and
        // still refused, and its backup as it was.
        assert!(carry_on_until(&cluster, &exe, Some(Step::Restored)).await.is_err());
        let error = open(&cluster, &exe).await.err().ok_or("another store opened in its place")?;
        assert_eq!(crate::refusal(&error), Some(crate::Refusal::OtherMachine));
        assert_eq!(std::fs::read(&backup)?, kept);

        // Cut short once the refused folder is set aside too: the next start carries on again.
        assert!(carry_on_until(&cluster, &exe, Some(Step::SetAside)).await.is_err());
        assert!(!cluster.exists());
        let (db, opened) = open(&cluster, &exe).await?;
        assert!(matches!(opened, Opened::FromBackup { aside: None, .. }), "{opened:?}");
        assert!(crate::external::resume(&db, session, &credential).await?.is_some(), "the session is there");
        db.close().await?;
        assert!(data.path().join("agent-store-set-aside-1").join("PG_VERSION").is_file(), "the refused folder is kept");
        assert!(!data.path().join("agent-store-restoring").exists());
        Ok(())
    })
}

/// A backup that can't be brought up to date is said to be behind until it is again.
#[test]
fn a_backup_that_cannot_be_kept_is_marked_behind() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let db = crate::open(&cluster).await?;
        // Its place taken by a folder, the backup can't be written.
        let backup = path(&cluster).ok_or("no backup path")?;
        std::fs::create_dir(&backup)?;
        let keeper = Keeper::new(&cluster);
        assert!(keeper.keep(&db).await.is_err());
        assert!(behind(&cluster));
        std::fs::remove_dir(&backup)?;
        assert!(keeper.keep(&db).await?);
        assert!(!behind(&cluster), "brought up to date");
        db.close().await?;
        Ok(())
    })
}

/// A store another MailCraft still has open as this one starts (work in the background,
/// letting the data folder go to the window, leaves its store to close by itself after 10 s) is
/// waited for: it opens once that server has ended, rather than being refused, which offered
/// to carry on from its backup.
#[test]
fn a_store_still_closing_elsewhere_is_waited_for() -> Result {
    // Longer than a store here takes to start (and find the other's lock), within the wait.
    const CLOSING: Duration = Duration::from_secs(8);
    const { assert!(CLOSING.as_secs() * 2 < SERVER_END_WAIT.as_secs()) };
    let data = tempfile::tempdir()?;
    let cluster = data.path().join("agent-store");
    let exe = std::env::current_exe()?;
    let other = pollster::block_on(crate::open(&cluster))?;
    let closing = std::thread::spawn(move || {
        std::thread::sleep(CLOSING);
        pollster::block_on(other.close())
    });
    let opened = pollster::block_on(open_on(&cluster, &exe, Some(HERE)));
    closing.join().map_err(|_| "the other store's close panicked")??;
    let (db, opened) = opened?;
    assert_eq!(opened, Opened::AsItWas);
    pollster::block_on(db.close())?;
    Ok(())
}

/// A store a server still has open is never set aside from under it to carry on from its
/// backup: carrying on waits for it, then gives up, leaving the folder as it was.
#[test]
fn a_store_still_open_elsewhere_is_never_carried_on_from_under_it() -> Result {
    pollster::block_on(async {
        let data = tempfile::tempdir()?;
        let cluster = data.path().join("agent-store");
        let exe = std::env::current_exe()?;
        let other = crate::open(&cluster).await?;
        Keeper::new(&cluster).keep(&other).await?;
        assert!(carry_on(&cluster, &exe).await.is_err(), "it's still open");
        assert!(cluster.join("PG_VERSION").is_file(), "the folder as it was");
        assert!(!data.path().join("agent-store-set-aside-1").exists(), "nothing set aside");
        other.close().await?;
        let (db, opened) = carry_on(&cluster, &exe).await?;
        assert!(matches!(opened, Opened::FromBackup { aside: Some(_), .. }), "{opened:?}");
        db.close().await?;
        Ok(())
    })
}
