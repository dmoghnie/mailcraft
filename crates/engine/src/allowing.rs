//! Always allow (design C): which changes MailCraft's own AI may make without asking. The person
//! makes each rule: it names one kind of change, the accounts it covers, and where it applies
//! (chats, or one named automation). Only changes Undo puts back qualify: moving mail (never into
//! Deleted Items or Junk Email), marking read or unread, flagging, categorising, follow-up flags
//! and reminders, drafts saved to Drafts, documents filed as messages, and adding or changing tasks. Sending, deleting,
//! moving to Junk Email, rules and settings are always asked, and so is everything a run started by arriving mail
//! proposes.
//!
//! This module holds that decision alone, with no I/O: the rules, which rule covers a change, and
//! the verdict in its fixed order ([`verdict`]). The session gathers what it knows of a change
//! ([`Asked`]) and keeps the rules in the AI settings (`AiPrefs::always`). Outside agents' own
//! lists (`agentsAlways`) are another matter, and neither reads the other.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub mod reach;

/// The most rules kept.
pub const RULES_MOST: usize = 100;
/// The most changes one run makes under Always allow since the person last spoke; past it, the
/// rest are asked.
pub const AUTO_CHANGES_MOST: usize = 30;
/// The most messages those changes may touch in one run.
pub const AUTO_MESSAGES_MOST: usize = 500;
/// The longest command id or automation name a rule holds, in characters.
const NAME_MOST: usize = 200;
/// What is always asked, whatever the rules: said beside them.
pub const ALWAYS_ASKED: &str = "Sending (beyond a conversation's approval), deleting, moving to Junk Email, rules, settings, and anything started by arriving mail are always asked.";

/// A kind of change a rule lets MailCraft's AI make unasked: each one Undo puts back.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Allowable {
    /// Messages moved to a folder: never Deleted Items or Junk Email, which can be emptied for good.
    MoveMessages,
    MarkRead,
    Flag,
    /// Categories that exist already given or taken off.
    Categorize,
    /// Follow-up flags and reminders.
    FollowUp,
    /// A draft saved to Drafts, never sent.
    Draft,
    /// Documents filed in a mail folder as messages: never Deleted Items or Junk Email.
    FileDocuments,
    AddTask,
    ChangeTask,
    /// A command Undo puts back, by its id.
    Command {
        id: String,
    },
    /// One tool of one MCP server called without asking (fork issue 151): the server by its
    /// id, the tool by its name, and `shape`, a fingerprint of where the server is and of what
    /// the tool said it takes when the person approved it. A server pointed elsewhere, or a tool
    /// that takes something else, is no longer the one approved, and is asked again.
    McpTool {
        server: String,
        tool: String,
        shape: String,
    },
}

impl Allowable {
    /// Those a rule can name, in the order the settings list them (a command's are named by id).
    pub const LISTED: [Allowable; 9] = [
        Allowable::MoveMessages,
        Allowable::MarkRead,
        Allowable::Flag,
        Allowable::Categorize,
        Allowable::FollowUp,
        Allowable::Draft,
        Allowable::FileDocuments,
        Allowable::AddTask,
        Allowable::ChangeTask,
    ];

    /// How the settings and a card name it, in sentence case.
    pub fn label(&self) -> String {
        match self {
            Allowable::MoveMessages => "Moving messages".into(),
            Allowable::MarkRead => "Marking read or unread".into(),
            Allowable::Flag => "Flagging".into(),
            Allowable::Categorize => "Categorising".into(),
            Allowable::FollowUp => "Follow-up flags and reminders".into(),
            Allowable::Draft => "Saving drafts".into(),
            Allowable::FileDocuments => "Filing documents as messages".into(),
            Allowable::AddTask => "Adding tasks".into(),
            Allowable::ChangeTask => "Changing tasks".into(),
            Allowable::Command { id } => format!("Running {id}"),
            Allowable::McpTool { server, tool, .. } => format!("Calling {tool} on MCP server {server}"),
        }
    }

    /// Whether it's whole: a command's id is one line, not empty and not too long (a settings
    /// file written by hand, or damaged, is read as it is).
    fn sound(&self) -> bool {
        match self {
            Allowable::Command { id } => named(id),
            Allowable::McpTool { server, tool, shape } => named(server) && named(tool) && named(shape),
            _ => true,
        }
    }
}

