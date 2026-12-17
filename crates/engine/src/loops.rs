//! Open loops as the session keeps and works them: durable pieces of work, each of which owns an
//! email conversation until its goal is met. What a loop is, how it moves from state to state
//! and whether the agent may send without asking are the model's (`mailcraft_model::loops`,
//! pure); this is the part that needs the session: the loops kept in `loops.json`, sealed with
//! the chats' key (`keeping.rs`), what the person's `loop.*` commands do (`commands.rs`; their
//! table is `cmd/tasks/loops.rs`), and what `loops.open` answers (`open.rs`).

mod commands;
mod keeping;
mod open;

pub use keeping::{CLOSED_KEPT_DAYS, KEPT_MOST, OPEN_MOST};
pub use mailcraft_model::loops::*;

#[cfg(test)]
mod tests;
