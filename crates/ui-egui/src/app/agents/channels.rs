//! An agent's requests on named channels: checked before the person is asked, and shown to them
//! without the session's credential. The agents' store checks them again, with its own rules.
use serde_json::{Value, json};

/// What the person is asked to allow, for each channel request that changes something.
pub(super) fn label(method: &str) -> Option<&'static str> {
    match method {
        "agents.channelCreate" => Some("Create an agent channel"),
        "agents.channelSubscribe" => Some("Subscribe to an agent channel"),
        "agents.channelUnsubscribe" => Some("Unsubscribe from an agent channel"),
        "agents.channelPublish" => Some("Publish to an agent channel"),
        "agents.channelAcknowledge" => Some("Mark agent channel messages as read"),
        _ => None,
    }
}

/// As the store names channels: up to 64 lower-case letters, digits, dots, hyphens and
/// underscores, starting with a letter or digit.
fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name.len() <= 64
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_'))
}

/// `"everyone"`, or up to 31 other sessions, each once: with the owner, as many as a channel's
/// subscribers.
fn valid_access(value: &Value, owner: i64) -> bool {
    match value {
        Value::String(word) => word == "everyone",
        Value::Array(ids) => {
            let ids: Option<Vec<i64>> = ids.iter().map(|v| v.as_i64().filter(|id| *id > 0 && *id != owner)).collect();
            ids.is_some_and(|ids| ids.len() <= 31 && ids.iter().collect::<std::collections::BTreeSet<_>>().len() == ids.len())
        }
        _ => false,
    }
}

/// The params the person sees, or why the request is refused before they're asked.
pub(super) fn shown(method: &str, p: &Value) -> Result<Value, String> {
    let session = p["session"].as_i64().filter(|id| *id > 0);
    let name = p["channel"].as_str().filter(|name| valid_name(name));
    let (Some(session), Some(name), true) = (session, name, p["credential"].as_str().is_some_and(|t| t.len() == 36)) else {
        return Err("invalid channel parameters".into());
    };
    let mut shown = json!({"session":session,"channel":name});
    match method {
        "agents.channelCreate" => {
            for key in ["publishers", "subscribers"] {
                match p.get(key) {
                    Some(access) if valid_access(access, session) => shown[key] = access.clone(),
                    Some(_) => return Err("invalid channel access".into()),
                    None => {}
                }
            }
        }
        "agents.channelPublish" => {
            let valid_text = |key: &str, max: usize| p[key].as_str().is_some_and(|s| !s.is_empty() && s.len() <= max);
            if !valid_text("body", 16_384) || !valid_text("requestId", 128) {
                return Err("invalid channel message".into());
            }
            shown["body"] = p["body"].clone();
        }
        "agents.channelAcknowledge" => {
            let position = p["position"].as_i64().filter(|n| *n > 0).ok_or("invalid channel position")?;
            shown["position"] = json!(position);
        }
        "agents.channelSubscribe" | "agents.channelUnsubscribe" => {}
        _ => return Err("unknown channel request".into()),
    }
    Ok(shown)
}
