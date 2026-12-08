//! Decode the logical backup envelope before any database work.
use serde_json::{Map, Value};

pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;

/// The envelope written now. It records the schema version its tables were taken at.
pub(super) const FORMAT: &str = "mailcraft-agent-store-v2";
/// The first envelope, written before backups recorded a version: its tables are at version 1.
const FIRST_FORMAT: &str = "mailcraft-agent-store-v1";

// Parent rows precede their children. Each tuple says whether the table has an identity named id.
pub(super) const TABLES: &[(&str, bool)] = &[
    ("agent_sessions", true),
    ("agent_events", true),
    ("agent_memories", true),
    ("agent_conversations", true),
    ("agent_channels", false),
    ("agent_channel_grants", false),
    ("agent_conversation_members", false),
    ("agent_messages", true),
    ("agent_scratch_limits", false),
    ("agent_scratch", false),
    ("agent_tasks", true),
    ("agent_task_events", true),
    ("agent_task_replies", true),
    ("agent_script_drafts", true),
    ("agent_script_shares", false),
    ("agent_script_reviews", true),
    ("agent_table_shares", false),
    ("agent_hub_deals", true),
    ("agent_hub_links", true),
];

/// The schema version, the tables as written and their checksum. The tables may be at an older
/// version than this build's; `complete` checks them once they have been brought forward.
pub(super) fn decode(bytes: &[u8]) -> Option<(i32, Map<String, Value>, String)> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut archive: Value = serde_json::from_slice(bytes).ok()?;
    let schema = match archive.get("format")?.as_str()? {
        FIRST_FORMAT if archive.get("schema").is_none() => 1,
        FORMAT => i32::try_from(archive.get("schema")?.as_i64()?).ok().filter(|version| *version >= 1)?,
        _ => return None,
    };
    let sha256 = archive.get("sha256")?.as_str()?;
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()) {
        return None;
    }
    let sha256 = sha256.to_owned();
    let Value::Object(tables) = archive.get_mut("tables")?.take() else { return None };
    if !tables.values().all(|rows| rows.as_array().is_some_and(|rows| rows.iter().all(Value::is_object))) {
        return None;
    }
    Some((schema, tables, sha256))
}

/// Whether the tables are exactly this build's, with the one row of limits.
pub(super) fn complete(tables: &Map<String, Value>) -> bool {
    tables.len() == TABLES.len()
        && TABLES
            .iter()
            .all(|&(name, _)| tables.get(name).and_then(Value::as_array).is_some_and(|rows| name != "agent_scratch_limits" || rows.len() == 1))
}
