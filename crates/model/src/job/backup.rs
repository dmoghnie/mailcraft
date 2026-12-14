//! A dated backup of the data folder and its data files, made into a folder the person chose
//! ([`crate::Job::BackUp`]): where it is ([`BackupPhase`]), what it has to say about what's in
//! it ([`BackupNote`]), why one wasn't made ([`BackupFailure`]), and what it came to
//! ([`BackupReport`]). The store makes it (`location::backups`); these are what goes between the
//! engine and the network layer's worker, so they're plain values: paths as text, never an
//! I/O error.

use serde::{Deserialize, Serialize};

use super::Secret;

/// What a backup is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupPhase {
    /// Adding up what's to be copied.
    #[default]
    Measuring,
    Copying,
    /// Writing `backup.json` and giving the backup its name.
    Finishing,
    /// Removing the backups of its set past the newest few.
    Pruning,
}

/// Something to say about a backup that was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupNote {
    /// The agents' store isn't in it: on this system (Windows) nothing says whether it's written.
    UnmarkedStore,
    /// The agents' store went as its database files, as nothing had it open.
    StoreAsFiles,
    /// The agents' store isn't in it: its backup couldn't be brought up to date while it's open.
    StoreBackupBehind,
    /// The agents' store isn't in it: it's open and hasn't saved its backup yet.
    StoreBackupNotYet,
    /// This data file has damaged files in it, so it was copied byte for byte, as it was.
    DamagedCopiedWhole(String),
    /// This data file's account was removed while the backup was made: it isn't in it.
    AccountGone(String),
    /// This data file isn't in it: it's kept outside the data files' folder (an Outlook data
    /// file's copy beside it, a POP account's data file taken where it was).
    KeptElsewhere(String),
}

impl std::fmt::Display for BackupNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnmarkedStore => f.write_str("the agents' store isn't in it: on this system MailCraft can't yet say whether it's being written"),
            Self::StoreAsFiles => f.write_str("the agents' store is copied as its database files, as MailCraft has it closed"),
            Self::StoreBackupBehind => {
                f.write_str("the agents' store isn't in it: MailCraft couldn't bring its backup up to date; quit MailCraft and back up again")
            }
            Self::StoreBackupNotYet => f.write_str("the agents' store isn't in it: MailCraft hasn't saved its backup yet; try again in five minutes"),
            Self::DamagedCopiedWhole(file) => write!(f, "{file} has damaged mail in it, so it was copied as it is"),
            Self::AccountGone(file) => write!(f, "{file} isn't in it: its account was removed meanwhile"),
            Self::KeptElsewhere(file) => write!(f, "{file} isn't in it: it's kept outside the data files' folder, so back it up yourself"),
        }
    }
}

/// Why a backup wasn't made, as the window words it (each has a sentence of its own). Whatever
/// it is, nothing of the backup is left and no older backup was removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "failure", rename_all = "camelCase")]
pub enum BackupFailure {
    /// The folder backups are kept in isn't there (a drive not plugged in): it's never made.
    FolderMissing { folder: String },
    /// The folder is inside one of the data folders a backup copies.
    InsideDataFolder,
    /// Its drive hasn't room for it: it needs `needs` bytes, `free` are free.
    NoRoom { needs: u64, free: u64 },
    /// The system didn't let MailCraft write there (a privacy setting, a protected folder).
    NotPermitted { path: String },
    /// A file kept changing while it was copied, every time.
    KeptChanging { path: String },
    /// So much was written to this data file while it was copied that the copy was given up:
    /// tried again later.
    TooMuchWritten { file: String },
    /// This data file is being copied already (a compaction): tried again later.
    Busy { file: String },
    /// Reading or writing a file or folder failed.
    Disk { path: String, error: String },
    /// Backups of a data folder aren't made here (the browser keeps no data folder).
    Unsupported,
    /// It was to be locked with the password kept for backups, and this computer's keychain
    /// hasn't it (removed there, or MailCraft can't reach the keychain).
    NoPassword,
    /// Anything else, as said in English (never expected: a name or set MailCraft didn't make).
    Other { error: String },
}

/// What a backup is locked with ([`crate::Job::BackUp`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupLock {
    /// Not locked: a plain copy.
    #[default]
    Open,
    /// Locked with the password this computer's keychain keeps for backups
    /// ([`BackupKey::Backups`]).
    Kept,
    /// Locked with this password (`mailcraft-cli backup --password-stdin`, through the window).
    Given(Secret),
}

