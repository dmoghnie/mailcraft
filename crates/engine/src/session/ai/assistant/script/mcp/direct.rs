//! The MCP servers' tools as the chat's own tools, not only a script's (a small model writes
//! poor Rhai): `find_tools` finds them, ranked ([`super::found`]), and `call_mcp_tool` calls one,
//! for any model, scripts or not. The same rules as a script's calls: only a server every
//! account the model reads lets its mail go to ([`Session::mcp_usable`]); a tool that says it
//! changes nothing is called at once, the chat waiting for its answer; one that may change
//! something is proposed, and called once the person approves it (`mcp_approve`), never while
//! the chat follows a skill that only reads. Each call is recorded as a script's is.

use mailcraft_model::{AiTool, AiToolCall};

use super::*;

/// The tool that calls an MCP server's tool.
pub(in crate::session::ai::assistant) const CALL_MCP_TOOL: &str = "call_mcp_tool";

/// `find_tools` and `call_mcp_tool`, for a model that may call `servers`; none without one.
pub(in crate::session::ai::assistant) fn direct_tools(servers: &[String]) -> Vec<AiTool> {
    if servers.is_empty() {
        return Vec::new();
    }
    vec![
        AiTool {
            name: FIND_TOOLS.into(),
            description: format!(
                "Find tools of the MCP servers the person added ({}), by words of what you need, the best first: each one's server, name, what it does, whether it may change something, and its args (a JSON Schema). With no query, the tools as listed, at most {FOUND_MOST} (say what you need to find the others). Example: {{\"query\": \"search the web\"}}.",
                servers.join(", ")
            ),
            schema: json!({"type": "object", "properties": {
                "query": {"type": "string", "description": "Words of what the tool should do"}}, "additionalProperties": false}),
        },
        AiTool {
            name: CALL_MCP_TOOL.into(),
            description: "Call a tool find_tools found, with args as its schema says. One the person always allows runs at once and gives what the server answered; any other is proposed, and the person approves it first. Example: {\"server\": \"notes\", \"tool\": \"find_note\", \"args\": {\"words\": \"storyboard\"}}.".into(),
            schema: json!({"type": "object", "properties": {
                "server": {"type": "string", "description": "The server's name, as find_tools gave it"},
                "tool": {"type": "string", "description": "The tool's name, as find_tools gave it"},
                "args": {"type": "object", "description": "What it takes, as its args schema says ({} for nothing)"}},
                "required": ["server", "tool", "args"], "additionalProperties": false}),
        },
    ]
}

impl Session {
    /// The names of the MCP servers `profile` may call, scripts or not.
    pub(in crate::session::ai::assistant) fn mcp_server_names(&self, profile: &AiProfile) -> Vec<String> {
        self.mcp_usable(profile).iter().map(|m| m.name.clone()).collect()
    }

    /// `call_mcp_tool` in `chat`: a tool the person always allows called, the call waiting for
    /// its answer; any other proposed; or why it can't be called.
    pub(in crate::session::ai::assistant) fn tool_call_mcp(&mut self, chat: &Chat, profile: &AiProfile, call: &AiToolCall) -> Outcome {
        let named = |k: &str| call.input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        let (server, tool) = (named("server"), named("tool"));
        let what = phrase!(
            "Call {tool} on {server}",
            tool = tool.chars().take(64).collect::<String>(),
            server = server.chars().take(40).collect::<String>()
        );
        let args = call.input.get("args").cloned().unwrap_or_else(|| json!({}));
        let (m, listed) = match self.mcp_refused(profile, 0, &server, &tool, &args) {
            Ok(found) => found,
            Err(why) => return Outcome::failed(&what, why),
        };
        if self.mcp_unasked(chat, &m, &listed) {
            let id = self.mcp_call(&m, &tool, args, chat.accounts.clone());
            self.ai.assistant.mcp_reads.insert(id, (chat.id.clone(), call.id.clone()));
            return Outcome::Scripting { what };
        }
        if chat.started_by_mail {
            return Outcome::failed(&what, super::trust_said_mail(&tool));
        }
        // A tool the server itself says may change something is no reading: not under a skill
        // that only reads, even asked.
        if !listed.read_only
            && let Some(whose) = self.reads_only_whose(chat)
        {
            return Outcome::failed(&what, format!("{tool} may change something, and {whose}"));
        }
        // Asked with where the call goes: the server's program, or its address's host.
        let what = phrase!("Call {tool} on {server}", tool = tool.chars().take(64).collect::<String>(), server = super::trust::server_said(&m));
        Outcome::Proposed { what: phrase!("{call}: {args}", call = what, args = cut(&args.to_string(), ARGS_SHOWN)), messages: Vec::new() }
    }

    /// What the server answered call `call` of chat `id`, a tool that changes nothing: read,
    /// or why not; and the chat goes on once nothing else waits.
    pub(super) fn read_mcp_came(&mut self, id: &str, call: &str, came: Result<Value, String>) {
        let Ok(mut chat) = self.take_chat(id) else { return };
        if let Some(r) = chat.run_mut(call).filter(|r| r.state == RunState::Waiting) {
            (r.state, r.result) = match came {
                Ok(value) => (RunState::Ran, cut(text_of(&value).trim(), VALUE_MOST)),
                Err(e) => (RunState::Failed, format!("the MCP server couldn't answer: {e}")),
            };
        }
        self.put_chat(chat);
        self.assistant_go_on(id);
    }
}
