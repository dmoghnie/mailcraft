//! How a chat names what its tools show the model: a short name, a letter (`m` a message, `e`
//! an event, `p` a person, `t` a task, `n` a note, `s` a saved document) and ten hex digits of a
//! hash of what it is.
//! A message's id holds its folder's name, which can have spaces and brackets, so it can't be a
//! Markdown link; a name can (`[subject](mailcraft:m…)`), and the window opens it. A name is
//! looked up only among what the chat has seen (found, read, changed or pointed at), so a link
//! opens nothing else, whoever wrote it: an answer quotes mail others wrote. Names are kept in
//! saved chats: how one is made must never change.

use std::collections::HashSet;

use mailcraft_model::MessageKey;
use mailcraft_model::hash::fnv1a;
use serde::{Deserialize, Serialize};

use super::{Chat, ContextItem};

/// What a link to something in MailCraft starts with.
pub const LINK: &str = "mailcraft:";

/// The hash's bits a name keeps: forty, so names in a chat of thousands of messages don't meet.
const NAME_BITS: u64 = (1 << 40) - 1;

/// The name a chat's tools give the message with id `id`.
pub(super) fn message_name(id: &str) -> String {
    name('m', id)
}

/// A name: `letter` and ten hex digits of the hash of `what`.
pub(super) fn name(letter: char, what: &str) -> String {
    format!("{letter}{:010x}", fnv1a(what.as_bytes()) & NAME_BITS)
}

/// What a chat's tools found besides messages: an event, at one of its occurrences, a person in
/// the contacts, a task or a note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Found {
    #[serde(rename_all = "camelCase")]
    Event {
        account: String,
        calendar: String,
        uid: String,
        occurrence: i64,
        start: i64,
    },
    Person {
        account: String,
        uid: String,
    },
    Task {
        account: String,
        uid: String,
    },
    Note {
        account: String,
        uid: String,
    },
    /// A document in a folder the person granted (fork issue 213): its id is its name already
    /// (`tools/documents/book.rs`).
    Document {
        id: String,
    },
}

impl Found {
    /// What the tools call it.
    pub(in crate::session::ai) fn name(&self) -> String {
        match self {
            Found::Event { account, calendar, uid, occurrence, .. } => name('e', &format!("event:{account}:{calendar}:{occurrence}:{uid}")),
            Found::Person { account, uid } => name('p', &format!("person:{account}:{uid}")),
            Found::Task { account, uid } => name('t', &format!("task:{account}:{uid}")),
            Found::Note { account, uid } => name('n', &format!("note:{account}:{uid}")),
            Found::Document { id } => id.clone(),
        }
    }

    /// What it is, in a word.
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Found::Event { .. } => "event",
            Found::Person { .. } => "person",
            Found::Task { .. } => "task",
            Found::Note { .. } => "note",
            Found::Document { .. } => "document",
        }
    }

    /// The account it's of; none for a document, which is of no account.
    pub(super) fn account(&self) -> &str {
        match self {
            Found::Event { account, .. } | Found::Person { account, .. } | Found::Task { account, .. } | Found::Note { account, .. } => account,
            Found::Document { .. } => "",
        }
    }
}

/// What a link opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Linked {
    Message(MessageKey),
    Found(Found),
}

/// Where something an answer says came from: what the answer calls it, and its link (to
/// something the chat has seen, or a web page).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub label: String,
    pub link: String,
}

/// The most sources kept for one answer.
const SOURCES_MOST: usize = 30;
/// The longest web address and label kept, in bytes.
const SOURCE_LINK_MOST: usize = 2048;
const SOURCE_LABEL_MOST: usize = 200;

/// `label` as a source shows it: without the Markdown around it, on one line, cut short.
fn source_label(label: &str) -> String {
    let label: String = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = label.trim_matches(|c| matches!(c, '*' | '_' | '`' | ' '));
    label.get(..label.floor_char_boundary(SOURCE_LABEL_MOST)).unwrap_or(label).to_string()
}

/// Whether `link` is to a web page, as a source may be.
fn web_page(link: &str) -> bool {
    (link.starts_with("https://") || link.starts_with("http://")) && link.len() <= SOURCE_LINK_MOST && !link.contains(char::is_whitespace)
}

/// The link to the message with id `id`, as an answer has it.
pub fn message_link(id: &str) -> String {
    format!("{LINK}{}", message_name(id))
}

impl Chat {
    /// The ids of the messages it has seen: what its tools found, read or changed, and what the
    /// person pointed at.
    pub(super) fn seen(&self) -> impl Iterator<Item = &str> {
        let found = self.runs.iter().flat_map(|r| r.messages.iter().map(String::as_str));
        let pointed = self.turns.iter().flat_map(|t| t.context.iter()).filter_map(|c| match c {
            ContextItem::Message { id } | ContextItem::Quote { id, .. } => Some(id.as_str()),
            ContextItem::Folder { .. } => None,
        });
        found.chain(pointed)
    }

    /// The message `name` names in it: by its name (or its link), one it has seen; by its id
    /// (chats begun before names, and agents), any.
    pub(super) fn message_named(&self, name: &str) -> Option<MessageKey> {
        let name = name.trim();
        let bare = name.strip_prefix(LINK).unwrap_or(name);
        MessageKey::from_id(name)
            .or_else(|| MessageKey::from_id(bare))
            .or_else(|| self.seen().find(|id| message_name(id) == bare).and_then(MessageKey::from_id))
    }

    /// The message `link` opens: one it has seen.
    pub fn linked_message(&self, link: &str) -> Option<MessageKey> {
        let key = self.message_named(link)?;
        let id = key.to_id();
        self.seen().any(|s| s == id).then_some(key)
    }

    /// What `link` opens: a message, an event, a person, a task, a note or a document it has seen.
    pub fn linked(&self, link: &str) -> Option<Linked> {
        if let Some(key) = self.linked_message(link) {
            return Some(Linked::Message(key));
        }
        self.found_named(link).cloned().map(Linked::Found)
    }

    /// The sources answer `text` names, each once, in the order named: its Markdown links to
    /// what the chat has seen, and to web pages. A link to anything else, or to what the chat
    /// hasn't seen (made up, or copied from mail), isn't one.
    pub fn sources_of(&self, text: &str) -> Vec<Source> {
        let mut kept = HashSet::new();
        text.match_indices("](")
            .filter_map(|(at, _)| {
                let label = text.get(..at)?.rsplit_once('[')?.1;
                let link = text.get(at + 2..)?.split_once(')')?.0.trim();
                let source = (link.starts_with(LINK) && self.linked(link).is_some()) || web_page(link);
                source.then(|| Source { label: source_label(label), link: link.to_string() })
            })
            .filter(|s| kept.insert(s.link.clone()))
            .take(SOURCES_MOST)
            .collect()
    }

    /// What its tools found that `name` (or its link) names.
    pub(super) fn found_named(&self, name: &str) -> Option<&Found> {
        let name = name.trim();
        let name = name.strip_prefix(LINK).unwrap_or(name);
        self.runs.iter().flat_map(|r| r.found.iter()).find(|f| f.name() == name)
    }
}
