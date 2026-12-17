//! Open loops as the session keeps and works them: durable pieces of work, each of which owns an
//! email conversation until its goal is met. What a loop is, how it moves from state to state
//! and whether the agent may send without asking are the model's (`mailcraft_model::loops`,
//! pure); this is the part that needs the session: the loops kept in `loops.json`, sealed with
//! the chats' key (`keeping.rs`), what the person's `loop.*` commands do (`commands.rs`; their
//! table is `cmd/tasks/loops.rs`), what `loops.open` answers (`open.rs`), what sets them moving
//! (`triggers.rs`), the agent woken for them (`waking.rs`), the delivery and read reports
//! attached to them (`reports.rs`), the agent's messages sent through the gate (`sending.rs`),
//! the person's approving, declining and cancelling them (`approving.rs`), what the agent's tools
//! that act at once do to them (`tools.rs`), a loop the agent proposed started once the person
//! approves it, with its thread approval (`starting.rs`), and what the window is told of those
//! that need the person (`attention.rs`). Beside them, the commitments the model finds in mail
//! (`commitments.rs`). What outside AI agents read of them is `agents.rs`'s.

mod agents;
mod approving;
mod attention;
mod commands;
mod commitments;
mod keeping;
mod open;
mod reports;
mod sending;
mod starting;
mod tools;
mod triggers;
mod waking;

pub use attention::LoopAttention;
pub use keeping::{CLOSED_KEPT_DAYS, KEPT_MOST, OPEN_MOST};
pub use mailcraft_model::loops::*;
pub use open::{LoopsView, WaitingOn};
pub use sending::{Asker, LoopSent};

/// The AI's tools whose proposal sends a loop's message, a proposed loop's first one too, and
/// with it says what more may go without asking (owner decision 1): each is approved on its own
/// card, never with others (Approve all, Waiting for you).
pub const APPROVED_ALONE: [&str; 2] = [SEND_IN_LOOP, START_LOOP];

/// Every reason a loop gives in MailCraft's own words that's always the same, for the window to
/// translate: the model's ([`reasons::fixed`]) and the session's own.
pub fn fixed_reasons() -> Vec<String> {
    let own = [triggers::UNKNOWN, triggers::SENT_BY_PERSON, reports::NO_REPORTS, waking::LEFT_UNSETTLED].map(str::to_string);
    reasons::fixed().into_iter().chain(own).collect()
}

#[cfg(test)]
mod tests;
