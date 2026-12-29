//! The record's rows as they're kept (`ai-log.json`), each with its number. And the file the
//! activity history of outside agents was kept in, removed from a data folder that still has
//! it: what agents did is one record now (`crate::agents::record`, File › Info).
use super::*;

/// The retired activity history's file in the data folder: nothing reads or writes it.
const RETIRED_ACTIVITY_DOC: &str = "agent-activity.json";

/// Old ai-log files contain just the flattened entry. Assign these rows IDs in their original order.
#[derive(Deserialize)]
pub(super) struct SavedEntry {
    #[serde(default)]
    pub(super) sequence: Option<u64>,
    #[serde(flatten)]
    pub(super) entry: AiLogEntry,
}

#[derive(Serialize)]
pub(super) struct EntryRef<'a> {
    pub(super) sequence: u64,
    #[serde(flatten)]
    pub(super) entry: &'a AiLogEntry,
}

pub(super) fn sequence(saved: Option<u64>, next: u64) -> u64 {
    saved.filter(|id| *id >= next && *id < i64::MAX as u64).unwrap_or(next)
}

impl Session {
    /// The retired activity history removed from the data folder, as it's opened: that file
    /// alone, and one not there is no matter. One that can't be removed stays, said in the log:
    /// nothing reads it.
    pub(crate) fn forget_agent_activity(&self) {
        if let Some(store) = &self.store
            && let Err(e) = store.remove_doc(RETIRED_ACTIVITY_DOC)
        {
            log::warn!("the retired activity history of AI agents couldn't be removed: {e}");
        }
    }
}
