//! An agent's requests that change its scratch tables or share them: checked before the person
//! is asked, and shown to them with the statement in full and without the session's
//! credential. The agents' store checks them again, and PostgreSQL holds the session to its
//! own schema whatever the statement says.
use serde_json::{Value, json};

/// The longest statement the store takes.
const STATEMENT_BYTES: usize = 100_000;

/// What the person is asked to allow, for each scratch table request that changes something.
pub(super) fn label(method: &str) -> Option<&'static str> {
    match method {
        "agents.sqlExecute" => Some("Change an agent's scratch tables"),
        "agents.sqlShare" => Some("Share an agent's scratch table"),
        "agents.sqlUnshare" => Some("Stop sharing an agent's scratch table"),
        _ => None,
    }
}

/// The params the person sees, or why the request is refused before they're asked.
pub(super) fn shown(method: &str, p: &Value) -> Result<Value, String> {
    let session = p["session"].as_i64().filter(|id| *id > 0);
    let (Some(session), true) = (session, p["credential"].as_str().is_some_and(|t| t.len() == 36)) else {
        return Err("invalid scratch table parameters".into());
    };
    match method {
        "agents.sqlExecute" => {
            let sql = p["sql"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= STATEMENT_BYTES && !s.contains('\0'));
            let sql = sql.ok_or("the statement must be 1 to 100000 bytes of text")?;
            let mut shown = json!({"session":session,"sql":sql});
            if let Some(timeout) = p.get("timeoutMs") {
                shown["timeoutMs"] = json!(timeout.as_u64().filter(|ms| (1..=10_000).contains(ms)).ok_or("timeoutMs must be between 1 and 10000")?);
            }
            Ok(shown)
        }
        "agents.sqlShare" | "agents.sqlUnshare" => {
            let table = p["table"].as_str().filter(|t| !t.is_empty() && t.len() <= 63 && !t.chars().any(char::is_control));
            let table = table.ok_or("invalid table name")?;
            let id = |key: &str| p.get(key).map(|v| v.as_i64().filter(|n| *n > 0));
            match (id("withSession"), id("withConversation")) {
                (Some(Some(other)), None) => Ok(json!({"session":session,"table":table,"withSession":other})),
                (None, Some(Some(conversation))) => Ok(json!({"session":session,"table":table,"withConversation":conversation})),
                _ => Err("name exactly one of withSession and withConversation".into()),
            }
        }
        _ => Err("unknown scratch table request".into()),
    }
}
