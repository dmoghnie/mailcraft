//! What work in the background is doing, for the window's Options to say: `background.json` in
//! the data folder, written by the background process as it starts working or waits, and after
//! its passes (at most every [`WRITE_EVERY`]). Its process, version, mode and times; nothing of
//! the mail, nor an automation's name (automations are kept sealed). Left out of backups, as the
//! agents' connection file is, and read capped: a damaged or foreign file reads as none.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The file's name in the data folder.
pub(crate) const FILE: &str = "background.json";
/// How often a working process writes its last pass at most.
pub(crate) const WRITE_EVERY: Duration = Duration::from_secs(60);
/// The longest file read.
const MOST: u64 = 16 << 10;

/// What the background process is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Mode {
    /// It has the data folder, and works.
    #[default]
    Working,
    /// The window (or the CLI) has the data folder: it waits, holding nothing.
    Waiting,
}

/// `background.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Status {
    pub(crate) pid: u32,
    pub(crate) version: String,
    pub(crate) mode: Mode,
    /// When it began this mode (seconds since 1970, UTC).
    pub(crate) since: i64,
    /// When it last worked through what was due.
    pub(crate) last_pass: Option<i64>,
    /// When an automation last ran in it.
    pub(crate) last_automation: Option<i64>,
}

/// Now, in seconds since 1970 (UTC).
pub(crate) fn now() -> i64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    i64::try_from(secs).unwrap_or(i64::MAX)
}

/// The status file of the data folder `root`.
pub(crate) fn path(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// The status in the data folder `root`: none when there's none, or it can't be read.
pub(crate) fn read(root: &Path) -> Option<Status> {
    let mut text = String::new();
    std::fs::File::open(path(root)).ok()?.take(MOST).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// The status written in the data folder `root` (whole or not at all); failing, it's logged.
pub(crate) fn write(root: &Path, status: &Status) {
    let written = serde_json::to_vec_pretty(status)
        .map_err(|e| e.to_string())
        .and_then(|bytes| mailcraft_engine::store::write_atomic(&path(root), &bytes).map_err(|e| e.to_string()));
    if let Err(e) = written {
        log::warn!("background work: its status couldn't be written: {e}");
    }
}

/// This process beginning `mode` in the data folder `root`: its times from before kept.
pub(crate) fn begin(root: &Path, mode: Mode) -> Status {
    let before = read(root).unwrap_or_default();
    let status = Status {
        pid: std::process::id(),
        version: mailcraft_engine::version_line("mailcraft"),
        mode,
        since: now(),
        last_pass: before.last_pass,
        last_automation: before.last_automation,
    };
    write(root, &status);
    status
}