/// The passwords of backups this computer's keychain keeps ([`crate::Job::SaveBackupPassword`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupKey {
    /// The one backups are locked with (File › Options › Data files › Backups).
    Backups,
    /// The one the backup a restore waits for is opened with at the next start.
    Restore,
}

impl BackupKey {
    /// The name it's kept under in the keychain.
    pub fn name(self) -> &'static str {
        match self {
            BackupKey::Backups => "backup-password",
            BackupKey::Restore => "backup-restore-password",
        }
    }
}

/// What a backup came to ([`crate::Event::BackedUp`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupReport {
    /// The backup's folder, when one was made.
    pub path: Option<String>,
    /// The files copied, and their bytes.
    pub files: u64,
    pub bytes: u64,
    /// What the person should know about what's in it.
    pub notes: Vec<BackupNote>,
    /// Files left out as their names aren't Unicode (`backup.json` can't name them).
    pub skipped: u64,
    /// Older backups of its set removed, and those left as they hold something no backup made.
    pub pruned: Vec<String>,
    pub left: Vec<String>,
    /// Stopped before it was made: nothing of it is left.
    pub cancelled: bool,
    pub error: Option<BackupFailure>,
}

/// A backup another program on this computer asks the open window to make (`mailcraft-cli
/// backup`, which can't copy the data files as each was at one moment while the window writes
/// them). Folders are full paths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "camelCase")]
pub enum BackupAsk {
    /// A dated backup inside `folder`, there already, keeping the newest `keep` of the data
    /// folder's set there (the schedule's number when none is given).
    Into { folder: String, keep: Option<u32> },
    /// A backup filling `folder`, which has to be new or empty.
    NewFolder { folder: String },
    /// The backup `backup` asks for, locked with `password` (never another locked one). A
    /// MailCraft older than this one doesn't know it, so never makes it unlocked.
    Locked { backup: Box<BackupAsk>, password: Secret },
}

impl BackupAsk {
    /// The folder it names.
    pub fn folder(&self) -> &str {
        match self {
            BackupAsk::Into { folder, .. } | BackupAsk::NewFolder { folder } => folder,
            BackupAsk::Locked { backup, .. } => backup.folder(),
        }
    }

