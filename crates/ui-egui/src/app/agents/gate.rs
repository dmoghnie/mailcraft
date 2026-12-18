//! Whether an agent's command runs, and whether without asking: the gate checked when it asks,
//! every frame while it waits and as the person allows it.

use serde_json::Value;

use super::*;

impl MailApp {
    /// Whether agents run `command` with `params` without the window asking first, by their older
    /// list (kept as the person set it, owner decision 16): always allowed on its own, or every
    /// command is, and it isn't one still asked about
    /// ([`mailcraft_engine::CommandSpec::asks`]). Without `params`, one that may be is taken as
    /// being.
    pub(super) fn agent_runs_unasked(&self, command: &str, params: Option<&Value>) -> bool {
        let s = &self.session;
        let asks = |c: &mailcraft_engine::CommandSpec| c.asks.is_some_and(|f| params.is_none_or(|v| f(s, v)));
        s.prefs.agents_always.iter().any(|c| c == command) || (s.prefs.agents_always_all && s.registry().get(command).is_some_and(|c| !asks(c)))
    }

    /// Whether an agent may have `command` run with `params` now, asked when it asks, every frame
    /// while it waits and again as the user allows it: [`Session::agent_may_run`]'s, and, with an
    /// account kept from agents, not while the window shows that account's mail (a command
    /// without params acts on what's shown).
    pub(super) fn agent_gate(&self, command: &str, params: &Value) -> Result<&'static str, String> {
        if let Some(label) = store_action(command) {
            if !self.session.prefs.agents || !self.session.prefs.agents_run {
                return Err("AI agents need permission to ask to run commands".into());
            }
            if mailcraft_engine::agents::DEAL_CHANGES.contains(&command) {
                deals::gate(&self.session, params)?;
            }
            return Ok(label);
        }
        let label = self.session.agent_may_run(command, params)?;
        if self.agent_window_shows_kept() {
            return Err("MailCraft's window shows an account kept from AI agents: no command of theirs runs while it does".into());
        }
        Ok(label)
    }

    /// The window shows mail of an account kept from agents: its folder (or every account's,
    /// as All Inboxes and the Outbox do), a message of it selected, open or being written.
    pub(super) fn agent_window_shows_kept(&self) -> bool {
        let s = &self.session;
        if s.agents_kept().is_empty() {
            return false;
        }
        let view = match &s.view {
            mailcraft_engine::View::Folder { account, .. } => !s.agent_sees(account),
            mailcraft_engine::View::Empty => false,
            _ => true,
        };
        view || s.selection.iter().any(|k| !s.agent_sees(&k.account))
            || s.reading.as_ref().is_some_and(|r| !s.agent_sees(&r.key.account))
            || s.compose.as_ref().is_some_and(|c| !s.agent_sees(&c.account))
    }
}
