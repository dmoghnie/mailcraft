//! Which commands MailCraft's own AI could reach (design C, section 5): a command's
//! [`CommandReach`] says whether what it changes Undo puts back. Only an undoable one may ever be
//! offered to the in-app assistant, and only one of those that isn't a delete or a move to Junk
//! Email may be covered by an Always allow rule (the owner's choice: deletes and Junk stay
//! asked). The session adds what only it knows (`Session::assistant_exposed`): whether the
//! command asks with these params, and the agents' own refusals.

use crate::{CommandReach, CommandSpec};

/// Commands about settings, accounts, rules, backups, servers, AI, scripts and reviews: what
/// they change is the person's to say, so none is ever undoable for the assistant, whatever Undo
/// could do (a guard test holds every command to it).
pub const PERSON_PREFIXES: [&str; 11] =
    ["options.", "account.", "rules.", "backup.", "mcpServer.", "ai.", "assistant.", "automation.", "plugin.", "script.", "review."];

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

#[cfg(test)]
mod tests;
