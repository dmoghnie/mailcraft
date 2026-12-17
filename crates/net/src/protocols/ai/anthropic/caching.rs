//! Anthropic's prompt caching: where a question is marked (`cache_control`) for the server to
//! keep what came before the mark, and read it back the next time a question begins the same.
//! An assistant's step sends the whole chat again; read from the cache, its start costs a
//! tenth or less of the input price, and comes back sooner.
//!
//! Two marks at most of the four the API takes: one at the end of what every question of a kind
//! shares (the instructions, or the tools where there are none), and one at the end of a chat
//! that goes on (more than one turn, or tools to call), which the next step's question reads
//! back from. A single question with no tools ends in what's asked once (a message triaged, a
//! draft rewritten): marking it would pay to write what's never read. The marks sit on the same
//! blocks for the same chat, and the rest of the request is built the same each time (the
//! engine keeps the chat's start byte for byte), so a step's question begins as the last one's.
//! The marks are placed explicitly rather than by the top-level `cache_control`, which some
//! servers speaking this format, and older models on some clouds, refuse.

use serde_json::{Value, json};

use mailcraft_model::AiChat;

/// The blocks a mark may go on, of those MailCraft sends: not thinking, which can't carry one.
const MARKABLE: [&str; 4] = ["text", "image", "tool_use", "tool_result"];

/// The mark: the default five minutes, which every read renews; an assistant's steps come far
/// sooner than that, and an hour's mark costs twice as much to write.
fn mark_value() -> Value {
    json!({"type": "ephemeral"})
}

/// `body` (a request as [`super::request`] builds it, its system prompt as blocks) marked for
/// caching, as the module says.
pub(super) fn mark(body: &mut Value, chat: &AiChat) {
    let shared = match body.get_mut("system").and_then(Value::as_array_mut) {
        Some(system) => system.last_mut(),
        None => body.get_mut("tools").and_then(Value::as_array_mut).and_then(|t| t.last_mut()),
    };
    if let Some(block) = shared {
        block["cache_control"] = mark_value();
    }
    if chat.turns.len() < 2 && chat.tools.is_empty() {
        return;
    }
    let last = body.get_mut("messages").and_then(Value::as_array_mut).and_then(|m| m.last_mut());
    let blocks = last.and_then(|m| m.get_mut("content")).and_then(Value::as_array_mut);
    let markable = blocks.and_then(|b| b.iter_mut().rev().find(|b| b.get("type").and_then(Value::as_str).is_some_and(|t| MARKABLE.contains(&t))));
    if let Some(block) = markable {
        block["cache_control"] = mark_value();
    }
}

/// `v` without its marks: what the server compares, a step to the next.
#[cfg(test)]
pub(crate) fn unmarked(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| k.as_str() != "cache_control").map(|(k, v)| (k.clone(), unmarked(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(unmarked).collect()),
        other => other.clone(),
    }
}