    /// The backup asked for, and the password it's locked with: `None` for a locked one in a
    /// locked one, which MailCraft never asks for.
    pub fn unlocked(&self) -> Option<(&BackupAsk, Option<&Secret>)> {
        match self {
            BackupAsk::Locked { backup, password } => (!matches!(**backup, BackupAsk::Locked { .. })).then_some((&**backup, Some(password))),
            plain => Some((plain, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::{Event, Job, Work};

    fn round_trip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(v: &T) {
        let text = serde_json::to_string(v).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
    }

    #[test]
    fn backup_jobs_and_events_round_trip() {
        let j = Job::BackUp {
            folder: "/Volumes/Backups".into(),
            name: "MailCraft backup 2026-12-09 0300".into(),
            keep: 7,
            set: "3f2a-91".into(),
            scheduled: true,
            new_folder: false,
            lock: BackupLock::Open,
        };
        round_trip(&j);
        // A job from before `new_folder` reads as a dated backup, and one from before `lock` as
        // an open one.
        let mut before = serde_json::to_value(&j).unwrap();
        before.as_object_mut().unwrap().remove("new_folder");
        before.as_object_mut().unwrap().remove("lock");
        assert_eq!(serde_json::from_value::<Job>(before).unwrap(), j);
        for lock in [BackupLock::Kept, BackupLock::Given(Secret("pw".into()))] {
            let mut locked = serde_json::to_value(&j).unwrap();
            locked["lock"] = serde_json::to_value(&lock).unwrap();
            let locked: Job = serde_json::from_value(locked).unwrap();
            assert!(matches!(&locked, Job::BackUp { lock: l, .. } if *l == lock));
            round_trip(&locked);
        }
        for key in [BackupKey::Backups, BackupKey::Restore] {
            round_trip(&Job::SaveBackupPassword { key, password: Some(Secret("pw".into())) });
            round_trip(&Event::BackupPasswordSaved { key, error: Some("no keychain".into()) });
        }
        assert_eq!(Job::SaveBackupPassword { key: BackupKey::Backups, password: None }.account(), "");
        assert!(!format!("{:?}", Job::SaveBackupPassword { key: BackupKey::Restore, password: Some(Secret("hunter2".into())) }).contains("hunter2"));
        round_trip(&Job::BackUp {
            folder: "/Volumes/Backups/today".into(),
            name: String::new(),
            keep: 1,
            set: "3f2a-91".into(),
            scheduled: false,
            new_folder: true,
            lock: BackupLock::Open,
        });
        assert_eq!(serde_json::to_value(&j).unwrap()["job"], "backUp");
        assert_eq!(j.account(), "", "not an account's: one runs for every account");
        round_trip(&Job::StopBackup);
        assert_eq!(Job::StopBackup.account(), "");

        let work = Work { done: 3, total: 9, bytes_done: 1 << 20, bytes_total: 46 << 30 };
        for phase in [BackupPhase::Measuring, BackupPhase::Copying, BackupPhase::Finishing, BackupPhase::Pruning] {
            round_trip(&Event::BackingUp { phase, work });
        }

        let failures = [
            BackupFailure::FolderMissing { folder: "/Volumes/Backups".into() },
            BackupFailure::InsideDataFolder,
            BackupFailure::NoRoom { needs: 46 << 30, free: 12 << 30 },
            BackupFailure::NotPermitted { path: "/Users/a/Documents".into() },
            BackupFailure::KeptChanging { path: "settings/accounts.json".into() },
            BackupFailure::TooMuchWritten { file: "a1.mailcraft".into() },
            BackupFailure::Busy { file: "a1.mailcraft".into() },
            BackupFailure::Disk { path: "/Volumes/Backups".into(), error: "read-only file system".into() },
            BackupFailure::Unsupported,
            BackupFailure::NoPassword,
            BackupFailure::Other { error: "not a backup's name".into() },
        ];
        for error in failures {
            round_trip(&Event::BackedUp { report: Box::new(BackupReport { error: Some(error), ..BackupReport::default() }) });
        }
        let notes = vec![
            BackupNote::UnmarkedStore,
            BackupNote::StoreAsFiles,
            BackupNote::StoreBackupBehind,
            BackupNote::StoreBackupNotYet,
            BackupNote::DamagedCopiedWhole("a1.mailcraft".into()),
            BackupNote::AccountGone("a2.mailcraft".into()),
            BackupNote::KeptElsewhere("archive.mailcraft".into()),
        ];
        let report = BackupReport {
            path: Some("/Volumes/Backups/MailCraft backup 2026-12-09 0300".into()),
            files: 12,
            bytes: 3 << 30,
            notes,
            skipped: 1,
            pruned: vec!["/Volumes/Backups/MailCraft backup 2026-12-01 0300".into()],
            left: vec!["/Volumes/Backups/MailCraft backup 2026-11-30 0300".into()],
            cancelled: false,
            error: None,
        };
        round_trip(&Event::BackedUp { report: Box::new(report) });
        round_trip(&Event::BackedUp { report: Box::new(BackupReport { cancelled: true, ..BackupReport::default() }) });
    }

    #[test]
    fn backup_asks_round_trip() {
        let into = BackupAsk::Into { folder: "/Volumes/Backups".into(), keep: Some(7) };
        round_trip(&into);
        assert_eq!(serde_json::to_value(&into).unwrap()["ask"], "into");
        round_trip(&BackupAsk::Into { folder: "/Volumes/Backups".into(), keep: None });
        let new = BackupAsk::NewFolder { folder: "/Volumes/Backups/today".into() };
        round_trip(&new);
        assert_eq!(serde_json::to_value(&new).unwrap()["ask"], "newFolder");
        let locked = BackupAsk::Locked { backup: Box::new(into.clone()), password: Secret("pw".into()) };
        round_trip(&locked);
        assert_eq!(locked.folder(), "/Volumes/Backups");
        assert_eq!(locked.unlocked(), Some((&into, Some(&Secret("pw".into())))));
        assert!(!format!("{locked:?}").contains("\"pw\""));
        let twice = BackupAsk::Locked { backup: Box::new(locked), password: Secret("pw".into()) };
        assert_eq!(twice.unlocked(), None, "never a locked one in a locked one");
        assert_eq!(new.unlocked(), Some((&new, None)));
    }

    #[test]
    fn a_report_reads_with_fields_missing_or_unknown() {
        // An older or newer side's report: what's missing is its default, what's unknown is left.
        let r: BackupReport = serde_json::from_str(r#"{"files":2,"newerField":1}"#).unwrap();
        assert_eq!(r, BackupReport { files: 2, ..BackupReport::default() });
        assert_eq!(serde_json::from_str::<BackupPhase>(r#""pruning""#).unwrap(), BackupPhase::Pruning);
        let f: BackupFailure = serde_json::from_str(r#"{"failure":"noRoom","needs":5,"free":1}"#).unwrap();
        assert_eq!(f, BackupFailure::NoRoom { needs: 5, free: 1 });
    }
}
