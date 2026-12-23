//! Always allow in a chat (design C): what the session knows of a proposed change, for the
//! verdict `crate::allowing` gives in its fixed order, and the proposals a rule covers made at
//! once, each kept in the run's changeset with what puts it back. Runs started by arriving mail
//! never use it, and neither does anything Undo can't put back (sending, deleting, Junk Email,
//! rules, settings): those stay cards for the person.

use std::collections::BTreeSet;

use mailcraft_model::{FolderRole, MessageKey};

use super::changeset::{MadeBy, MadeUnder};
use super::*;
use crate::allowing::{AllowSource, Allowable, Asked, Offer, Verdict, Why};
use crate::session::MoveTarget;

/// Tools whose proposals are never made unasked, whatever they'd change: they're approved on
/// paths of their own. A site approved for Chrome (`tools/chrome.rs`) holds for its connection
/// alone, never as an Always allow rule; a folder files are saved into says itself whether it
/// asks (`settings/folders.rs`), and no rule says otherwise.
pub(in crate::session::ai::assistant) const NEVER: [&str; 17] = [
    script::MCP,
    script::CALL_MCP_TOOL,
    skills::USE_SKILL,
    script::KEEP_SCRIPT,
    tools::CHROME_TOOLS[0],
    tools::CHROME_TOOLS[1],
    tools::CHROME_TOOLS[2],
    tools::CHROME_TOOLS[3],
    tools::CHROME_TOOLS[4],
    tools::CHROME_TOOLS[5],
    tools::CHROME_TOOLS[6],
    tools::CHROME_TOOLS[7],
    tools::CHROME_TOOLS[8],
    tools::CHROME_TOOLS[9],
    tools::CHROME_TOOLS[10],
    tools::CHROME_TOOLS[11],
    tools::SAVE_TO_FOLDER,
];

impl Session {
    /// `change` as Always allow knows it: its kinds of change and the accounts it touches; why
    /// none covers it when Undo can't put it back.
    pub(in crate::session::ai::assistant) fn allowable(&self, change: &Change) -> Result<(Vec<Allowable>, BTreeSet<String>), Why> {
        let of_keys = |keys: &[MessageKey]| keys.iter().map(|k| k.account.clone()).collect::<BTreeSet<String>>();
        match change {
            Change::Move { keys, to } => {
                let bin = |k: &MessageKey| match to {
                    MoveTarget::Role(r) => matches!(r, FolderRole::Trash | FolderRole::Junk),
                    MoveTarget::Folder(f) => self.in_bin(&k.account, f),
                };
                if keys.iter().any(bin) {
                    return Err(Why::NotReversible);
                }
                Ok((vec![Allowable::MoveMessages], of_keys(keys)))
            }
            Change::Mark { keys, read, flagged } => {
                let actions = [read.map(|_| Allowable::MarkRead), flagged.map(|_| Allowable::Flag)].into_iter().flatten().collect();
                Ok((actions, of_keys(keys)))
            }
            Change::Categorize { keys, .. } => Ok((vec![Allowable::Categorize], of_keys(keys))),
            Change::FollowUp { keys, .. } => Ok((vec![Allowable::FollowUp], of_keys(keys))),
            Change::Write { draft: true, reply_to, account, .. } => {
                let account = self.draft_account(reply_to.as_ref(), account.as_deref()).ok_or(Why::NotReversible)?;
                Ok((vec![Allowable::Draft], BTreeSet::from([account])))
            }
            Change::Pim { change, .. } => match change.as_ref() {
                pim_changes::PimChange::AddTask { account, deal: None, .. } => Ok((vec![Allowable::AddTask], BTreeSet::from([account.clone()]))),
                pim_changes::PimChange::ChangeTask { found: Found::Task { account, .. }, .. } => {
                    Ok((vec![Allowable::ChangeTask], BTreeSet::from([account.clone()])))
                }
                _ => Err(Why::NotReversible),
            },
            // A command Undo puts back, but for deletes, Junk Email, events and contacts (asked
            // each time, as the owner chose): `crate::allowing::reach::coverable`.
            Change::Command { id, accounts, .. } => match self.registry().get(id) {
                Some(spec) if crate::allowing::reach::coverable(spec) => Ok((vec![Allowable::Command { id: id.clone() }], accounts.clone())),
                _ => Err(Why::NotReversible),
            },
            // Documents filed as messages, which Undo deletes again: never into Deleted Items or
            // Junk Email (checked as it's proposed too), and a second copy of one filed before
            // is the person's to decide each time.
            Change::File(f) if self.in_bin(&f.account, &f.folder) => Err(Why::NotReversible),
            Change::File(f) if f.again() => Err(Why::NoRule),
            Change::File(f) => Ok((vec![Allowable::FileDocuments], BTreeSet::from([f.account.clone()]))),
            Change::Write { draft: false, .. }
            | Change::Delete { .. }
            | Change::Folder(_)
            | Change::Rule(_)
            | Change::RuleChanged { .. }
            | Change::RuleDeleted(_)
            | Change::Keep(..)
            | Change::Retire { .. }
            | Change::Instructions { .. }
            // Making an agent is never done unasked (`new_agent.rs`).
            | Change::Agent(_)
            // A message in an open loop goes out through its thread approval (`loops/sending.rs`),
            // never through Always allow: sending is always asked otherwise.
            | Change::LoopSend(_)
            // Starting one sends its first message, and approves what it sends after.
            | Change::StartLoop(..) => Err(Why::NotReversible),
        }
    }

