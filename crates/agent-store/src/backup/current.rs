//! The store's current backup, kept beside its folder, so that a copied data folder carries on
//! (issue 128). PostgreSQL's own files open only on the kind of processor, and with the major
//! version, that wrote them, and a copy taken while they're being written may be half of one
//! write and half of another. The backup is the store's tables in the backup format, read in one
//! transaction and written whole or not at all: taken as the store opens, every few minutes while
//! something changed, and as it closes. It says when it was made; when it can't be brought up to
//! date (the store grew past the backup's size limit, the disk is full), a marker beside it says
//! it's behind until it is again.
//!
//! A folder carries on from it (a new database, the backup restored into it, the old folder set
//! aside under another name, never deleted) when the store's folder is missing, when it was
//! copied while open (its open marker names another path, another computer, or another folder
//! than the one there now), and when the person asks to after the store was refused.
use super::{MAX_BYTES, restorable, restore, save_made};
use pglite::{Error, PGlite};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod said;

/// Beside the store's folder: its current backup.
pub const CURRENT: &str = "agent-store-backup.json";
/// Beside the store's folder while its backup is behind it: since when (Unix seconds).
pub const BEHIND: &str = "agent-store-backup-behind";
/// Beside the store's folder while a MailCraft has it open: where, on which computer, and which
/// folder it was.
const OPEN_MARKER: &str = "agent-store-open";
/// The most of an open marker read.
const MARKER_MAX: u64 = 8 << 10;
/// What a folder set aside is called after: `agent-store-set-aside-1`, `-2`…
const SET_ASIDE: &str = "-set-aside-";
/// What the folder a backup is restored into, before it takes the store's place, is called
/// after: `agent-store-restoring`.
pub const RESTORING: &str = "-restoring";
/// The most folders set aside under one name.
const SET_ASIDE_MOST: u32 = 999;
/// How often the backup is brought up to date while the store is open (when something changed).
pub const EVERY: Duration = Duration::from_secs(5 * 60);
/// How long a server that still has the store's folder open (another MailCraft's, closing) is
/// waited for to end before the store is opened or carried on from its backup. Its last backup
/// and its close may take a while; the window's request waits 120 s for an answer.
#[cfg(not(test))]
const SERVER_END_WAIT: Duration = Duration::from_secs(60);
#[cfg(test)]
const SERVER_END_WAIT: Duration = Duration::from_secs(30);
/// In the user's cache folder, outside every data folder: this computer's id. MailCraft makes it
/// as it starts (`crates/store/src/location/computer.rs`, which keeps it at the same
/// place); the store only reads it.
pub const COMPUTER_ID: [&str; 2] = ["MailCraft", "computer-id"];
/// The most of the computer's id file read.
const COMPUTER_ID_MAX: u64 = 1024;

fn invalid() -> Error {
    Error::Protocol("no agent store backup to carry on from".into())
}

