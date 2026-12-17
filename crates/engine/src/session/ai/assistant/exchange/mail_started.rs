//! Runs started by arriving mail (design C section 10; owner decisions 2, 5 and 11): the mail
//! that started one may have been written to steer it, so such a run gets less. Never Always
//! allow (`changes/allowing.rs`), no web (`script/web.rs`) nor browser, no rules; and here: no
//! commands, no scripts kept, retired or read for editing, no MCP tool that may change
//! something, and at most [`MAIL_PROPOSALS_MOST`] changes proposed. Who sent the mail that
//! started it is kept with the chat ([`Arrival`]), to say on what it proposes, with whether a
//! message it writes goes to people not in that conversation.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::*;
use crate::session::ai::assistant::commands::run_command::{LIST_COMMANDS, RUN_COMMAND};
use crate::session::ai::assistant::tools::Outcome;

/// The most changes a run started by arriving mail proposes (since the turn that began it).
pub const MAIL_PROPOSALS_MOST: usize = 10;
/// The most senders and people kept of the mail that started a run.
const SENDERS_MOST: usize = 10;
const PEOPLE_MOST: usize = 100;
/// The tools a run started by arriving mail isn't given.
const WITHHELD: [&str; 5] = [RUN_COMMAND, LIST_COMMANDS, script::KEEP_SCRIPT, "retire-script", "inspect-script"];

/// The mail that started a chat: who sent it, and everyone on it (senders and recipients),
/// lowercase addresses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Arrival {
    pub from: Vec<String>,
    pub people: Vec<String>,
}

impl Arrival {
    /// Whether all of `addresses` were on the mail that started it.
    pub fn holds_all<'a>(&self, addresses: impl IntoIterator<Item = &'a str>) -> bool {
        addresses.into_iter().all(|a| self.people.iter().any(|p| p.eq_ignore_ascii_case(a.trim())))
    }
}

/// Whether a run started by arriving mail is given `tool`.
pub(in crate::session::ai::assistant) fn offered(tool: &str) -> bool {
    !WITHHELD.contains(&tool)
}

impl Chat {
    /// How many changes the run going on proposed: since the last turn the person (or the
    /// automation, or a loop's wake) said, its calls' and their scripts'.
    fn proposed_this_run(&self) -> usize {
        let said = self.turns.iter().rposition(|t| t.turn.role == AiRole::User && t.turn.results.is_empty()).map_or(0, |n| n.saturating_add(1));
        let calls: HashSet<&str> = self
            .turns
            .iter()
            .skip(said)
            .filter(|t| t.turn.role == AiRole::Assistant)
            .flat_map(|t| t.turn.calls.iter().map(|c| c.id.as_str()))
            .collect();
        let of_run = |r: &&ToolRun| calls.contains(r.call.as_str()) || r.part_of.as_deref().is_some_and(|p| calls.contains(p));
        self.runs.iter().filter(of_run).filter(|r| matches!(r.state, RunState::Proposed | RunState::Done | RunState::Declined)).count()
    }
}

/// `outcome` of a call in `chat`: a change proposed past [`MAIL_PROPOSALS_MOST`] in a run
/// arriving mail started fails instead, said why.
pub(in crate::session::ai::assistant) fn mail_started_capped(chat: &Chat, outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::Proposed { what, .. } if chat.started_by_mail && chat.proposed_this_run() >= MAIL_PROPOSALS_MOST => Outcome::failed(
            &what,
            format!("a run arriving mail started proposes at most {MAIL_PROPOSALS_MOST} changes: say what else you'd do, for the person to ask"),
        ),
        o => o,
    }
}

impl Session {
    /// Why `chat`, started by arriving mail, may not call `tool`: one it isn't given; none when
    /// it may (or it wasn't started so).
    pub(in crate::session::ai::assistant) fn mail_started_refuses(&self, chat: &Chat, tool: &str) -> Option<String> {
        (chat.started_by_mail && !offered(tool)).then(|| format!("{tool} isn't given to a run arriving mail started"))
    }

    /// The mail `context` points at, as the start of a chat arriving mail began: its senders
    /// and everyone on it.
    pub(in crate::session::ai::assistant) fn arrival_of(&mut self, context: &[ContextItem]) -> Arrival {
        let mut arrival = Arrival::default();
        let keys = context.iter().filter_map(|c| match c {
            ContextItem::Message { id } | ContextItem::Quote { id, .. } => mailcraft_model::MessageKey::from_id(id),
            ContextItem::Folder { .. } => None,
        });
        let summaries: Vec<SharedSummary> = keys.filter_map(|k| self.shared_of(&k)).collect();
        for m in &summaries {
            let sender = m.from.email.trim().to_ascii_lowercase();
            if !sender.is_empty() && !arrival.from.contains(&sender) && arrival.from.len() < SENDERS_MOST {
                arrival.from.push(sender);
            }
            for a in std::iter::once(&m.from).chain(&m.to).chain(&m.cc) {
                let a = a.email.trim().to_ascii_lowercase();
                if !a.is_empty() && !arrival.people.contains(&a) && arrival.people.len() < PEOPLE_MOST {
                    arrival.people.push(a);
                }
            }
        }
        arrival
    }
}
