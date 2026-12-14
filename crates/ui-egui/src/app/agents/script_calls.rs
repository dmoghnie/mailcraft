//! A kept script's calls to the agents' store (fork issue 136), asked about in the window as the
//! same call from an MCP client is: the ask says which kept script it came from. Its session,
//! kept in the keychain past a restart, is said once when the store no longer takes it.

use crate::*;

impl MailApp {
    /// The ask under `ticket` came from the kept script named `script`: said first, above what
    /// it is about.
    pub fn agent_ask_from_script(&mut self, ticket: u64, script: &str) {
        if let Some(ask) = self.ui.agents.asks.iter_mut().find(|a| a.ticket == ticket) {
            ask.about.insert(0, tf!("Asked by the kept script {name}", name = script));
        }
    }

    /// The agent session kept for the kept script named `script` wasn't taken by the agents'
    /// store any more (it ended, or the store started again): it was dropped, and the script
    /// has a new one once the person allows it. Said once, as it's found.
    pub fn agent_script_session_renewed(&mut self, script: &str) {
        let text = tf!("The agent session kept for the script {name} no longer works: it starts a new one, which you're asked about.", name = script);
        self.session.notice(text, false);
    }
}