fn now() -> Option<i64> {
    i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// This computer's id, as MailCraft keeps it in the user's cache folder; none before it made one.
pub fn this_computer() -> Option<String> {
    let path = COMPUTER_ID.iter().fold(dirs::cache_dir()?, |path, part| path.join(part));
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(COMPUTER_ID_MAX).read_to_string(&mut text).ok()?;
    said::computer_id(&text)
}

/// Where the backup of the store in `cluster` is kept: beside it.
pub fn path(cluster: &Path) -> Option<PathBuf> {
    Some(cluster.parent()?.join(CURRENT))
}

fn marker(cluster: &Path) -> Option<PathBuf> {
    Some(cluster.parent()?.join(OPEN_MARKER))
}

fn behind_marker(cluster: &Path) -> Option<PathBuf> {
    Some(cluster.parent()?.join(BEHIND))
}

/// A folder beside `cluster` named after it: `agent-store` and `suffix`.
fn sibling(cluster: &Path, suffix: &str) -> io::Result<PathBuf> {
    let name = cluster.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
    Ok(cluster.parent().ok_or(io::ErrorKind::InvalidInput)?.join(format!("{name}{suffix}")))
}

/// What a backup says about itself besides its tables.
#[derive(serde::Deserialize)]
struct Envelope {
    #[serde(default)]
    made: Option<i64>,
}

fn modified(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// When the backup beside `cluster` was made (Unix seconds), if there is one: as it says, or,
/// for one that doesn't, when its file was last written.
pub fn made(cluster: &Path) -> Option<i64> {
    let path = path(cluster)?;
    let file = std::fs::File::open(&path).ok()?;
    // Its tables are skipped over, never kept.
    let said = serde_json::from_reader::<_, Envelope>(io::BufReader::new(file.take(MAX_BYTES as u64 + 1))).ok().and_then(|e| e.made);
    said.or_else(|| modified(&path))
}

/// Whether the backup beside `cluster` is behind the store: it couldn't be brought up to date.
pub fn behind(cluster: &Path) -> bool {
    behind_marker(cluster).is_some_and(|marker| marker.is_file())
}

/// Write `bytes` at `path` whole or not at all, readable by this user alone.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    craft_atomic::WriteOptions::default()
        .with_new_file_permissions(craft_atomic::NewFilePermissions::Private)
        .atomic_write_custom(&craft_atomic::RealFs, craft_atomic::RenameRetry::platform(), path, bytes)
        .map_err(io::Error::other)
}

/// Keeps the backup beside a store up to date: written when the database changed since the last
/// one (a transaction wrote to it), or when there is none.
pub struct Keeper {
    cluster: PathBuf,
    /// The next transaction ID when the last backup was taken.
    last: futures::lock::Mutex<Option<String>>,
}

impl Keeper {
    pub fn new(cluster: &Path) -> Self {
        Self { cluster: cluster.to_path_buf(), last: futures::lock::Mutex::new(None) }
    }

    /// Bring the backup up to date; `true` when one was written. When it can't be, the marker
    /// beside it says it's behind (and since when) until it is again.
    pub async fn keep(&self, db: &PGlite) -> Result<bool, Error> {
        let kept = self.bring_up_to_date(db).await;
        if let Some(marker) = behind_marker(&self.cluster) {
            match &kept {
                Ok(_) => {
                    let _ = std::fs::remove_file(marker);
                }
                Err(_) if !marker.is_file() => {
                    if write_private(&marker, now().unwrap_or(0).to_string().as_bytes()).is_err() {
                        eprintln!("agent store: that its backup is behind couldn't be noted");
                    }
                }
                Err(_) => {}
            }
        }
        kept
    }

    async fn bring_up_to_date(&self, db: &PGlite) -> Result<bool, Error> {
        let target = path(&self.cluster).ok_or_else(invalid)?;
        let mut last = self.last.lock().await;
        // The next transaction ID moves on only with a transaction that writes (reading can still
        // write to the log, pruning pages). Read before the backup: a change made while it is taken
        // is taken next time.
        let rows = crate::query(db, "SELECT pg_snapshot_xmax(pg_current_snapshot())::text", &[]).await?;
        let now_xmax = rows.first().map(|row| row.get::<String>(0)).transpose()?;
        if now_xmax.is_some() && *last == now_xmax && target.is_file() {
            return Ok(false);
        }
        let bytes = save_made(db, now()).await?;
        write_private(&target, &bytes)?;
        *last = now_xmax;
        Ok(true)
    }
}

/// The folder's own identity on its disk: a copy of it, wherever it's put, is another.
fn folder_id(cluster: &Path) -> Option<u64> {
    std::fs::metadata(cluster).ok().map(|m| m.ino())
}

/// Note that the store in `cluster` is open, on this computer.
pub fn mark_open(cluster: &Path) -> io::Result<()> {
    mark_open_on(cluster, this_computer().as_deref())
}

/// Note that the store in `cluster` is open on the computer `here`: at that path, in that folder.
pub fn mark_open_on(cluster: &Path, here: Option<&str>) -> io::Result<()> {
    let said = serde_json::json!({"path": cluster.to_string_lossy(), "computer": here, "folder": folder_id(cluster)});
    write_private(&marker(cluster).ok_or(io::ErrorKind::InvalidInput)?, said.to_string().as_bytes())
}

/// Note that the store closed properly.
pub fn mark_closed(cluster: &Path) {
    if let Some(marker) = marker(cluster) {
        let _ = std::fs::remove_file(marker);
    }
}

/// Whether the folder was copied while a MailCraft had its store open: the open marker beside it
/// names another path, another computer than `here`, or another folder than the one there now (a
/// copy put at the same path, on another computer with the same user name or back where it was
/// taken from). Its database files may be half-written; the backup isn't. A marker naming this
/// very folder is from a MailCraft that stopped without closing it: PostgreSQL recovers that.
fn copied_while_open(cluster: &Path, here: Option<&str>) -> bool {
    let Some(marker) = marker(cluster) else { return false };
    let mut named = Vec::new();
    if std::fs::File::open(marker).and_then(|file| file.take(MARKER_MAX).read_to_end(&mut named)).is_err() {
        return false;
    }
    said::names_another(&named, cluster, here, folder_id(cluster))
}

/// How the store was opened.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// From its own files.
    AsItWas,
    /// From the backup beside it, made then (Unix seconds), into a new database; the folder there
    /// before, if one was, is kept under the name `aside`.
    FromBackup { aside: Option<PathBuf>, made: Option<i64> },
    /// New and empty: its own files didn't open, for no reason MailCraft names, and there was no
    /// backup to carry on from; the folder they were in is kept under the name `aside`. So it
    /// also opens, as it is, until the window has said so.
    Afresh { aside: PathBuf },
}

