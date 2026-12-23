//! Runs started by arriving mail (design C section 10; owner decisions 2, 5 and 11): the mail
//! that started one may have been written to steer it, so such a run gets less. Never Always
//! allow (`changes/allowing.rs`), no web (`script/web.rs`, `tools/web.rs`) nor browser, no rules; and here: no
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
/// The tools a run started by arriving mail isn't given: no helpers (owner decision 13), so one
/// message can't start several runs, no web (owner decision 11), not the person's Chrome, and
/// nothing saved on the person's computer (fork issue 212), nor filed into the mailbox (fork
/// issue 228), and no agent proposed: one stays, and works on what comes after (issue #236).
const WITHHELD: [&str; 11] = [
    RUN_COMMAND,
    LIST_COMMANDS,
    script::KEEP_SCRIPT,
    "retire-script",
    "inspect-script",
    super::DELEGATE,
    tools::WEB_SEARCH,
    tools::FETCH_PAGE,
    tools::SAVE_TO_FOLDER,
    changes::FILE_AS_MESSAGE,
    changes::PROPOSE_AGENT,
];

/// Whether a run started by arriving mail is given `tool`.
pub(in crate::session::ai::assistant) fn offered(tool: &str) -> bool {
    !WITHHELD.contains(&tool) && !tools::is_chrome_tool(tool)
}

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

    /// Whether `call`, a message `chat` proposes writing (or sending in a loop), goes to anyone
    /// who wasn't on the arriving mail that started it: those it's written to, or with none, the
    /// sender of the message it answers.
    pub(in crate::session::ai::assistant) fn writes_to_outsiders(&mut self, chat: &Chat, call: &AiToolCall) -> bool {
        let Some(arrival) = chat.arrived.as_ref() else { return false };
        if call.name != "write_message" && call.name != mailcraft_model::loops::SEND_IN_LOOP {
            return false;
        }
        let mut addresses: Vec<String> = Vec::new();
        for field in ["to", "cc"] {
            match call.input.get(field) {
                Some(Value::String(s)) => addresses.extend(addresses_in(s)),
                Some(Value::Array(list)) => addresses.extend(list.iter().filter_map(Value::as_str).flat_map(addresses_in)),
                _ => {}
            }
        }
        if addresses.is_empty() {
            let answered = call.input.get("reply_to").and_then(Value::as_str).and_then(|n| chat.message_named(n)).and_then(|k| self.shared_of(&k));
            match answered {
                Some(m) => addresses.push(m.from.email.clone()),
                // Answering nothing there, to no one: nothing to say of it.
                None => return false,
            }
        }
        !arrival.holds_all(addresses.iter().map(String::as_str))
    }
}

/// The addresses written in `s` (as a recipient box has them); one that can't be read, as it is.
fn addresses_in(s: &str) -> Vec<String> {
    match mailcraft_model::addr::parse_list(s) {
        Ok(list) => list.into_iter().map(|a| a.email).collect(),
        Err(_) => s.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect(),
    }
}