/// Where a rule applies: the Assistant's chats, one automation by its name, one of MailCraft's
/// own agents by its id (every conversation of it, issue #236), or AI agents outside MailCraft
/// (one scope for them all: the name a client gives is its own say).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AllowSource {
    Chats,
    Automation { name: String },
    OutsideAgents,
    Agent { id: String },
}

impl AllowSource {
    /// How a rule's scope says it: "in chats", "in automation Morning sort".
    pub fn label(&self) -> String {
        match self {
            AllowSource::Chats => "in chats".into(),
            AllowSource::Automation { name } => format!("in automation {name}"),
            AllowSource::OutsideAgents => "for outside AI agents".into(),
            AllowSource::Agent { id } => format!("in agent {id}"),
        }
    }

    fn sound(&self) -> bool {
        match self {
            AllowSource::Chats | AllowSource::OutsideAgents => true,
            AllowSource::Automation { name } => named(name),
            // An id, as a name is: checked against the agents kept where the rule is made.
            AllowSource::Agent { id } => named(id),
        }
    }
}

/// Whether `s` can be a command's id or an automation's name in a rule.
fn named(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= NAME_MOST && !s.chars().any(char::is_control)
}

/// A rule the person made: `action`, in `accounts` (never empty: "All accounts" is the accounts
/// there were when it was made, so one added later isn't covered), from `source`, since `since`
/// (Unix seconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowRule {
    pub action: Allowable,
    pub accounts: BTreeSet<String>,
    pub source: AllowSource,
    pub since: i64,
}

impl AllowRule {
    /// How the settings list it: "Moving messages in me@studio.example, in chats", each account
    /// named by `name_of`.
    pub fn label(&self, name_of: impl Fn(&str) -> String) -> String {
        let accounts: Vec<String> = self.accounts.iter().map(|a| name_of(a)).collect();
        format!("{} in {}, {}", self.action.label(), accounts.join(", "), self.source.label())
    }
}

/// The rule a proposal waiting for the person could add, were it approved with "Always allow
/// this": its one kind of change, the accounts it touches, and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub action: Allowable,
    pub accounts: BTreeSet<String>,
    pub source: AllowSource,
}

/// Whether a change is made or asked, and why it's asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Made: the rules that cover it, one for each of its actions.
    Run {
        rules: Vec<usize>,
    },
    Ask(Why),
}

/// Why a change is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The person paused Always allow.
    Paused,
    /// The run was started by arriving mail: never Always allow.
    StartedByMail,
    /// Undo can't put it back (sending, deleting, rules, settings…).
    NotReversible,
    /// No rule covers it.
    NoRule,
    /// The run made as many changes unasked as it may.
    OverRunCap,
    /// The chat's model may no longer read an account it touches.
    AccountOutside,
    /// The plugin it came from may no longer make it.
    PluginRefuses,
}

impl Why {
    /// What the chat and the model are told.
    pub fn said(self) -> &'static str {
        match self {
            Why::Paused => "Always allow is paused, so this change is asked.",
            Why::StartedByMail => "This run was started by an arriving message, so each change is asked.",
            Why::NotReversible => "Undo can't put this change back, so it's always asked.",
            Why::NoRule => "No Always allow rule covers this change.",
            Why::OverRunCap => "This run has made as many changes as it may without asking (30 changes or 500 messages), so the rest are asked.",
            Why::AccountOutside => "This chat's model may no longer read the mail of an account this change touches, so it's asked.",
            Why::PluginRefuses => "The plugin this change came from may no longer make it, so it's asked.",
        }
    }
}

/// What a run made unasked since the person last spoke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunSoFar {
    pub changes: usize,
    pub messages: usize,
}