/// Open the store in `cluster`, carrying on from the backup beside it when its folder is missing
/// or was copied while open; otherwise from its own files, as [`crate::open_desktop`] does, and
/// when those don't open for no reason MailCraft names and there's no backup, afresh.
pub async fn open(cluster: &Path, executable: &Path) -> Result<(PGlite, Opened), Error> {
    open_on(cluster, executable, this_computer().as_deref()).await
}

/// [`open`] on the computer `here`.
pub async fn open_on(cluster: &Path, executable: &Path, here: Option<&str>) -> Result<(PGlite, Opened), Error> {
    try_open_on(cluster, executable, here).await.map_err(|failed| failed.error)
}

/// [`open`], saying when it fails whether PostgreSQL said the store's files are damaged: the
/// helper tells the window so, which offers the backup beside them only then.
pub(crate) async fn try_open(cluster: &Path, executable: &Path) -> Result<(PGlite, Opened), crate::Failed> {
    try_open_on(cluster, executable, this_computer().as_deref()).await
}

async fn try_open_on(cluster: &Path, executable: &Path, here: Option<&str>) -> Result<(PGlite, Opened), crate::Failed> {
    use crate::Failed;
    // Guard: a store another MailCraft is still closing is waited for, not refused (and then
    // offered to be carried on from its backup) nor moved from under its server. Work in the
    // background leaves its store to end by itself past a while, as the window opens.
    afresh::wait_for_server_to_end(cluster, SERVER_END_WAIT);
    // A start afresh that stopped part way is finished, or undone, first, as its record says:
    // the backup beside a missing folder may be the one that doesn't restore.
    if let Some(finished) = afresh::finish_unfinished(cluster, executable).await {
        return finished.map_err(Failed::own);
    }
    let backed_up = path(cluster).is_some_and(|p| p.is_file());
    let has_database = cluster.join("PG_VERSION").is_file();
    if backed_up && (!has_database || copied_while_open(cluster, here)) {
        match carry_on(cluster, executable).await {
            Ok(carried) => return Ok(carried),
            // A backup that doesn't restore left the folder as it was: its own files are tried.
            Err(_) if has_database => {}
            Err(error) => return Err(Failed::own(error)),
        }
    }
    match crate::try_open_desktop(cluster, executable).await {
        // Started afresh before, and the window hasn't said so yet.
        Ok(db) => match afresh::owed(cluster).pop() {
            Some(aside) => Ok((db, Opened::Afresh { aside })),
            None => Ok((db, Opened::AsItWas)),
        },
        Err(failed) if afresh::to_set_aside(cluster, &failed) => afresh::start_afresh(cluster, executable).await.map_err(|_| failed),
        Err(failed) => Err(failed),
    }
}

