//! Ending an agent session as an MCP tool: it asks the open window's `agents.sessionEnd`, which
//! waits for the person's answer. It can't be undone: the session's credential stops working,
//! the tasks it holds are offered again at once, its open offers are withdrawn, what was offered
//! to it alone goes back, and it leaves its conversations and channels.
use serde_json::{Value, json};

/// The tool, and the window's method it asks.
pub(super) const END: (&str, &str) = ("end_agent_session", "agents.sessionEnd");

/// The tool's definition, as MCP lists it.
pub(super) fn list() -> Vec<Value> {
    let (name, title) = (END.0, "End an agent session");
    vec![json!({
        "name": name,
        "title": title,
        "description": "Ask to end your session when its work is done or abandoned. MailCraft asks the user first. Once it ends, the tasks it holds are offered again at once, to anyone if they were offered to your session alone (each one's history says its claimer's session ended, and its offerer is told with a task.ended.<id> event); the tasks you offered that no one has claimed are withdrawn; a task offered to your session alone that you hadn't claimed goes back to whoever offered it (told with task.ended.<id>), or to anyone if they have ended too; and your session leaves its conversations and channels, where what it posted stays. Its credential works no more: nothing can be read or changed with it again. What it made stays, but its scratch tables are dropped 30 days after it ended unless the user keeps them. Returns the tasks given back (freed), withdrawn and returned, and the conversations left.",
        "inputSchema": {"type":"object","properties":{
            "session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36}
        },"required":["session","credential"],"additionalProperties":false},
        "annotations": {"title": title, "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false}
    })]
}
