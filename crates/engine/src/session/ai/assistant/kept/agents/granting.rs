//! What an agent is granted, checked where each thing is used (design 5.1, 5.2). Settings say
//! what exists and how it works; an agent's grants say which of it that agent may use. Both
//! must allow a use, so a grant never widens a setting. They're read as they are now each time
//! ([`Session::agent_granted`]), so a grant taken away stops the next use.
//!
//! - **Folders** to save files into: `tools/saving.rs` offers and takes only those granted.
//! - **Secrets** for scripts: `settings/secrets.rs` gives only those granted, which is also
//!   what the network layer is handed for a request (`script/secrets.rs`).
//! - **The web**: search and fetch (`tools/web.rs`), and a kept script's `http()` and
//!   `browser()` (`script/web.rs`).
//! - **MCP servers**: on the profile a conversation asks ([`Session::agent_scope`]), which every
//!   call to a server goes through (`script/mcp.rs`).
//! - **Always allow**: a rule made in an agent's conversation is that agent's
//!   (`changes/allowing.rs`).
//!
//! The Assistant, and an agent made for an automation kept before there were agents, are
//! granted whatever the settings allow, so nothing changes for them. A refusal names the agent
//! and what it lacks, for the model to tell the person, who alone grants it.

use super::super::super::Chat;
use crate::{SaveFolder, Session};

/// Where the person grants an agent something: said at the end of each refusal.
const WHERE: &str = "the person grants it in the agent's settings (the Agents board)";

impl Session {
    /// The folders `chat` may save files into: those the settings hold that its agent is
    /// granted.
    pub(in crate::session::ai::assistant) fn folders_granted(&self, chat: &Chat) -> Vec<SaveFolder> {
        let (_, grants) = self.agent_granted(chat);
        self.prefs.ai.save_folders.iter().filter(|f| grants.folders.has(&f.id)).cloned().collect()
    }

    /// Why `chat` may save into no folder, where the settings hold some and its agent is
    /// granted none.
    pub(in crate::session::ai::assistant) fn folders_ungranted(&self, chat: &Chat) -> String {
        let (agent, _) = self.agent_granted(chat);
        format!("the agent {agent} isn't granted a folder to save files into: {WHERE}")
    }

    /// Why `chat` may not save into the folder `given` names (its id, or its own name), where
    /// the settings hold it and the agent isn't granted it; none when that isn't why.
    pub(in crate::session::ai::assistant) fn folder_ungranted(&self, chat: &Chat, given: &str) -> Option<String> {
        let (agent, grants) = self.agent_granted(chat);
        let folder = self.prefs.ai.save_folders.iter().find(|f| f.id == given || f.name().eq_ignore_ascii_case(given))?;
        (!grants.folders.has(&folder.id)).then(|| format!("the agent {agent} isn't granted the folder {}: {WHERE}", folder.name()))
    }

    /// Why `chat`'s scripts may not read the secret named `name`: its agent isn't granted it.
    /// Said the same whether or not such a secret is kept, so a name is learned from no refusal.
    pub(in crate::session::ai::assistant) fn secret_ungranted(&self, chat: &Chat, name: &str) -> Option<String> {
        let (agent, grants) = self.agent_granted(chat);
        (!grants.secrets.has(&name.to_string()))
            .then(|| format!("the agent {agent} isn't granted a secret named {}: {WHERE}", name.chars().take(40).collect::<String>()))
    }

    /// The secrets `chat`'s scripts may read, of those the settings keep.
    pub(in crate::session::ai::assistant) fn secrets_granted(&self, chat: &Chat) -> Vec<crate::session::ai::settings::NamedSecret> {
        let (_, grants) = self.agent_granted(chat);
        self.prefs.ai.secrets.iter().filter(|k| grants.secrets.has(&k.name)).cloned().collect()
    }

    /// Whether `chat`'s agent is granted the web.
    pub(in crate::session::ai::assistant) fn web_granted(&self, chat: &Chat) -> bool {
        self.agent_granted(chat).1.web
    }

    /// Why `chat` may not use the web (`what`: searching it, a page, a script's request), where
    /// its agent isn't granted it; none when it is.
    pub(in crate::session::ai::assistant) fn web_ungranted(&self, chat: &Chat, what: &str) -> Option<String> {
        let (agent, grants) = self.agent_granted(chat);
        (!grants.web).then(|| format!("the agent {agent} isn't granted the web, so {what} isn't done: {WHERE}"))
    }
}

/// Why an agent called `agent` may not call MCP server `server`, which is on: it isn't granted
/// it.
pub(in crate::session::ai::assistant) fn mcp_ungranted(agent: &str, server: &str) -> String {
    format!("the agent {agent} isn't granted the MCP server {server}: {WHERE}")
}
