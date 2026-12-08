//! An agent's change to the task board, checked before the person is asked about it. What the
//! asking window shows leaves the credential out. Claiming a task gives nothing more: each
//! change a claimer makes is asked about as any agent's is, but for keeping or giving back the
//! claim itself, which never reaches the window (`TASK_HOLDS`).
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
use serde_json::{Value, json};

/// The largest title, in characters, and body, result or reply, in bytes: the store's bounds.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
const TITLE_CHARS: usize = 200;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
const TEXT_BYTES: usize = 16_384;

/// What the person is asked to allow, in words (translated where it's shown).
pub(super) fn label(method: &str) -> Option<&'static str> {
    Some(match method {
        "agents.taskOffer" => "Offer an agent task",
        "agents.taskClaim" => "Claim an agent task",
        "agents.taskFinish" => "Finish an agent task",
        "agents.taskReply" => "Reply on an agent task",
        "agents.taskWithdraw" => "Withdraw an agent task",
        _ => return None,
    })
}

/// The params the asking window shows for `method`, or why they can't be asked about.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(super) fn shown(method: &str, params: &Value) -> Result<Value, &'static str> {
    let positive = |key: &str| params[key].as_i64().filter(|id| *id > 0);
    let optional = |key: &str| match params.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(_) => positive(key).map(Some).ok_or("invalid task parameters"),
    };
    let text = |key: &str, empty: bool| match params.get(key).filter(|v| !v.is_null()) {
        None if empty => Ok(""),
        Some(Value::String(s)) if s.len() <= TEXT_BYTES && (empty || !s.is_empty()) => Ok(s.as_str()),
        _ => Err("invalid task parameters"),
    };
    let lease = || match params.get("leaseSeconds").filter(|v| !v.is_null()) {
        None => Ok(Value::Null),
        Some(v) => v.as_i64().filter(|n| (5..=3600).contains(n)).map(Value::from).ok_or("invalid task parameters"),
    };
    let session = positive("session").ok_or("invalid task parameters")?;
    if params["credential"].as_str().is_none_or(|c| c.len() != 36) {
        return Err("invalid task parameters");
    }
    match method {
        "agents.taskOffer" => {
            let title = params["title"].as_str().map(str::trim).unwrap_or_default();
            if title.is_empty() || title.chars().count() > TITLE_CHARS || title.chars().any(char::is_control) {
                return Err("invalid task title");
            }
            let (for_session, for_conversation) = (optional("forSession")?, optional("forConversation")?);
            if for_session.is_some() && for_conversation.is_some() || for_session == Some(session) {
                return Err("invalid task target");
            }
            Ok(json!({"session":session,"title":title,"body":text("body", true)?,"forSession":for_session,
                "forConversation":for_conversation,"conversation":optional("conversation")?,"parent":optional("parent")?}))
        }
        "agents.taskClaim" => Ok(json!({"session":session,"task":positive("task").ok_or("invalid task parameters")?,"leaseSeconds":lease()?})),
        "agents.taskWithdraw" => Ok(json!({"session":session,"task":positive("task").ok_or("invalid task parameters")?})),
        "agents.taskFinish" => {
            let outcome = params["outcome"].as_str().filter(|o| matches!(*o, "done" | "failed")).ok_or("invalid task outcome")?;
            Ok(json!({"session":session,"task":positive("task").ok_or("invalid task parameters")?,"outcome":outcome,"result":text("result", true)?}))
        }
        "agents.taskReply" => Ok(json!({"session":session,"task":positive("task").ok_or("invalid task parameters")?,"body":text("body", false)?})),
        _ => Err("unknown task method"),
    }
}
