//! An agent ending its own session, checked before the person is asked about it. It can't be
//! undone: the session's credential stops working and the tasks it holds go back to the board.
//! What the asking window shows leaves the credential out.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
use serde_json::{Value, json};

/// What the person is asked to allow, in words (translated where it's shown).
pub(super) fn label(method: &str) -> Option<&'static str> {
    (method == "agents.sessionEnd").then_some("End an agent session")
}

/// The params the asking window shows, or why they can't be asked about.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(super) fn shown(params: &Value) -> Result<Value, &'static str> {
    let fields = params.as_object().ok_or("invalid session parameters")?;
    if fields.keys().any(|key| key != "session" && key != "credential") {
        return Err("invalid session parameters");
    }
    let session = params["session"].as_i64().filter(|id| *id > 0).ok_or("invalid session parameters")?;
    if params["credential"].as_str().is_none_or(|c| c.len() != 36) {
        return Err("invalid session parameters");
    }
    Ok(json!({"session":session}))
}
