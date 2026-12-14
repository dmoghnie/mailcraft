//! When this data folder is backed up on its own, and how it went: `backups.json` in the data
//! folder. It's this computer's: the folder it names is one of this computer's, and the set id
//! tells this data folder's dated backups from any other's in the same folder (`retention.rs`).
//! So it's never in a backup, and a data folder that came from another computer has its
//! schedule turned off ([`turn_off_moved_in`]) as the window starts. The schedule names the
//! computer whose it is, so `mailcraft-cli`, which may run on a copied folder the window never
//! started on there, starts a set of its own too ([`kept_set`]) rather than prune the other
//! computer's. It isn't in the settings either: those travel in every backup. A cache kept in
//! memory (the browser's, the phones') has none.
//!
//! The file is read up to [`SCHEDULE_MAX`]. One that isn't a schedule MailCraft writes is set
//! aside (`backups.json.damaged`) and a new one, off, takes its place, with a new set: the
//! backups of the old one are then never removed by MailCraft. A field that can't be read is
//! taken as unset, so a value a later MailCraft writes doesn't lose the rest.

use std::io::Read;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::dated::plain_set;
use super::retention::BackupName;
use crate::location::computer;
use crate::{Files, Result, Store, StoreError};

/// In the data folder: the schedule.
pub const SCHEDULE: &str = "backups.json";
/// The most of it read: far more than any schedule MailCraft writes.
const SCHEDULE_MAX: u64 = 64 << 10;
/// How many backups are kept unless the person says otherwise, and the most.
pub const KEEP_DEFAULT: u32 = 7;
pub const KEEP_MAX: u32 = 30;
/// The longest folder path taken.
const FOLDER_MAX: usize = 4096;

/// How often a backup is made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    #[default]
    Off,
    Day,
    Week,
}

/// The last backup that was made: when (Unix seconds), its folder's name, and how much is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastBackup {
    pub at: i64,
    pub name: String,
    pub files: u64,
    pub bytes: u64,
}

/// The schedule, and how the last backups went (times in Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Schedule {
    pub every: Every,
    /// How many of this set are kept: 1 to [`KEEP_MAX`].
    pub keep: u32,
    /// The folder backups go in: an absolute path, when one was chosen.
    pub folder: Option<String>,
    /// This data folder's set of dated backups (a plain id).
    pub set: String,
    /// The computer the set is of (`location::computer`): none when the schedule was written
    /// where that wasn't known, and then it's the computer the folder last started on.
    pub computer: Option<String>,
    pub last_ok: Option<LastBackup>,
    /// When a backup last began.
    pub last_try: Option<i64>,
    /// When the last one failed, since one was made.
    pub last_failure: Option<i64>,
    /// Its backups are locked with the password this computer's keychain keeps for them
    /// (`locked.rs`); the password is never here.
    pub locked: bool,
}

impl Schedule {
    /// A schedule that's off, with a new set, for the data folder at `root`.
    pub fn new(root: &Path) -> Schedule {
        Schedule {
            every: Every::Off,
            keep: KEEP_DEFAULT,
            folder: None,
            set: crate::packed::new_id(root),
            computer: None,
            last_ok: None,
            last_try: None,
            last_failure: None,
            locked: false,
        }
    }

