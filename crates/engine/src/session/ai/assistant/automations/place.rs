//! Where an automation's run happens, and whether it happens at all.
//!
//! A run is a chat of its own, named after the automation, unless the automation runs in its
//! agent's standing conversation ([`RunsIn::Standing`]): then it's said there, after whatever
//! that conversation is answering. While the conversation still waits on a decision of the
//! person's, a run that comes is skipped, and kept as skipped: said into it, it would decline
//! what waits. Mail that arrives always starts a chat of its own: other people's words don't go
//! into an agent's long conversation, and what they limit a chat to would limit it for good.
//!
//! A run on its schedule may also be skipped on a check ([`Automation::only_when`]): a search
//! over the mail that came to the Inboxes its agent reads since it last ran. Nothing found, no
//! model is asked.

use mailcraft_model::{FolderRole, Summary};

use super::{Automation, RunEnd, RunSkip, RunsIn};
use crate::{CmdError, Session};

/// Where a run is said.
pub(super) enum Place {
    /// A chat of its own.
    New,
    /// Its agent's standing conversation; `replaced`: one begun now in place of another that
    /// was full or is gone.
    Standing { chat: String, replaced: bool },
    /// Nowhere: its standing conversation waits on the person.
    Waits(RunSkip),
}

impl Session {
    /// Where a run of `a`, a trigger of agent `agent`, is said; `arrived`: mail set it off.
    pub(super) fn run_place(&mut self, a: &Automation, agent: Option<&str>, arrived: bool) -> Result<Place, CmdError> {
        let Some(agent) = agent.filter(|_| a.runs_in == RunsIn::Standing && !arrived) else { return Ok(Place::New) };
        let (chat, replaced) = self.agent_standing_chat(agent)?;
        let c = self.assistant_chat(&chat)?;
        if c.waits_on_person() {
            return Ok(Place::Waits(RunSkip::Waiting { since: c.updated }));
        }
        Ok(Place::Standing { chat, replaced })
    }

    /// Whether `a`'s check says to skip this run: it has a search, and that finds no mail that
    /// came, since it last ran, to an Inbox its agent reads.
    pub(super) fn nothing_matched(&mut self, a: &Automation) -> bool {
        let Some(query) = a.only_when.clone() else { return false };
        // A plugin's that's turned off can't run: the run says so, not this.
        let Ok(scope) = self.plugin_scope(mailcraft_store::plugins::Resources::Automations, &a.name) else { return false };
        let ran = |run: &&super::AutomationRun| !matches!(run.ended, Some(RunEnd::Skipped { .. }));
        let runs = || a.last.iter().chain(&a.history);
        // Since its last run that ran; before it ever did, since the first time it was skipped.
        let since = runs().find(ran).or_else(|| runs().last()).map_or(a.after, |run| run.at);
        let reads = self.agent_reads(a);
        let inboxes: Vec<(String, String)> = self
            .accounts
            .iter()
            .filter(|account| reads.has(&account.config.id) && scope.as_ref().is_none_or(|s| s.permits_account(&account.config.id)))
            .filter_map(|account| account.folder(FolderRole::Inbox).map(|f| (account.config.id.clone(), f.path.clone())))
            .collect();
        let mut came: Vec<Summary> = Vec::new();
        for (account, folder) in inboxes {
            let state = self.folder_state(&account, &folder);
            came.extend(state.messages.iter().filter(|m| !m.flags.deleted && m.when() > since).map(|m| Summary::clone(m)));
        }
        self.arrived_matching(&query, &came).is_empty()
    }
}
