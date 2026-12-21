//! Which commands MailCraft's own AI could reach (design C, section 5): a command's
//! [`CommandReach`] says whether what it changes Undo puts back. Only an undoable one may ever be
//! offered to the in-app assistant, and only one of those that isn't a delete or a move to Junk
//! Email may be covered by an Always allow rule (the owner's choice: deletes and Junk stay
//! asked). The session adds what only it knows (`Session::assistant_exposed`): whether the
//! command asks with these params, and the agents' own refusals. Each such command names what it
//! acts on ([`TARGETS`]), and [`hidden_in`] finds an account a command's params name, for the
//! assistant and outside agents alike.

use serde_json::Value;

use crate::{CommandReach, CommandSpec};

/// Commands about settings, accounts, rules, backups, servers, AI, scripts, reviews and agents: what
/// they change is the person's to say, so none is ever undoable for the assistant, whatever Undo
/// could do (a guard test holds every command to it).
pub const PERSON_PREFIXES: [&str; 12] =
    ["options.", "account.", "rules.", "backup.", "mcpServer.", "ai.", "assistant.", "automation.", "plugin.", "script.", "review.", "agent."];

/// Undoable commands Always allow never covers: they delete (into Deleted Items, which can be
/// emptied for good, or a contact group) or move to Junk Email (often emptied, and some servers
/// learn from it). Each is still asked every time.
pub const ALWAYS_ASKED: [&str; 5] = ["mail.delete", "mail.junk", "mail.sweepPile", "notice.act", "contactGroup.delete"];

/// Commands on events and contacts: Undo puts them back, but Always allow never covers them
/// (the owner's default: events and contacts stay asked), so each is asked every time.
pub const ASKED_PREFIXES: [&str; 3] = ["event.", "contact.", "contactGroup."];

/// Why the assistant may not reach `spec`, from the command alone: none, it may be offered.
pub fn unreachable_why(spec: &CommandSpec) -> Option<&'static str> {
    if spec.reach != CommandReach::Undoable {
        return Some("Undo can't put back what it changes");
    }
    if spec.on_selection {
        return Some("it acts on the window's selection, which the assistant never moves");
    }
    if !spec.setting.is_empty() || PERSON_PREFIXES.iter().any(|p| spec.id.starts_with(p)) {
        return Some("it changes settings, which are the person's to change");
    }
    None
}

/// Whether an Always allow rule may name `spec` (`Allowable::Command`): one the assistant may
/// reach that doesn't delete or move to Junk Email, nor change an event or a contact.
pub fn coverable(spec: &CommandSpec) -> bool {
    unreachable_why(spec).is_none() && !ALWAYS_ASKED.contains(&spec.id) && !ASKED_PREFIXES.iter().any(|p| spec.id.starts_with(p))
}

/// What a command MailCraft's AI may run acts on: the params that name it, which must be given,
/// so it never falls back on what the window has open or selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// An account, by its id in this param.
    Account(&'static str),
    /// An account's Inbox, all of it, by the account's id in this param.
    Inbox(&'static str),
    /// A folder: its account (`account`) and path (`folder`).
    Folder,
    /// A message, by its key in this param (the model names it by its id, as the tools gave it).
    Message(&'static str),
    /// Messages, by their keys in this param.
    Messages(&'static str),
    /// An event, by its uid (`uid`).
    Event,
    /// A contact group, by its uid (`uid`).
    ContactGroup,
}

/// Every command MailCraft's AI may be offered, with what it acts on. A guard test holds the
/// registry to it: a command that becomes one the assistant could reach has to be given its
/// target here, or the test fails.
pub const TARGETS: [(&str, Target); 11] = [
    ("notice.act", Target::Messages("keys")),
    ("mail.sweepPile", Target::Message("key")),
    ("mail.archiveOld", Target::Inbox("account")),
    ("mail.editSubject", Target::Message("key")),
    ("mail.markAllRead", Target::Folder),
    ("event.move", Target::Event),
    ("contactGroup.create", Target::Account("account")),
    ("contactGroup.rename", Target::ContactGroup),
    ("contactGroup.add", Target::ContactGroup),
    ("contactGroup.remove", Target::ContactGroup),
    ("contactGroup.delete", Target::ContactGroup),
];

/// What command `id` acts on, if MailCraft's AI may be offered it.
pub fn target_of(id: &str) -> Option<Target> {
    TARGETS.iter().find(|(c, _)| *c == id).map(|(_, t)| *t)
}

/// An account of `kept` that `v` names: its id, or a key of one of its messages, folders or
/// items (`work:…`), anywhere in it.
pub fn hidden_in(kept: &[String], v: &Value, depth: usize) -> Option<String> {
    if depth > 32 {
        return kept.first().cloned();
    }
    match v {
        Value::String(s) => kept.iter().find(|a| s == *a || s.strip_prefix(a.as_str()).is_some_and(|r| r.starts_with([':', '|']))).cloned(),
        Value::Array(a) => a.iter().find_map(|x| hidden_in(kept, x, depth + 1)),
        Value::Object(o) => o.values().find_map(|x| hidden_in(kept, x, depth + 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
