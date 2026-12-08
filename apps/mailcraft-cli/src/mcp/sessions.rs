//! Ending an agent session as an MCP tool: it asks the open window's `agents.sessionEnd`, which
//! waits for the person's answer. It can't be undone: the session's credential stops working,
//! and the tasks it holds are offered again at once.
use serde_json::{Value, json};

/// The tool, and the window's method it asks.
pub(super) const END: (&str, &str) = ("end_agent_session", "agents.sessionEnd");

/// The tool's definition, as MCP lists it.
pub(super) fn list() -> Vec<Value> {
    let (name, title) = (END.0, "End an agent session");
    vec![json!({
        "name": name,
        "title": title,
        "description": "Ask to end your session when its work is done or abandoned. MailCraft asks the user first. Once it ends, the tasks it holds are offered again at once, to anyone if they were offered to your session alone (each one's history says its claimer's session ended, and its offerer is told with a task.ended.<id> event), and its credential works no more: nothing can be read or changed with it again. What it made stays. Returns the tasks given back.",
        "inputSchema": {"type":"object","properties":{
            "session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36}
        },"required":["session","credential"],"additionalProperties":false},
        "annotations": {"title": title, "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false}
    })]
}
