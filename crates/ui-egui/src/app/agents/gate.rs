//! Whether an agent's command runs, and whether without asking: the gate checked when it asks,
//! every frame while it waits and as the person allows it.

use serde_json::Value;

use super::*;

impl MailApp {
    /// Whether agents run `command` with `params` without the window asking first, by their older
    /// list (kept as the person set it, owner decision 16): the user always allows it, on its own
    /// or with every safe one, and it's marked safe where it's written
    /// ([`MailApp::agent_still_asks`]). Always allowing any other counts for nothing
    /// (GHSA-j6hp-9m89-5m2c: sending, an account's servers, deleting for good went unasked).
    pub(super) fn agent_runs_unasked(&self, command: &str, params: Option<&Value>) -> bool {
        let s = &self.session;
        (s.prefs.agents_always_all || s.prefs.agents_always.iter().any(|c| c == command)) && !self.agent_still_asks(command, params)
    }

    /// Whether `command` with `params` is asked about however agents are allowed: any not marked
    /// safe ([`mailcraft_engine::AgentRule`]), and one there isn't. Without `params`, one that
    /// may be is taken as being.
    pub(super) fn agent_still_asks(&self, command: &str, params: Option<&Value>) -> bool {
        // As the agent's run would find what it acts on (found in the ninth review: an event's
        // copy in an account kept from agents, with no guests, waived the question).
        let s = &*self.session.as_agent();
        s.registry().get(command).is_none_or(|c| params.map_or(!c.agents_always_free(), |v| c.agents_ask(s, v)))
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
            // The one acted on, the user's while an agent's is, and any in the main window.
            || s.all_composes()
                .enumerate()
                .any(|(i, c)| !s.agent_sees(&c.account) && (i == 0 && s.compose.is_some() || !c.window || Some(c.id) == self.ui.agents.users_message))
    }
}