    /// `bytes` read as a schedule: `None` when it isn't one MailCraft writes (not a JSON object,
    /// or no plain set). Each other field that can't be read is unset, and `keep` is brought
    /// within 1 to [`KEEP_MAX`].
    pub fn parse(bytes: &[u8]) -> Option<Schedule> {
        let value: Value = serde_json::from_slice(bytes).ok()?;
        let set = value.get("set")?.as_str().filter(|set| plain_set(set))?.to_string();
        let every = match value.get("every").and_then(Value::as_str) {
            Some("day") => Every::Day,
            Some("week") => Every::Week,
            _ => Every::Off,
        };
        let keep =
            value.get("keep").and_then(Value::as_u64).map_or(KEEP_DEFAULT, |k| u32::try_from(k.clamp(1, u64::from(KEEP_MAX))).unwrap_or(KEEP_MAX));
        let folder = value.get("folder").and_then(Value::as_str).filter(|f| usable_folder(f)).map(str::to_string);
        let time = |field: &str| value.get(field).and_then(Value::as_i64);
        let last_ok = value.get("last_ok").and_then(last_backup);
        let computer = value.get("computer").and_then(Value::as_str).filter(|id| computer::usable(id)).map(str::to_string);
        let locked = value.get("locked").and_then(Value::as_bool).unwrap_or(false);
        Some(Schedule { every, keep, folder, set, computer, last_ok, last_try: time("last_try"), last_failure: time("last_failure"), locked })
    }

    /// Whether it's as [`Schedule::parse`] leaves one.
    fn usable(&self) -> bool {
        plain_set(&self.set)
            && (1..=KEEP_MAX).contains(&self.keep)
            && self.folder.as_deref().is_none_or(usable_folder)
            && self.computer.as_deref().is_none_or(computer::usable)
            && self.last_ok.as_ref().is_none_or(|last| BackupName::parse(&last.name).is_some())
    }
}

/// A folder backups can go in: an absolute path as this system writes one, not over-long. One
/// that isn't is never kept as the schedule's ([`Schedule::parse`] drops it).
pub fn usable_folder(folder: &str) -> bool {
    folder.len() <= FOLDER_MAX && !folder.contains('\0') && Path::new(folder).is_absolute()
}

/// The last backup `value` says was made, when it says so in full and names a dated backup.
fn last_backup(value: &Value) -> Option<LastBackup> {
    let name = value.get("name")?.as_str().filter(|name| BackupName::parse(name).is_some())?.to_string();
    let at = value.get("at")?.as_i64()?;
    let count = |field: &str| value.get(field).and_then(Value::as_u64).unwrap_or(0);
    Some(LastBackup { at, name, files: count("files"), bytes: count("bytes") })
}

/// The schedule kept in the data folder at `root`: `Ok(None)` when there's none; an
/// `InvalidData` error when the file isn't one.
fn read_kept(root: &Path) -> std::io::Result<Option<Schedule>> {
    let path = root.join(SCHEDULE);
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    file.take(SCHEDULE_MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > SCHEDULE_MAX {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Schedule::parse(&bytes).map(Some).ok_or_else(|| std::io::ErrorKind::InvalidData.into())
}

/// The schedule of the data folder at `root`; when it has none, a new one that's off, whose set
/// is new each time until it's written ([`kept_set`] keeps one). One that isn't a schedule is set
/// aside first (`backups.json.damaged`). An error when the file is there but can't be read now:
/// what's kept isn't to be written over then.
pub fn read_schedule(root: &Path) -> Result<Schedule> {
    match read_kept(root) {
        Ok(Some(schedule)) => Ok(schedule),
        Ok(None) => Ok(Schedule::new(root)),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            set_aside(root);
            Ok(Schedule::new(root))
        }
        Err(source) => Err(StoreError::Io { path: root.join(SCHEDULE).display().to_string(), source }),
    }
}

/// A schedule that isn't one, set aside where it can be looked at; an older one set aside is
/// replaced. A folder of that name is left where it is.
fn set_aside(root: &Path) {
    let path = root.join(SCHEDULE);
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        log::warn!("{}: not a file; left where it is", path.display());
        return;
    }
    let aside = root.join(format!("{SCHEDULE}.damaged"));
    log::warn!("{}: not a backup schedule; set aside as {}", path.display(), aside.display());
    if std::fs::symlink_metadata(&aside).is_ok_and(|m| m.is_file()) {
        let _ = std::fs::remove_file(&aside);
    }
    if let Err(e) = std::fs::rename(&path, &aside) {
        log::warn!("{}: couldn't be set aside: {e}", path.display());
    }
}

