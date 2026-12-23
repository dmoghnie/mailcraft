//! Which MCP tools are called without asking (fork issue 151). A server's own word that a tool
//! changes nothing (`readOnlyHint`) is only its say, and even a lookup sends what it's given. So
//! a tool is called unasked only where the person approved that tool, of that server, as it then
//! stood, with "Always allow this" on its card: an Always allow rule
//! ([`Allowable::McpTool`]), listed and forgotten in AI settings › Always allowed. Any other call
//! is proposed, and the person approves it first. Never in a run arriving mail started, which
//! uses no Always allow rule and has nobody to ask; nor while Always allow is paused.
use sha2::Digest;

use super::*;
use crate::allowing::{self, Allowable, Offer, Why};

/// The bytes of a shape's fingerprint kept, as hex: enough that two tools never share one.
const SHAPE_BYTES: usize = 16;

/// What `tool` of `server` is, for a rule: where the server is and what the tool says it takes.
/// A server pointed elsewhere, or a tool taking something else, gives another.
pub(in crate::session::ai::assistant) fn shape(server: &McpServer, tool: &McpTool) -> String {
    let said = json!({"target": server.target, "tool": tool.name, "schema": tool.schema});
    let digest = sha2::Sha256::digest(serde_json::to_vec(&said).unwrap_or_default());
    digest.iter().take(SHAPE_BYTES).map(|b| format!("{b:02x}")).collect()
}

/// The longest program name or host said of a server, in characters.
const WHERE_MOST: usize = 60;

/// `server` as a call's card names it before it's approved: its name, and where a call to it
/// goes: the program it is (by its file's name), or the host of its address. Never an
/// address's path or query, nor what a program is given.
pub(super) fn server_said(server: &McpServer) -> String {
    let goes = match &server.target {
        mailcraft_model::McpTarget::Program { command, .. } => command.rsplit(['/', '\\']).next().unwrap_or_default().to_string(),
        mailcraft_model::McpTarget::Web { url, .. } => {
            let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            host.rsplit_once('@').map_or(host, |(_, host)| host).to_string()
        }
    };
    let goes: String = goes.chars().filter(|c| !c.is_control()).take(WHERE_MOST).collect();
    let name: String = server.name.chars().take(40).collect();
    if goes.trim().is_empty() { name } else { format!("{name} ({goes})") }
}

impl Session {
    /// Why `chat` asks before it calls `tool` of `server`; none when a rule of the person's
    /// lets it be called unasked.
    pub(in crate::session::ai::assistant) fn mcp_asked_why(&self, chat: &Chat, server: &McpServer, tool: &McpTool) -> Option<Why> {
        if self.prefs.ai.always_paused {
            return Some(Why::Paused);
        }
        if chat.started_by_mail {
            return Some(Why::StartedByMail);
        }
        let shape = shape(server, tool);
        let accounts: std::collections::BTreeSet<String> = chat.accounts.iter().cloned().collect();
        let covered = allowing::tool_covered(&self.prefs.ai.always, (&server.id, &tool.name, &shape), &accounts, &self.allow_sources(chat));
        covered.is_none().then_some(Why::NoRule)
    }

    /// Whether `chat` calls `tool` of `server` without asking.
    pub(in crate::session::ai::assistant) fn mcp_unasked(&self, chat: &Chat, server: &McpServer, tool: &McpTool) -> bool {
        self.mcp_asked_why(chat, server, tool).is_none()
    }

    /// The server and tool `call` (`call_mcp_tool`) of `chat` names, as they stand now.
    fn mcp_named(&mut self, chat: &Chat, call: &AiToolCall) -> Option<(McpServer, McpTool)> {
        let profile = self.assistant_profile(chat).ok()?;
        let named = |k: &str| call.input.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        self.mcp_tool(&profile, &named("server"), &named("tool")).ok()
    }

    /// Why `chat`'s proposed `call` (`call_mcp_tool`) is asked, as things are now: none once a
    /// rule covers it (one made since it was proposed).
    pub(in crate::session::ai::assistant) fn mcp_call_asked_why(&mut self, chat: &Chat, call: &AiToolCall) -> Option<Why> {
        match self.mcp_named(chat, call) {
            Some((server, tool)) => self.mcp_asked_why(chat, &server, &tool),
            None => Some(Why::NoRule),
        }
    }

    /// The rule kind for `tool` of the server the person names `server` (its name, or its id), as
    /// both stand now: for a rule they make in AI settings. None when there's no such server
    /// or it listed no such tool.
    pub(crate) fn mcp_rule_as_it_stands(&mut self, server: &str, tool: &str) -> Option<Allowable> {
        let found = self.prefs.ai.mcp.iter().find(|m| m.id == server || m.name == server).cloned()?;
        let listed = self.mcp_tools().get(&found.id).and_then(|k| k.tools.iter().find(|t| t.name == tool)).cloned()?;
        Some(Allowable::McpTool { shape: shape(&found, &listed), server: found.id, tool: listed.name })
    }

    /// The rule approving `chat`'s proposed `call` (`call_mcp_tool`) with "Always allow this"
    /// adds: that tool of that server, as it stands, in the accounts there are now, from where
    /// the chat comes. None from a run arriving mail started, or for a tool no longer there.
    pub(in crate::session::ai::assistant) fn mcp_always_offer(&mut self, chat: &Chat, call: &AiToolCall) -> Result<Offer, Why> {
        if chat.started_by_mail {
            return Err(Why::StartedByMail);
        }
        let (server, tool) = self.mcp_named(chat, call).ok_or(Why::NoRule)?;
        let source = self.allow_sources(chat).into_iter().next().ok_or(Why::NoRule)?;
        let accounts = self.accounts.iter().map(|a| a.config.id.clone()).chain(chat.accounts.iter().cloned()).collect();
        let action = Allowable::McpTool { shape: shape(&server, &tool), server: server.id, tool: tool.name };
        Ok(Offer { action, accounts, source })
    }
}