    /// Whether folder `path` of `account` is its Deleted Items or Junk Email, or a folder in
    /// either (a folder deleted goes into Deleted Items whole): what's there can be emptied or
    /// expire for good, so a move there is never made unasked.
    pub(crate) fn in_bin(&self, account: &str, path: &str) -> bool {
        let Some(a) = self.account(account) else { return false };
        let delimiter = self.delimiter(account);
        [FolderRole::Trash, FolderRole::Junk]
            .iter()
            .filter_map(|r| a.folder(*r))
            .any(|bin| path == bin.path || delimiter.is_some_and(|d| path.strip_prefix(bin.path.as_str()).is_some_and(|rest| rest.starts_with(d))))
    }

    /// Where `chat`'s changes come from, for a rule (design 5.5): the first is the scope a rule
    /// made from one of its cards takes, and a rule of any of them covers a change.
    ///
    /// - A run of an automation: that automation by name, as before there were agents, and
    ///   its agent where that isn't the Assistant.
    /// - A chat begun by hand: the Assistant's chats, or its agent.
    /// - None for a chat something else started that names no automation (a loop's, or an
    ///   automation's kept before it was said): no rule covers it.
    pub(in crate::session::ai::assistant) fn allow_sources(&self, chat: &Chat) -> Vec<AllowSource> {
        let agent = self.agent_now(chat);
        let its = (!agent.built_in()).then(|| AllowSource::Agent { id: agent.id.clone() });
        match (&chat.automation, chat.automation_origin) {
            (Some(name), _) => std::iter::once(AllowSource::Automation { name: name.clone() }).chain(its).collect(),
            (None, Some(_)) => Vec::new(),
            (None, None) => vec![its.unwrap_or(AllowSource::Chats)],
        }
    }

    /// Whether `change`, proposed by `call` in `chat`, is made unasked or asked, and why: the
    /// checks of [`crate::allowing::verdict`], in its fixed order.
    fn verdict_on(&self, chat: &Chat, call: &AiToolCall, change: &Change) -> Verdict {
        let paused = self.prefs.ai.always_paused;
        if paused || chat.started_by_mail {
            return Verdict::Ask(if paused { Why::Paused } else { Why::StartedByMail });
        }
        if let Some(v) = self.thread_grant_for(chat, change) {
            return v;
        }
        let (actions, accounts) = match self.allowable(change) {
            Ok(a) => a,
            Err(why) => return Verdict::Ask(why),
        };
        let sources = self.allow_sources(chat);
        if sources.is_empty() {
            return Verdict::Ask(Why::NoRule);
        }
        let asked = Asked {
            paused,
            started_by_mail: chat.started_by_mail,
            actions: &actions,
            accounts: &accounts,
            sources: &sources,
            plugin_permits: self.proposal_permitted(chat, call),
            model_reads: accounts.iter().all(|a| self.readable_by(chat, a).is_ok()),
            run: chat.made_unasked(),
            messages: change.touches(),
        };
        crate::allowing::verdict(&self.prefs.ai.always, &asked)
    }

    /// The seam for a conversation the person approved (decision 1, the sending batch's): a
    /// verdict for a change it covers. None yet: nothing is covered so.
    fn thread_grant_for(&self, _chat: &Chat, _change: &Change) -> Option<Verdict> {
        None
    }

