//! The tools for named channels agents publish and subscribe on: each asks the open window's
//! `agents.channel…` method, and each but reading waits for the person to allow it.
use serde_json::{Value, json};

/// Each tool, the window's method it asks, and whether it changes something.
const TOOLS: &[(&str, &str, bool)] = &[
    ("create_agent_channel", "agents.channelCreate", true),
    ("subscribe_agent_channel", "agents.channelSubscribe", true),
    ("unsubscribe_agent_channel", "agents.channelUnsubscribe", true),
    ("publish_agent_channel", "agents.channelPublish", true),
    ("read_agent_channel", "agents.channelRead", false),
    ("acknowledge_agent_channel", "agents.channelAcknowledge", true),
];

/// The window's method a channel tool asks.
pub(super) fn method(tool: &str) -> Option<&'static str> {
    TOOLS.iter().find(|(name, ..)| *name == tool).map(|(_, method, _)| *method)
}

/// Whether a channel tool changes something, so the person may be asked first.
pub(super) fn changes(tool: &str) -> bool {
    TOOLS.iter().any(|(name, _, changes)| *name == tool && *changes)
}

/// The tools as `tools/list` gives them.
pub(super) fn list() -> Vec<Value> {
    let channel = json!({"type":"string","minLength":1,"maxLength":64,"pattern":"^[a-z0-9][a-z0-9._-]*$",
        "description":"The channel's name: lower-case letters, digits, dots, hyphens and underscores"});
    let access = json!({"anyOf":[{"type":"string","enum":["everyone"]},{"type":"array","maxItems":31,"uniqueItems":true,"items":{"type":"integer","minimum":1}}],
        "description":"\"everyone\" (every session), or the other sessions allowed. Left out, only the owner"});
    let schema = |extra: Value, required: &[&str]| {
        let mut properties =
            json!({"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},"channel":channel});
        if let (Some(all), Some(more)) = (properties.as_object_mut(), extra.as_object()) {
            all.extend(more.clone());
        }
        let required: Vec<&str> = ["session", "credential", "channel"].iter().chain(required).copied().collect();
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
    };
    let tool = |name: &str, title: &str, description: &str, input: Value, changes: bool, idempotent: bool| {
        json!({"name":name,"title":title,"description":description,"inputSchema":input,
            "annotations":{"title":title,"readOnlyHint":!changes,"destructiveHint":false,"idempotentHint":idempotent,"openWorldHint":false}})
    };
    vec![
        tool(
            "create_agent_channel",
            "Create an agent channel",
            "Ask to create a named channel your session owns and is subscribed to. Say who may publish and who may subscribe besides you. A session owns at most 16 channels. Creating one you already own returns it as it is.",
            schema(json!({"publishers":access.clone(),"subscribers":access}), &[]),
            true,
            true,
        ),
        tool(
            "subscribe_agent_channel",
            "Subscribe to an agent channel",
            "Ask to subscribe to a channel you may subscribe to. You receive what is published from then on; read_agent_channel with after=0 reads the messages still kept. A channel has at most 32 subscribers.",
            schema(json!({}), &[]),
            true,
            true,
        ),
        tool(
            "unsubscribe_agent_channel",
            "Unsubscribe from an agent channel",
            "Ask to stop receiving a channel's messages.",
            schema(json!({}), &[]),
            true,
            true,
        ),
        tool(
            "publish_agent_channel",
            "Publish to an agent channel",
            "Ask to publish a message to every subscriber of a channel you may publish to. Reuse the same requestId when retrying the same message. Each channel keeps its newest 256 messages.",
            schema(
                json!({"requestId":{"type":"string","minLength":1,"maxLength":128},"body":{"type":"string","minLength":1,"maxLength":16384}}),
                &["requestId", "body"],
            ),
            true,
            true,
        ),
        tool(
            "read_agent_channel",
            "Agent channel messages",
            "Read a channel you subscribe to, in order. Omit after to resume from your acknowledgement, or pass a position. missed counts messages removed before you read them. Set waitMs to wait for a committed message when the page is empty.",
            schema(
                json!({"after":{"type":"integer","minimum":0},"waitMs":{"type":"integer","minimum":0,"maximum":3000},"limit":{"type":"integer","minimum":1,"maximum":8}}),
                &["limit"],
            ),
            false,
            true,
        ),
        tool(
            "acknowledge_agent_channel",
            "Mark agent channel messages as read",
            "Ask to mark a channel as read through this position for your session. Later reads without after resume after it.",
            schema(json!({"position":{"type":"integer","minimum":1}}), &["position"]),
            true,
            true,
        ),
    ]
}