/// Write `schedule` as the data folder at `root`'s, replacing what was there in one step.
pub fn write_schedule(root: &Path, schedule: &Schedule) -> Result<()> {
    let path = root.join(SCHEDULE);
    let bytes = serde_json::to_vec_pretty(schedule).map_err(|source| StoreError::Json { path: path.display().to_string(), source })?;
    crate::write_atomic(&path, &bytes)
}

/// The set of the data folder at `root`'s dated backups made on the computer `here`: the one
/// its schedule keeps when the schedule is that computer's ([`is_here`]). Otherwise, or when it
/// has none, a schedule that's off with a new set of `here`'s is written first: a folder copied
/// from another computer never prunes that computer's backups as this one's, nor has that
/// computer's runs prune its own. How many to keep stays.
pub fn kept_set(root: &Path, here: &str) -> Result<String> {
    if let Ok(Some(schedule)) = read_kept(root)
        && is_here(&schedule, root, here)
    {
        return Ok(schedule.set);
    }
    let was = read_schedule(root)?;
    let now = Schedule { keep: was.keep, computer: Some(here.to_string()), ..Schedule::new(root) };
    write_schedule(root, &now)?;
    Ok(now.set)
}

/// Whether `schedule`, the data folder at `root`'s, is the computer `here`'s: it names `here`,
/// or it names no computer and the folder last started on `here` (one the window wrote).
fn is_here(schedule: &Schedule, root: &Path, here: &str) -> bool {
    match &schedule.computer {
        Some(computer) => computer == here,
        None => computer::last_computer(root).as_deref() == Some(here),
    }
}

/// The data folder at `root` came to the computer `here` from another: its schedule, there,
/// names that computer's folder and set. It's turned off, with a new set of `here`'s, and
/// forgets the folder, how its backups went, and that they were locked (this keychain hasn't
/// that computer's password); how many to keep stays. One that names `here`
/// already (`mailcraft-cli` made it here, [`kept_set`]) is kept. Whether one was on and is now
/// off (to be said).
pub fn turn_off_moved_in(root: &Path, here: &str) -> bool {
    let Ok(Some(was)) = read_kept(root) else { return false };
    if was.computer.as_deref() == Some(here) {
        return false;
    }
    let now = Schedule { keep: was.keep, computer: Some(here.to_string()), ..Schedule::new(root) };
    match write_schedule(root, &now) {
        Ok(()) => was.every != Every::Off,
        Err(e) => {
            log::warn!("the backup schedule from another computer couldn't be turned off: {e}");
            false
        }
    }
}

impl Store {
    /// The schedule of the data folder this cache is in ([`read_schedule`]): `None` for one
    /// kept in memory.
    pub fn backup_schedule(&self) -> Result<Option<Schedule>> {
        if !self.on_disk() {
            return Ok(None);
        }
        read_schedule(self.root()).map(Some)
    }

    /// Keep `schedule` as the data folder's; refused for a cache kept in memory.
    pub fn save_backup_schedule(&self, schedule: &Schedule) -> Result<()> {
        if !self.on_disk() {
            return Err(StoreError::Io { path: SCHEDULE.to_string(), source: std::io::ErrorKind::Unsupported.into() });
        }
        write_schedule(self.root(), schedule)
    }

    /// Whether the cache's own files are on disk (never in memory).
    fn on_disk(&self) -> bool {
        matches!(self.files.main, Files::Disk | Files::Packed(_))
    }
}

/// For the fuzz target (`fuzz/fuzz_targets/store/backup_schedule.rs`): `input` read as a
/// schedule. Whatever is taken from it is as [`Schedule::parse`] leaves one, and reads back the
/// same once written.
#[doc(hidden)]
pub fn fuzz_schedule(input: &[u8]) -> bool {
    let Some(schedule) = Schedule::parse(input) else { return true };
    let again = serde_json::to_vec(&schedule).ok().and_then(|bytes| Schedule::parse(&bytes));
    schedule.usable() && again.as_ref() == Some(&schedule)
}
