//! Always allow for AI agents outside MailCraft in the window (design G, section 5): a rule of the
//! person's, made from the asking window's Always allow, covers one kind of change Undo puts back,
//! in the accounts named (`mailcraft_engine::agents::always`). What agents made unasked is counted
//! by the hour, across them all. Their older list of commands run without asking stays as the
//! person set it ([`MailApp::agent_runs_unasked`]).

use super::*;
use mailcraft_engine::allowing::Verdict;

impl MailApp {
    /// Whether a rule for outside agents covers `command` with `params` now: how many messages it
    /// touches, to count. Never after arriving mail woke the agent (`from_mail`).
    pub(super) fn agent_always_covers(&self, command: &str, params: &Value, from_mail: bool) -> Option<usize> {
        let so_far = self.ui.agents.tally.at(self.session.clock.now);
        match self.session.outside_verdict(command, params, from_mail, so_far) {
            Verdict::Run { .. } => Some(self.session.outside_change(command, params).map_or(0, |c| c.messages)),
            Verdict::Ask(_) => None,
        }
    }

    /// A change of `messages` made unasked under a rule, counted in this hour's.
    pub(super) fn agent_always_counted(&mut self, messages: usize) {
        self.ui.agents.tally = self.ui.agents.tally.with(self.session.clock.now, messages);
    }

    /// The asking window's Always allow on `ask`: the rule it offers made, as things are now (an
    /// account kept from agents meanwhile, or the change no longer one Undo puts back, makes none).
    pub(super) fn agent_always_from(&mut self, ask: &AgentAsk) {
        let Some(offer) = self.session.outside_offer(&ask.command, &ask.params, ask.origin.from_mail) else { return };
        let rule = json!({"action": offer.action, "accounts": offer.accounts, "source": offer.source});
        if let Err(e) = self.session.run("assistant.allow", &rule) {
            self.session.notice(e.to_string(), true);
        }
    }
}