/// Set the folder `cluster` aside, beside it, under the first free `-set-aside-N` name.
fn set_aside(cluster: &Path) -> io::Result<PathBuf> {
    for n in 1..=SET_ASIDE_MOST {
        let aside = sibling(cluster, &format!("{SET_ASIDE}{n}"))?;
        if std::fs::symlink_metadata(&aside).is_err() {
            std::fs::rename(cluster, &aside)?;
            return Ok(aside);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Carry on from the backup beside `cluster`: the backup is restored into a new database beside
/// it; only once that's whole is the folder there now set aside (renamed, never deleted) and the
/// new one put in its place. When anything fails, the folder is as it was.
pub async fn carry_on(cluster: &Path, executable: &Path) -> Result<(PGlite, Opened), Error> {
    carry_on_until(cluster, executable, None).await
}

/// A step of carrying on, after which it may stop as a crash would (tests: what the next start
/// finds then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The backup is restored into the folder beside the store's.
    Restored,
    /// The store's folder is set aside too.
    SetAside,
}

fn stopped() -> Error {
    Error::Protocol("carrying on stopped part way".into())
}

async fn carry_on_until(cluster: &Path, executable: &Path, stop: Option<Step>) -> Result<(PGlite, Opened), Error> {
    // Its folders are named in the record of a start afresh under way: none is moved from under it.
    if afresh::under_way(cluster) {
        return Err(Error::Protocol("an agent store started afresh before isn't finished".into()));
    }
    // Guard: nor is it set aside from under a server that still has it open.
    if !afresh::wait_for_server_to_end(cluster, SERVER_END_WAIT) {
        return Err(Error::Protocol("the agent store is still open in another process".into()));
    }
    let backup = path(cluster).ok_or_else(invalid)?;
    let mut bytes = Vec::new();
    std::fs::File::open(&backup)?.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    // Nothing is moved for a backup that wouldn't restore.
    if !restorable(&bytes) {
        return Err(invalid());
    }
    let made = serde_json::from_slice::<Envelope>(&bytes).ok().and_then(|e| e.made).or_else(|| modified(&backup));
    // Restored beside the store first: a crash part way leaves the store's folder as it was, or,
    // once it's set aside, none, so the next start carries on again. A new, empty database never
    // stands in its place, where it would open as it is and its backup replace this one.
    let staging = sibling(cluster, RESTORING)?;
    restore_into(&staging, executable, &bytes).await?;
    if stop == Some(Step::Restored) {
        return Err(stopped());
    }
    let aside = if std::fs::symlink_metadata(cluster).is_ok() {
        afresh::forget_gone_before_carrying_on(cluster);
        match set_aside(cluster) {
            Ok(aside) => Some(aside),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(error.into());
            }
        }
    } else {
        None
    };
    if stop == Some(Step::SetAside) {
        return Err(stopped());
    }
    let opened = match std::fs::rename(&staging, cluster) {
        Ok(()) => crate::open_desktop(cluster, executable).await,
        Err(error) => Err(error.into()),
    };
    match opened {
        Ok(db) => Ok((db, Opened::FromBackup { aside, made })),
        Err(error) => {
            // Only the folder just made goes; the one set aside takes its place again.
            let _ = std::fs::remove_dir_all(&staging);
            if std::fs::symlink_metadata(cluster).is_ok() {
                let _ = std::fs::remove_dir_all(cluster);
            }
            if let Some(aside) = &aside {
                let _ = std::fs::rename(aside, cluster);
            }
            Err(error)
        }
    }
}

/// A new database in `staging` with the backup `bytes` restored into it, closed; nothing there
/// when that fails.
async fn restore_into(staging: &Path, executable: &Path, bytes: &[u8]) -> Result<(), Error> {
    // Left by a carry-on that stopped part way: never more than an unfinished restore.
    if std::fs::symlink_metadata(staging).is_ok() {
        std::fs::remove_dir_all(staging)?;
    }
    let restored = async {
        let db = crate::open_desktop(staging, executable).await?;
        let result = restore(&db, bytes).await;
        let closed = db.close().await;
        result.and(closed)
    }
    .await;
    if restored.is_err() {
        let _ = std::fs::remove_dir_all(staging);
    }
    restored
}

pub(crate) mod afresh;
#[cfg(test)]
mod tests;
