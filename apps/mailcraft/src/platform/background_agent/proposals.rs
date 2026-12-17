//! What automations proposed while MailCraft was closed, waiting for the window: the changes
//! themselves are in their chats, sealed, and show under Waiting for you in MailCraft's AI; this
//! is only the note that they came (`background-proposals.json`: each chat's id, how many
//! changes, and when; no name or content), which the background process adds to as its
//! automations end, and the window takes as it opens, to tell the person once of those that
//! still wait (some may have been approved from their notifications meanwhile).

use std::io::Read;
use std::path::{Path, PathBuf};

use mailcraft_engine::{AutomationReport, ReportSaid};
use serde::{Deserialize, Serialize};

/// The file's name in the data folder.
pub(crate) const FILE: &str = "background-proposals.json";
/// The most kept: the newest.
const MOST: usize = 64;
/// The longest file read.
const MOST_BYTES: u64 = 64 << 10;

/// An automation's run that proposed changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Proposed {
    pub(crate) chat: String,
    pub(crate) changes: usize,
    pub(crate) at: i64,
}

fn path(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// What's noted in `root`: none when there's nothing, or it can't be read.
fn read(root: &Path) -> Vec<Proposed> {
    let mut text = String::new();
    let read = std::fs::File::open(path(root)).and_then(|f| f.take(MOST_BYTES).read_to_string(&mut text));
    if read.is_err() {
        return Vec::new();
    }
    serde_json::from_str::<Vec<Proposed>>(&text).map(|mut list| list.split_off(list.len().saturating_sub(MOST))).unwrap_or_default()
}

/// The runs among `reports` that proposed changes, noted in `root` at `at`.
pub(crate) fn note(root: &Path, reports: &[AutomationReport], at: i64) {
    let new: Vec<Proposed> = reports
        .iter()
        .filter_map(|r| match (&r.chat, &r.said) {
            (Some(chat), ReportSaid::Proposes(n)) if *n > 0 => Some(Proposed { chat: chat.clone(), changes: *n, at }),
            _ => None,
        })
        .collect();
    if new.is_empty() {
        return;
    }
    let mut list = read(root);
    list.extend(new);
    let list = list.split_off(list.len().saturating_sub(MOST));
    let written = serde_json::to_vec(&list)
        .map_err(|e| e.to_string())
        .and_then(|bytes| mailcraft_engine::store::write_atomic(&path(root), &bytes).map_err(|e| e.to_string()));
    if let Err(e) = written {
        log::warn!("background work: what automations proposed couldn't be noted: {e}");
    }
}

/// What's noted in `root`, taken (the note goes): by chat, how many changes.
pub(crate) fn take(root: &Path) -> Vec<(String, usize)> {
    let list = read(root);
    if let Err(e) = std::fs::remove_file(path(root))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("what automations proposed while MailCraft was closed stays noted: {e}");
    }
    list.into_iter().map(|p| (p.chat, p.changes)).collect()
}
