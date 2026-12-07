//! Decode the logical backup envelope before any database work.
use serde_json::{Map, Value};

pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;

// Parent rows precede their children. Each tuple says whether the table has an identity named id.
pub(super) const TABLES: &[(&str, bool)] = &[
    ("agent_sessions", true),
    ("agent_events", true),
    ("agent_memories", true),
    ("agent_conversations", true),
    ("agent_conversation_members", false),
    ("agent_messages", true),
    ("agent_scratch_limits", false),
    ("agent_scratch", false),
];

pub(super) fn decode(bytes: &[u8]) -> Option<(Map<String, Value>, String)> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut archive: Value = serde_json::from_slice(bytes).ok()?;
    if archive.get("format")?.as_str()? != "mailcraft-agent-store-v1" {
        return None;
    }
    let sha256 = archive.get("sha256")?.as_str()?;
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()) {
        return None;
    }
    let sha256 = sha256.to_owned();
    let Value::Object(tables) = archive.get_mut("tables")?.take() else { return None };
    if tables.len() != TABLES.len() {
        return None;
    }
    for &(name, _) in TABLES {
        let rows = tables.get(name)?.as_array()?;
        if !rows.iter().all(Value::is_object) || name == "agent_scratch_limits" && rows.len() != 1 {
            return None;
        }
    }
    Some((tables, sha256))
}