    /// The changes `chat` proposed from run `start` on that a rule of the person's covers, made
    /// now and kept in the run's changeset: their cards say so, and the model hears they were
    /// made. The rest wait for the person. How many were made.
    pub(in crate::session::ai::assistant) fn allow_by_policy(&mut self, chat: &mut Chat, start: usize) -> usize {
        if self.prefs.ai.always.is_empty() || chat.started_by_mail {
            return 0;
        }
        let ids: HashSet<String> = chat.runs.iter().skip(start).filter(|r| r.state == RunState::Proposed).map(|r| r.call.clone()).collect();
        let mut open: Vec<AiToolCall> = chat.proposals().into_iter().filter(|c| ids.contains(&c.id) && !NEVER.contains(&c.name.as_str())).collect();
        open.sort_by_key(|c| made_order(&c.name));
        let planned = self.folders_proposed(chat);
        let mut made = 0usize;
        for c in open {
            let Ok(change) = self.change_to_make(chat, &c.name, &c.input, &planned) else { continue };
            let Verdict::Run { rules } = self.verdict_on(chat, &c, &change) else { continue };
            let under =
                rules.first().and_then(|at| self.prefs.ai.always.get(*at)).map(|r| MadeUnder { action: r.action.clone(), source: r.source.clone() });
            if !chat.has_room() {
                break;
            }
            let what = chat.run(&c.id).map(|r| r.what.clone()).unwrap_or_default();
            let messages = change.touches();
            let (state, result, found) = match self.make_recorded(chat, &c.id, &what, messages, MadeBy::Always, change) {
                Ok((done, found)) => (RunState::Done, done, found),
                Err(why) => (RunState::Failed, why, Vec::new()),
            };
            if let Some(r) = chat.run_mut(&c.id) {
                r.state = state;
                r.result = result;
                r.found = found;
                r.by_always = true;
            }
            if let Some(under) = under {
                chat.keep_under(&c.id, under);
            }
            made = made.saturating_add(1);
        }
        made
    }

    /// Why `chat`'s proposal `call` waits for the person, where it does: the reason no Always
    /// allow rule made it (fork issue 188), for its card to say. What Undo can't put back says
    /// so whatever else holds (pausing isn't why a delete is asked); `change`, what it would
    /// make, where that's one of the mailbox's. None: a rule covers it as things are now (one
    /// made since it was proposed).
    pub(in crate::session::ai::assistant) fn asked_why(&mut self, chat: &Chat, call: &AiToolCall, change: Option<&Change>) -> Option<Why> {
        // An MCP server's tool: asked until the person always allows it (`script/mcp/trust.rs`).
        if call.name == script::CALL_MCP_TOOL {
            return self.mcp_call_asked_why(chat, call);
        }
        let Some(change) = change.filter(|_| !NEVER.contains(&call.name.as_str())) else { return Some(Why::NotReversible) };
        if let Err(why) = self.allowable(change) {
            return Some(why);
        }
        match self.verdict_on(chat, call, change) {
            Verdict::Ask(why) => Some(why),
            Verdict::Run { .. } => None,
        }
    }

    /// Whether `chat`'s proposal `call` could be always allowed from now on (the card's "Always
    /// allow this"): one Undo puts back, not from a run arriving mail started; the rule it would
    /// add, or why not.
    pub(in crate::session::ai::assistant) fn always_offer(&mut self, chat: &Chat, call: &AiToolCall) -> Result<Offer, Why> {
        if chat.started_by_mail {
            return Err(Why::StartedByMail);
        }
        // One tool of one MCP server, as it stands: a rule of its own kind (fork issue 151).
        if call.name == script::CALL_MCP_TOOL {
            return self.mcp_always_offer(chat, call);
        }
        if NEVER.contains(&call.name.as_str()) {
            return Err(Why::NotReversible);
        }
        let planned = self.folders_proposed(chat);
        let change = self.change_to_make(chat, &call.name, &call.input, &planned).map_err(|_| Why::NotReversible)?;
        let source = self.allow_sources(chat).into_iter().next();
        offer_of(chat, &call.name, self.allowable(&change), source)
    }
}

/// The rule `chat`'s proposal by tool `tool` could add, from what Always allow knows of its
/// change (`allowable`): none from a run arriving mail started, from a tool approved on a path of
/// its own, or for a change Undo can't put back.
pub(in crate::session::ai::assistant) fn offer_of(
    chat: &Chat,
    tool: &str,
    allowable: Result<(Vec<Allowable>, BTreeSet<String>), Why>,
    source: Option<AllowSource>,
) -> Result<Offer, Why> {
    if chat.started_by_mail {
        return Err(Why::StartedByMail);
    }
    if NEVER.contains(&tool) {
        return Err(Why::NotReversible);
    }
    let (actions, accounts) = allowable?;
    let source = source.ok_or(Why::NoRule)?;
    // A mark of both read and flagged would need two rules: offered for one kind alone.
    match actions.as_slice() {
        [one] => Ok(Offer { action: one.clone(), accounts, source }),
        _ => Err(Why::NotReversible),
    }
}

#[cfg(test)]
mod tests;
