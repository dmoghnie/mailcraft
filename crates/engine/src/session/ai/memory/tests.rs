//! The memory book's tests: its writes and undo, two copies merged, its file read as hostile
//! input, and who may read a fact, all pure; then the book kept, the model's tools, recall by
//! meaning and the summary its chats are told, with a session whose model's answers the tests
//! give.

mod chatting;
mod given;
mod kept;
mod learning;
mod merging;
mod people;
mod privacy;
mod reading;
mod summary;
mod tools;
mod vectors;
mod writing;

use super::{Book, By, Fact, Kind, NewFact, Scope, Writer};

/// A time to write at (Unix seconds).
const AT: i64 = 1_800_000_000;

/// The assistant in chat `c1`, holding the mail of account `work`.
fn assistant() -> Writer {
    Writer {
        by: By::Assistant { chat: "c1".into() },
        chat: Some("c1".into()),
        call: Some("call-1".into()),
        from_mail: false,
        sources: vec!["work".into()],
        sees: None,
    }
}

/// A run an arriving message started, holding the mail of account `work`.
fn mail_run() -> Writer {
    Writer { from_mail: true, ..assistant() }
}

fn new(text: &str) -> NewFact {
    NewFact { text: text.into(), kind: Kind::Business, ..NewFact::default() }
}

/// `book` with `text` added by `writer`, and the new fact.
fn added(book: &Book, text: &str, writer: &Writer) -> (Book, Fact) {
    let wrote = book.add(new(text), writer, AT).unwrap_or_else(|e| panic!("{text}: {e}"));
    let fact = wrote.change.after.clone().unwrap_or_else(|| panic!("{text}: nothing added"));
    (wrote.book, fact)
}

fn contact(address: &str) -> Scope {
    Scope::Contact { address: address.into() }
}
