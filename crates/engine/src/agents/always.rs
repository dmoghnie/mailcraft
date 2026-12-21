//! Always allow for AI agents outside MailCraft (design G, section 5): the same rules as MailCraft's
//! own AI (`crate::allowing`), from one scope of their own ([`AllowSource::OutsideAgents`]: one for
//! every agent, since the name a client gives is its own say). Only changes Undo puts back are
//! covered, each kind in the accounts a rule names: moving mail (never into Deleted Items or Junk
//! Email, nor to another account), marking read or unread, flagging, follow-up flags, categories,
//! a draft saved, tasks added or changed, and the commands `crate::allowing::reach::coverable`
//! accepts. Sending, deleting, Junk Email, rules, settings and every one of
//! [`super::PERSON_ONLY`] are never covered, and neither is a request made after the agent heard
//! of arriving mail (`fromMail`) nor one naming an account kept from agents. Outside agents' own
//! older lists (`agentsAlways`, `agentsAlwaysAll`) stay as the person set them, beside this.
//!
//! The agent names the messages it acts on (`keys`): a rule never covers the window's selection,
//! which the agent doesn't choose. How many changes agents made unasked is counted by the hour
//! ([`HourTally`]), and past [`crate::allowing::AUTO_CHANGES_MOST`] changes or
//! [`crate::allowing::AUTO_MESSAGES_MOST`] messages the rest are asked.

use std::collections::BTreeSet;

use mailcraft_model::{FolderRole, MessageKey};
use serde_json::Value;

use crate::Session;
use crate::allowing::reach::{Target, coverable, target_of};
use crate::allowing::{AllowSource, Allowable, Asked, Offer, RunSoFar, Verdict, Why};

/// How long the count of changes made unasked runs before it starts again, in seconds.
pub const TALLY_SECONDS: i64 = 3600;
/// The most messages one request may name for a rule to cover it (more is asked).
const KEYS_MOST: usize = 500;

/// What agents made unasked in the hour that began at `since` (the session's clock).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HourTally {
    since: i64,
    so_far: RunSoFar,
}

impl HourTally {
    /// What was made unasked in the hour running at `now`: nothing once it's over (or the clock
    /// went back).
    pub fn at(&self, now: i64) -> RunSoFar {
        if now < self.since || now.saturating_sub(self.since) >= TALLY_SECONDS { RunSoFar::default() } else { self.so_far }
    }

    /// The tally with one more change of `messages` made at `now`.
    pub fn with(&self, now: i64, messages: usize) -> HourTally {
        // Nothing made yet: the hour starts with this change.
        let fresh = self.so_far.changes == 0 || now < self.since || now.saturating_sub(self.since) >= TALLY_SECONDS;
        let (since, so_far) = if fresh { (now, RunSoFar::default()) } else { (self.since, self.so_far) };
        HourTally { since, so_far: RunSoFar { changes: so_far.changes.saturating_add(1), messages: so_far.messages.saturating_add(messages) } }
    }
}

/// A change an outside agent asks for, as Always allow knows it: its kinds, the accounts it
/// touches, and how many messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideChange {
    pub actions: Vec<Allowable>,
    pub accounts: BTreeSet<String>,
    pub messages: usize,
}

/// The messages `params` names in `keys`, each one a message's key: none when they aren't given
/// (the command would act on the window's selection) or are too many.
fn named_keys(params: &Value) -> Option<Vec<MessageKey>> {
    let given = params.get("keys")?.as_array()?;
    if given.is_empty() || given.len() > KEYS_MOST {
        return None;
    }
    given.iter().map(|k| k.as_str().and_then(MessageKey::from_id)).collect()
}

/// A string param, given and not blank.
fn given<'a>(params: &'a Value, name: &str) -> Option<&'a str> {
    params.get(name).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty())
}

fn accounts_of(keys: &[MessageKey]) -> BTreeSet<String> {
    keys.iter().map(|k| k.account.clone()).collect()
}

impl Session {
    /// `command` with `params`, asked by an outside agent, as Always allow knows it; why none
    /// covers it otherwise (`Why::NotReversible` for whatever isn't one of the changes a rule may
    /// name, or doesn't name what it acts on).
    pub fn outside_change(&self, command: &str, params: &Value) -> Result<OutsideChange, Why> {
        let registry = self.registry();
        let spec = registry.get(command).ok_or(Why::NotReversible)?;
        // Never one only the person runs, nor one an agent may not ask for at all, nor one whose
        // own question is asked whatever is always allowed (GHSA-j6hp-9m89-5m2c), nor one that
        // leaves an encrypted message's text in clear (upstream's twenty-ninth review).
        if self.agent_command(command).is_err()
            || spec.must_ask
            || spec.asks.is_some_and(|asks| asks(self, params))
            || self.agents_text_in_clear(command, params)
        {
            return Err(Why::NotReversible);
        }
        let keyed = |action: Allowable| {
            let keys = named_keys(params).ok_or(Why::NotReversible)?;
            Ok(OutsideChange { actions: vec![action], accounts: accounts_of(&keys), messages: keys.len() })
        };
        match command {
            "mail.move" => self.outside_move(params),
            "mail.markRead" | "mail.markUnread" | "mail.toggleRead" => keyed(Allowable::MarkRead),
            "mail.flag" => {
                let follow_up = ["due", "reminder", "complete"].iter().any(|k| params.get(*k).is_some());
                keyed(if follow_up { Allowable::FollowUp } else { Allowable::Flag })
            }
            "mail.categorize" => keyed(Allowable::Categorize),
            "compose.saveDraft" => {
                let account = self.compose.as_ref().map(|c| c.account.clone()).filter(|a| !a.is_empty()).ok_or(Why::NotReversible)?;
                Ok(OutsideChange { actions: vec![Allowable::Draft], accounts: BTreeSet::from([account]), messages: 0 })
            }
            "task.create" => {
                let account = given(params, "account").filter(|a| self.account(a).is_some()).ok_or(Why::NotReversible)?;
                Ok(OutsideChange { actions: vec![Allowable::AddTask], accounts: BTreeSet::from([account.to_string()]), messages: 0 })
            }
            "task.update" => {
                let found = given(params, "uid").and_then(|uid| self.find_task(uid)).ok_or(Why::NotReversible)?;
                Ok(OutsideChange { actions: vec![Allowable::ChangeTask], accounts: BTreeSet::from([found.account.clone()]), messages: 0 })
            }
            _ if coverable(spec) => self.outside_command(command, params),
            _ => Err(Why::NotReversible),
        }
    }

