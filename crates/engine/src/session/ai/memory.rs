//! What MailCraft's AI remembers for the person: facts about their business, the people they deal
//! with, how they like things done and what they promised, each tagged with the accounts whose
//! mail it came from, and the writing style, tagged with the accounts it was learned from
//! (`style.rs`). The book (`book.rs`) is pure: writes return
//! a new book with a journal entry to undo them (`writing.rs`), two copies merge
//! (`merging.rs`), a file is read as hostile input (`reading.rs`), and a model is given a fact
//! only where it may be given those accounts' mail (`privacy.rs`). The model recalls and writes
//! it with tools (`tools.rs`, ranked by `recall.rs`, by meaning too where the facts have vectors,
//! `vectors.rs`), and each chat's instructions hold a summary of what's pinned, the same at each
//! step (`summary.rs`); a turn about someone holds what's kept about them (`people.rs`). An
//! answer keeps which facts its model was given (`given.rs`), and a chat can leave memory out
//! ([`assistant::Chat::memory_out`]). What the
//! person approves and declines is counted, and suggests preferences for them to keep
//! (`learning.rs`).

mod book;
mod commands;
mod given;
mod kept;
mod learning;
mod merging;
mod people;
mod privacy;
mod reading;
mod recall;
pub(super) mod style;
mod summary;
mod tools;
mod vectors;
mod writing;

#[cfg(test)]
mod tests;

use super::{AiTask, assistant};

pub(crate) use commands::commands;
pub(crate) use kept::MemoryState;
pub(super) use people::PEOPLE_HEAD;

pub use book::{
    Book, By, CHANGES_DAYS, CHANGES_MOST, Change, FACTS_MOST, Fact, GONE_DAYS, Gone, Kind, LINKS_MOST, Link, PROJECT_MOST, Review, SOURCES_MOST,
    STYLE_SOURCES_MOST, Scope, Style, TALLIES_MOST, TALLY_DAYS, TEXT_MOST, Tally, VERSION, is_fact_id,
};
pub use given::GIVEN_MOST;
pub use learning::{APPROVALS_LEAST, DECLINES_LEAST, Decision, Shape};
pub use people::{PEOPLE_CHARS_MOST, PEOPLE_FACTS_MOST, PEOPLE_MOST, people_facts, people_said};
pub use privacy::{looks_secret, sources_for, visible};
pub use reading::{book_from_bytes, book_from_value};
pub use recall::{RECALL_FIRST, RECALL_MOST, Recall, recalled, recalled_by_meaning};
pub use summary::{SUMMARY_MOST, summary_of};
pub use tools::WRITES_MOST;
pub(super) use tools::{MemoryOutcome, RECALL, is_tool as is_memory_tool, tools as memory_tools, writes as writes_memory};
pub use vectors::{EMBED_BATCH_MOST, FactVector, VECTORS_VERSION, Vectors, mark_of, vectors_from_bytes, vectors_from_value};
pub use writing::{Edit, MemoryError, NewFact, Writer, Wrote, clean_text, tidy};
