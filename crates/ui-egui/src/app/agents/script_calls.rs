//! A kept script's calls to the agents' store (fork issue 136), asked about in the window as the
//! same call from an MCP client is: the ask says which kept script it came from.

use crate::*;

impl MailApp {
    /// The ask under `ticket` came from the kept script named `script`: said first, above what
    /// it is about.
    pub fn agent_ask_from_script(&mut self, ticket: u64, script: &str) {
        if let Some(ask) = self.ui.agents.asks.iter_mut().find(|a| a.ticket == ticket) {
            ask.about.insert(0, tf!("Asked by the kept script {name}", name = script));
        }
    }
}
