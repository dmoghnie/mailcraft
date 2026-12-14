//! The accounts an organisation keeps from AI agents (gap 16): its profile names the domains
//! whose accounts agents may reach (`agents`), and any other account is kept from them as if the
//! person had turned it off in File › Options › AI agents. The person may keep more from them,
//! never fewer. A profile without that list keeps nothing.

use super::*;

/// Said of an account the organisation keeps from agents, which the person can't turn on.
pub const KEPT_BY_ORGANISATION: &str = "your organisation keeps this account from AI agents";

impl Session {
    /// Whether the organisation keeps account `id` from AI agents: its profile names the domains
    /// agents may reach, and the account's address isn't of one. An id that's no account isn't.
    pub fn org_keeps_from_agents(&self, id: &str) -> bool {
        self.account(id).is_some_and(|a| !self.organisation.agents_reach(&a.config.email))
    }

    /// Every account kept from AI agents, each once: those the person turned off, then those
    /// the organisation keeps.
    pub fn agents_kept(&self) -> Vec<String> {
        let mut kept = self.prefs.agents_hidden.clone();
        for a in &self.accounts {
            let id = &a.config.id;
            if !kept.contains(id) && !self.organisation.agents_reach(&a.config.email) {
                kept.push(id.clone());
            }
        }
        kept
    }
}