    /// `mail.move` of the messages `params` names: covered only into a folder of their own
    /// account that isn't Deleted Items or Junk Email (nor in either).
    fn outside_move(&self, params: &Value) -> Result<OutsideChange, Why> {
        let keys = named_keys(params).ok_or(Why::NotReversible)?;
        let folder = given(params, "folder").ok_or(Why::NotReversible)?;
        let accounts = accounts_of(&keys);
        // Into another account: copied there, then deleted where it was.
        if given(params, "account").is_some_and(|a| accounts.iter().any(|k| k != a)) {
            return Err(Why::NotReversible);
        }
        let bin = match folder.strip_prefix("role:") {
            Some(code) => FolderRole::from_code(code).is_none_or(|r| matches!(r, FolderRole::Trash | FolderRole::Junk)),
            None => accounts.iter().any(|a| self.in_bin(a, folder)),
        };
        if bin {
            return Err(Why::NotReversible);
        }
        Ok(OutsideChange { actions: vec![Allowable::MoveMessages], messages: keys.len(), accounts })
    }

    /// A command a rule may name by its id: what its params say it acts on, which must be given.
    fn outside_command(&self, command: &str, params: &Value) -> Result<OutsideChange, Why> {
        let target = target_of(command).ok_or(Why::NotReversible)?;
        let action = Allowable::Command { id: command.to_string() };
        let one = |a: &str| self.account(a).map(|_| BTreeSet::from([a.to_string()])).ok_or(Why::NotReversible);
        let (accounts, messages) = match target {
            Target::Account(name) | Target::Inbox(name) => (one(given(params, name).ok_or(Why::NotReversible)?)?, 0),
            Target::Folder => {
                let (a, f) = given(params, "account").zip(given(params, "folder")).ok_or(Why::NotReversible)?;
                let total = self.folder(a, f).map(|f| f.total as usize).ok_or(Why::NotReversible)?;
                (one(a)?, total)
            }
            Target::Message(name) => {
                let key = given(params, name).and_then(MessageKey::from_id).ok_or(Why::NotReversible)?;
                (BTreeSet::from([key.account]), 1)
            }
            Target::Messages(name) => {
                let keys = params.get(name).and_then(Value::as_array).filter(|k| !k.is_empty() && k.len() <= KEYS_MOST);
                let keys: Option<Vec<MessageKey>> =
                    keys.and_then(|k| k.iter().map(|x| x.as_str().and_then(MessageKey::from_id)).collect::<Option<Vec<_>>>());
                let keys = keys.ok_or(Why::NotReversible)?;
                (accounts_of(&keys), keys.len())
            }
            Target::Event | Target::ContactGroup => return Err(Why::NotReversible),
        };
        Ok(OutsideChange { actions: vec![action], accounts, messages })
    }

    /// Whether an outside agent's `command` with `params` runs unasked under a rule for outside
    /// agents, and why it's asked otherwise: after arriving mail woke the agent (`from_mail`), never;
    /// else [`crate::allowing::verdict`]'s checks, with every account it touches one agents read,
    /// and what agents made unasked this hour (`so_far`).
    pub fn outside_verdict(&self, command: &str, params: &Value, from_mail: bool, so_far: RunSoFar) -> Verdict {
        let paused = self.prefs.ai.always_paused;
        if paused || from_mail {
            return Verdict::Ask(if paused { Why::Paused } else { Why::StartedByMail });
        }
        if self.prefs.ai.always.iter().all(|r| r.source != AllowSource::OutsideAgents) {
            return Verdict::Ask(Why::NoRule);
        }
        let change = match self.outside_change(command, params) {
            Ok(c) => c,
            Err(why) => return Verdict::Ask(why),
        };
        let asked = Asked {
            paused,
            started_by_mail: from_mail,
            actions: &change.actions,
            accounts: &change.accounts,
            sources: &[AllowSource::OutsideAgents],
            plugin_permits: true,
            model_reads: change.accounts.iter().all(|a| self.account(a).is_some() && self.agent_sees(a)),
            run: so_far,
            messages: change.messages,
        };
        crate::allowing::verdict(&self.prefs.ai.always, &asked)
    }

    /// The rule the asking window's Always allow would add for `command` with `params`: its one
    /// kind of change, in the accounts it touches, for outside agents; none after arriving mail
    /// woke the agent, for what Undo can't put back, or for an account kept from agents.
    pub fn outside_offer(&self, command: &str, params: &Value, from_mail: bool) -> Option<Offer> {
        if from_mail {
            return None;
        }
        let change = self.outside_change(command, params).ok()?;
        if change.accounts.is_empty() || change.accounts.iter().any(|a| self.account(a).is_none() || !self.agent_sees(a)) {
            return None;
        }
        match change.actions.as_slice() {
            [one] => Some(Offer { action: one.clone(), accounts: change.accounts, source: AllowSource::OutsideAgents }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