/// What the session knows of one change, for [`verdict`].
#[derive(Clone, Copy, Debug)]
pub struct Asked<'a> {
    /// The person paused Always allow.
    pub paused: bool,
    /// The chat was started by arriving mail (never cleared).
    pub started_by_mail: bool,
    /// The change as Always allow knows it (both of a mark that sets read and flagged), or none
    /// when Undo can't put it back.
    pub actions: &'a [Allowable],
    /// The accounts it touches.
    pub accounts: &'a BTreeSet<String>,
    /// Where it comes from: a rule of any of these covers it (an agent's conversation that is
    /// also a run of an automation has both scopes).
    pub sources: &'a [AllowSource],
    /// The plugin it came from (if any) still permits it.
    pub plugin_permits: bool,
    /// The chat's model may still read every one of `accounts`.
    pub model_reads: bool,
    /// What the run made unasked so far.
    pub run: RunSoFar,
    /// How many messages this change touches.
    pub messages: usize,
}

/// Whether the change `asked` describes is made or asked, checked in a fixed order: paused,
/// started by mail, reversible, permitted, within the run's caps, and covered by a rule.
pub fn verdict(rules: &[AllowRule], asked: &Asked<'_>) -> Verdict {
    if asked.paused {
        return Verdict::Ask(Why::Paused);
    }
    if asked.started_by_mail {
        return Verdict::Ask(Why::StartedByMail);
    }
    if asked.actions.is_empty() {
        return Verdict::Ask(Why::NotReversible);
    }
    if !asked.plugin_permits {
        return Verdict::Ask(Why::PluginRefuses);
    }
    if !asked.model_reads {
        return Verdict::Ask(Why::AccountOutside);
    }
    let changes = asked.run.changes.saturating_add(1);
    let messages = asked.run.messages.saturating_add(asked.messages);
    if changes > AUTO_CHANGES_MOST || messages > AUTO_MESSAGES_MOST {
        return Verdict::Ask(Why::OverRunCap);
    }
    let covered: Option<Vec<usize>> =
        asked.actions.iter().map(|a| asked.sources.iter().find_map(|source| covering(rules, a, asked.accounts, source))).collect();
    match covered {
        Some(rules) => Verdict::Run { rules },
        None => Verdict::Ask(Why::NoRule),
    }
}

/// The first rule that covers `action` in every one of `accounts`, from `source`: none when
/// `accounts` is empty (a change that names no account is asked). Rules past [`RULES_MOST`] (a
/// settings file written by hand) are not read.
pub fn covering(rules: &[AllowRule], action: &Allowable, accounts: &BTreeSet<String>, source: &AllowSource) -> Option<usize> {
    if accounts.is_empty() || !action.sound() {
        return None;
    }
    rules.iter().take(RULES_MOST).position(|r| r.action == *action && r.source == *source && accounts.is_subset(&r.accounts))
}

/// The first rule that lets `tool` of MCP server `server`, as it stands (`shape`), be called
/// unasked from one of `sources` in a chat holding mail of `accounts`: every one of them among
/// the rule's (a chat that holds no mail yet is covered: a rule names the accounts there were
/// when it was made). Rules past [`RULES_MOST`] are not read.
pub fn tool_covered(
    rules: &[AllowRule],
    (server, tool, shape): (&str, &str, &str),
    accounts: &BTreeSet<String>,
    sources: &[AllowSource],
) -> Option<usize> {
    let action = Allowable::McpTool { server: server.to_string(), tool: tool.to_string(), shape: shape.to_string() };
    if !action.sound() {
        return None;
    }
    rules.iter().take(RULES_MOST).position(|r| r.action == action && sources.contains(&r.source) && accounts.is_subset(&r.accounts))
}

/// `rules` without those for `tool` of MCP server `server` as it stood before (another
/// `shape`) from `source`: the tool approved again as it is now takes their place.
pub fn without_stale_tool(rules: &[AllowRule], (server, tool, shape): (&str, &str, &str), source: &AllowSource) -> Vec<AllowRule> {
    let stale = |r: &AllowRule| {
        r.source == *source && matches!(&r.action, Allowable::McpTool { server: s, tool: t, shape: was } if s == server && t == tool && was != shape)
    };
    rules.iter().filter(|r| !stale(r)).cloned().collect()
}

