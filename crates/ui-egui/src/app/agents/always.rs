//! Always allow for AI agents outside MailCraft in the window (design G, section 5, and the
//! owner's choice as upstream's merged): offered for one kind of change Undo puts back, a rule of
//! the person's in the accounts named (`mailcraft_engine::agents::always`), and for a command that
//! changes no data at all, marked safe where it's written, which then joins the agents' list of
//! commands run without asking ([`MailApp::agent_runs_unasked`]). Sending, deleting, settings and
//! the rest are asked every time. What agents made unasked under a rule is counted by the hour,
//! across them all.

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

    /// The asking window's Always allow on `ask`, as things are now: the rule it offers made (an
    /// account kept from agents meanwhile, or the change no longer one Undo puts back, makes
    /// none), or a command that changes no data put on the agents' list. Run in the agent's turn.
    pub(super) fn agent_always_from(&mut self, ask: &AgentAsk) {
        if let Some(offer) = self.session.outside_offer(&ask.command, &ask.params, ask.origin.from_mail) {
            let rule = json!({"action": offer.action, "accounts": offer.accounts, "source": offer.source});
            if let Err(e) = self.session.run("assistant.allow", &rule) {
                self.session.notice(e.to_string(), true);
            }
        } else if self.agent_always_safe(ask) {
            if let Err(e) = self.session.run("options.agentsAlways", &json!({"allow": ask.command})) {
                self.session.notice(e.to_string(), true);
            }
        }
    }

    /// Whether `ask` is a command that changes no data, which Always allow puts on the agents'
    /// list: marked safe with its params, as the agent's run would find what it acts on. Never
    /// after arriving mail woke the agent, nor for the agents' store. Run in the agent's turn.
    pub(super) fn agent_always_safe(&self, ask: &AgentAsk) -> bool {
        !ask.origin.from_mail && store_action(&ask.command).is_none() && !self.agent_still_asks(&ask.command, Some(&ask.params))
    }

    /// Whether the asking window offers Always allow on `ask`: a change Undo puts back, which a
    /// rule names (unless such rules are paused), or a command that changes no data.
    pub(crate) fn agent_always_offered(&mut self, ask: &AgentAsk) -> bool {
        (ask.offers_always() && !self.session.prefs.ai.always_paused) || self.in_agents_turn(&ask.command, |app| app.agent_always_safe(ask))
    }
}