/// `rules` with `action` allowed in `accounts` from `source`, since `now`: added to the rule
/// there is for that action and source, else a new rule. Refused when it would make no sound
/// rule, or one more than [`RULES_MOST`].
pub fn with_allowed(
    rules: &[AllowRule],
    action: &Allowable,
    accounts: &BTreeSet<String>,
    source: &AllowSource,
    now: i64,
) -> Result<Vec<AllowRule>, String> {
    if accounts.is_empty() {
        return Err("choose at least one account".into());
    }
    if !action.sound() || !source.sound() || accounts.iter().any(|a| !named(a)) {
        return Err("that isn't a change, account or automation a rule can name".into());
    }
    let same = |r: &AllowRule| r.action == *action && r.source == *source;
    if rules.iter().any(same) {
        return Ok(rules
            .iter()
            .map(|r| if same(r) { AllowRule { accounts: r.accounts.union(accounts).cloned().collect(), ..r.clone() } } else { r.clone() })
            .collect());
    }
    if rules.len() >= RULES_MOST {
        return Err(format!("at most {RULES_MOST} Always allow rules are kept: forget one first"));
    }
    let rule = AllowRule { action: action.clone(), accounts: accounts.clone(), source: source.clone(), since: now };
    Ok(rules.iter().cloned().chain(std::iter::once(rule)).collect())
}

/// `rules` with `action` no longer allowed in `accounts` from `source`; a rule left with no
/// account goes.
pub fn without_allowed(rules: &[AllowRule], action: &Allowable, accounts: &BTreeSet<String>, source: &AllowSource) -> Vec<AllowRule> {
    rules
        .iter()
        .map(|r| {
            if r.action == *action && r.source == *source {
                AllowRule { accounts: r.accounts.difference(accounts).cloned().collect(), ..r.clone() }
            } else {
                r.clone()
            }
        })
        .filter(|r| !r.accounts.is_empty())
        .collect()
}

/// `rules` without account `id` (removed): a rule left with none goes.
pub fn without_account(rules: &[AllowRule], id: &str) -> Vec<AllowRule> {
    rules
        .iter()
        .map(|r| AllowRule { accounts: r.accounts.iter().filter(|a| a.as_str() != id).cloned().collect(), ..r.clone() })
        .filter(|r| !r.accounts.is_empty())
        .collect()
}

/// `rules` with automation `was` renamed `now`: its rules carried over, each joined to one the
/// new name had already for the same change.
pub fn with_automation_renamed(rules: &[AllowRule], was: &str, now: &str) -> Vec<AllowRule> {
    let mut out: Vec<AllowRule> = Vec::with_capacity(rules.len());
    for r in rules {
        let r = match &r.source {
            AllowSource::Automation { name } if name == was => AllowRule { source: AllowSource::Automation { name: now.to_string() }, ..r.clone() },
            _ => r.clone(),
        };
        match out.iter().position(|o| o.action == r.action && o.source == r.source) {
            Some(at) => {
                let joined = out.get(at).map(|o| AllowRule { accounts: o.accounts.union(&r.accounts).cloned().collect(), ..o.clone() });
                if let (Some(slot), Some(joined)) = (out.get_mut(at), joined) {
                    *slot = joined;
                }
            }
            None => out.push(r),
        }
    }
    out
}

/// The rules as the settings file has them: one this version can't read (a kind of change a
/// newer one added, or damaged) is left out rather than losing every other setting with it
/// (none at all when they aren't a list), and none past [`RULES_MOST`] is read.
pub fn rules_read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<AllowRule>, D::Error> {
    let serde_json::Value::Array(given) = serde_json::Value::deserialize(d)? else { return Ok(Vec::new()) };
    Ok(given.into_iter().filter_map(|v| serde_json::from_value(v).ok()).take(RULES_MOST).collect())
}

/// `rules` without agent `id`'s (deleted).
pub fn without_agent(rules: &[AllowRule], id: &str) -> Vec<AllowRule> {
    rules.iter().filter(|r| !matches!(&r.source, AllowSource::Agent { id: of } if of == id)).cloned().collect()
}

/// `rules` without automation `name`'s (deleted).
pub fn without_automation(rules: &[AllowRule], name: &str) -> Vec<AllowRule> {
    rules.iter().filter(|r| !matches!(&r.source, AllowSource::Automation { name: n } if n == name)).cloned().collect()
}

#[cfg(test)]
mod tests;
