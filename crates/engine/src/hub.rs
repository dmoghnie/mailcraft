//! The business hub's deals as the window has them. A deal links to a contact, MailCraft's own
//! tasks and conversations by their keys, never copies of them: tasks stay in the accounts' data
//! and keep syncing. The agents' store (desktop only) is the one home of deals; the window holds
//! a copy of them, and the changes the person approved on their way there, sent one batch at a
//! time ([`Hub::take`]) and answered with every deal as the store keeps them ([`Hub::stored`]).
//! Without the store (the web, the phones) there is no hub, and nothing offers it.

use serde::{Deserialize, Serialize};

/// The most characters of a title and of an organisation.
pub const TITLE_MOST: usize = 200;
/// The most tasks and messages one deal links to, and deals kept: the store's bounds.
pub const LINKS_MOST: usize = 64;
pub const DEALS_MOST: usize = 2000;
/// The most moves of linked messages the window remembers ([`Hub::followed`]).
const FOLLOWED_KEPT: usize = 1024;
/// How long a batch the store couldn't take waits before it's sent again, in seconds.
const RETRY_SECS: i64 = 30;

/// Where a deal stands: the first two are open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    #[default]
    Lead,
    Proposal,
    Won,
    Lost,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Lead, Stage::Proposal, Stage::Won, Stage::Lost];

    /// Its word, as the store and the tools have it.
    pub fn code(self) -> &'static str {
        match self {
            Stage::Lead => "lead",
            Stage::Proposal => "proposal",
            Stage::Won => "won",
            Stage::Lost => "lost",
        }
    }

    pub fn from_code(code: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.code() == code)
    }

    /// Still being worked on: a lead or a proposal.
    pub fn open(self) -> bool {
        matches!(self, Stage::Lead | Stage::Proposal)
    }
}

/// A contact already in MailCraft: its account and uid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub account: String,
    pub uid: String,
}

/// What a deal links to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    /// One of MailCraft's tasks, by its uid.
    Task,
    /// A message, by its key (`MessageKey::to_id`): the conversation it's part of.
    Message,
}

/// A task or a message a deal links to, of an account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub kind: LinkKind,
    pub account: String,
    pub item: String,
    /// A message's Message-ID, once known: a move gives a message a new key, and the link finds
    /// it again by this ([`crate::Session::follow_deal_links`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

impl Link {
    /// Task `uid` of `account`.
    pub fn task(account: &str, uid: &str) -> Link {
        Link { kind: LinkKind::Task, account: account.to_string(), item: uid.to_string(), message_id: None }
    }

    /// The message `key` names, with its Message-ID when it has one.
    pub fn message(key: &mailcraft_model::MessageKey, message_id: &str) -> Link {
        let message_id = Some(message_id.trim()).filter(|id| message_id_ok(id)).map(str::to_string);
        Link { kind: LinkKind::Message, account: key.account.clone(), item: key.to_id(), message_id }
    }

    /// Whether it's to the same task or message as `other`, whatever each knows of its
    /// Message-ID.
    pub fn same(&self, other: &Link) -> bool {
        self.kind == other.kind && self.account == other.account && self.item == other.item
    }
}

/// A deal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Deal {
    pub uid: String,
    pub title: String,
    pub organisation: String,
    pub contact: Option<Contact>,
    pub stage: Stage,
    /// An amount (`12500.00`) and its currency's code (`EUR`), both or neither.
    pub value: Option<String>,
    pub currency: Option<String>,
    /// The next step's day, `YYYY-MM-DD`.
    pub next_step: Option<String>,
    /// What it links to (the store's; a save leaves them as they are).
    pub links: Vec<Link>,
    /// The agent session whose change it last took, if one's did: none, the person's own or
    /// MailCraft's AI's that they approved.
    pub by: Option<i64>,
}

impl Deal {
    /// Its accounts: its contact's and its links'.
    pub fn accounts(&self) -> impl Iterator<Item = &str> {
        self.contact.iter().map(|c| c.account.as_str()).chain(self.links.iter().map(|l| l.account.as_str()))
    }

    /// The links of `kind`.
    pub fn linked(&self, kind: LinkKind) -> impl Iterator<Item = &Link> {
        self.links.iter().filter(move |l| l.kind == kind)
    }
}

/// A change on its way to the store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum HubWrite {
    /// A deal made or changed: every field as it should be (its links stay).
    Save { deal: Deal },
    /// Deal `deal` (its uid) linked to `link`.
    Link { deal: String, link: Link },
    /// Deal `deal`'s link to `link` taken off: by hand, or as Undo of a link.
    Unlink { deal: String, link: Link },
    /// Deal `deal`'s link to the message keyed `from` now to `to`, the message's key now, with its
    /// Message-ID: the message moved, or (`from` and `to` the same) its Message-ID was learnt.
    Follow {
        deal: String,
        from: String,
        to: String,
        #[serde(rename = "messageId")]
        message_id: String,
    },
}

fn plain(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// The day `day` (`YYYY-MM-DD`) is, as days since 1970-01-01: none when the calendar hasn't it.
pub fn day_of(day: &str) -> Option<i64> {
    let mut parts = day.splitn(3, '-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if y.len() != 4 || m.len() != 2 || d.len() != 2 || !day.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return None;
    }
    let (y, m, d) = (y.parse::<i64>().ok()?, m.parse::<u32>().ok()?, d.parse::<u32>().ok()?);
    let n = mailcraft_model::dates::days_from_civil(y, m, d);
    (y >= 1 && mailcraft_model::dates::civil_from_days(n) == (y, m, d)).then_some(n)
}

/// Whether `day` is a day written `YYYY-MM-DD` that the calendar has.
pub fn day_ok(day: &str) -> bool {
    day_of(day).is_some()
}

/// An amount as the store keeps it: digits, and up to four after a point.
pub fn amount_ok(value: &str) -> bool {
    let (whole, part) = value.split_once('.').unwrap_or((value, "0"));
    (1..=15).contains(&whole.len())
        && whole.bytes().all(|b| b.is_ascii_digit())
        && (1..=4).contains(&part.len())
        && part.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `uid` can name a deal.
pub fn uid_ok(uid: &str) -> bool {
    (1..=128).contains(&uid.len()) && uid.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'@' | b'-'))
}

/// `deal` checked as the store checks it, or why it can't be kept.
pub fn check(deal: &Deal) -> Result<(), String> {
    if !uid_ok(&deal.uid) {
        return Err("its id isn't one a deal can have".into());
    }
    let title = deal.title.trim();
    if title.is_empty() || !plain(title, TITLE_MOST) {
        return Err(format!("a title is 1 to {TITLE_MOST} characters"));
    }
    if !plain(&deal.organisation, TITLE_MOST) {
        return Err(format!("an organisation is at most {TITLE_MOST} characters"));
    }
    if deal.contact.as_ref().is_some_and(|c| c.account.is_empty() || c.uid.is_empty() || !plain(&c.account, 256) || !plain(&c.uid, 1024)) {
        return Err("a contact is one of the person's contacts".into());
    }
    match (&deal.value, &deal.currency) {
        (None, None) => {}
        (Some(v), Some(c)) if amount_ok(v) && c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()) => {}
        _ => return Err("a value is an amount, such as 12500.00, with its currency's three-letter code (EUR, USD)".into()),
    }
    if deal.next_step.as_deref().is_some_and(|d| !day_ok(d)) {
        return Err("the next step is a day, YYYY-MM-DD".into());
    }
    Ok(())
}

/// The most characters of a Message-ID a link keeps: the longest line a message may have.
pub const MESSAGE_ID_MOST: usize = 998;

/// Whether `id` can be kept as a message's Message-ID.
pub fn message_id_ok(id: &str) -> bool {
    !id.is_empty() && plain(id, MESSAGE_ID_MOST) && !id.contains(char::is_whitespace)
}

/// `link` checked: a message's key starts with its account; a Message-ID is a message's.
pub fn check_link(link: &Link) -> Result<(), String> {
    let keyed = match link.kind {
        LinkKind::Task => link.message_id.is_none(),
        LinkKind::Message => {
            link.item.strip_prefix(link.account.as_str()).is_some_and(|rest| rest.starts_with(':'))
                && link.message_id.as_deref().is_none_or(message_id_ok)
        }
    };
    if !keyed || link.account.is_empty() || link.item.is_empty() || !plain(&link.account, 256) || !plain(&link.item, 2048) {
        return Err("a link is a task or a message, by its account and key".into());
    }
    Ok(())
}

/// The deal `uid` names in `deals`, to change.
fn kept<'a>(deals: &'a mut [Deal], uid: &str) -> Result<&'a mut Deal, String> {
    deals.iter_mut().find(|d| d.uid == uid).ok_or_else(|| "that deal isn't in the hub".into())
}

/// The message link `from` of `deal` made `to`, with `message_id`: merged into a link to `to`
/// the deal has already. A link the deal no longer has is left be: it changed meanwhile.
fn follow(deal: &mut Deal, from: &str, to: &str, message_id: &str) -> Result<(), String> {
    let Some(at) = deal.links.iter().position(|l| l.kind == LinkKind::Message && l.item == from) else { return Ok(()) };
    let account = deal.links.get(at).map(|l| l.account.clone()).unwrap_or_default();
    let moved = Link { kind: LinkKind::Message, account, item: to.to_string(), message_id: Some(message_id.to_string()) };
    check_link(&moved)?;
    match deal.links.iter().position(|l| l.same(&moved)) {
        Some(there) if there != at => {
            if let Some(l) = deal.links.get_mut(there) {
                l.message_id.get_or_insert(message_id.to_string());
            }
            deal.links.remove(at);
        }
        _ => {
            if let Some(l) = deal.links.get_mut(at) {
                *l = moved;
            }
        }
    }
    Ok(())
}

/// `write` made in `deals`, as the store makes it.
fn apply(deals: &mut Vec<Deal>, write: &HubWrite) -> Result<(), String> {
    match write {
        HubWrite::Save { deal } => {
            check(deal)?;
            let full = deals.len() >= DEALS_MOST;
            match deals.iter_mut().find(|d| d.uid == deal.uid) {
                Some(kept) => *kept = Deal { links: std::mem::take(&mut kept.links), by: None, ..deal.clone() },
                None if full => return Err(format!("the hub keeps at most {DEALS_MOST} deals")),
                None => deals.push(Deal { links: Vec::new(), by: None, ..deal.clone() }),
            }
        }
        HubWrite::Link { deal, link } => {
            check_link(link)?;
            let kept = kept(deals, deal)?;
            if !kept.links.iter().any(|l| l.same(link)) {
                if kept.links.len() >= LINKS_MOST {
                    return Err(format!("a deal links to at most {LINKS_MOST} tasks and messages"));
                }
                kept.links.push(link.clone());
            }
        }
        HubWrite::Unlink { deal, link } => kept(deals, deal)?.links.retain(|l| !l.same(link)),
        HubWrite::Follow { deal, from, to, message_id } => follow(kept(deals, deal)?, from, to, message_id)?,
    }
    Ok(())
}

/// Why the store didn't keep a batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotKept {
    /// The store couldn't be reached, or was busy: the batch is sent again a little later.
    Unavailable(String),
    /// The store answered no to the batch, all of it, and gave every deal as it keeps them. The
    /// batch is dropped: sent again it would be refused again, and hold back every change
    /// approved after it.
    Refused { why: String, deals: Vec<Deal> },
}

/// The window's copy of the deals, and the changes on their way to the store.
#[derive(Debug, Default)]
pub struct Hub {
    /// The store is there to keep them: the desktop app asks it.
    available: bool,
    deals: Vec<Deal>,
    /// The store has given its deals at least once.
    loaded: bool,
    /// Approved, not sent yet.
    outbox: Vec<HubWrite>,
    /// Sent, not answered yet.
    sending: Vec<HubWrite>,
    asking: bool,
    /// The answer on its way is of the store before a restore: it's let go unread.
    stale: bool,
    /// The deals are read again with the next batch: an agent's change went to the store.
    reload: bool,
    /// Why the last batch wasn't kept, and when it's tried again.
    error: Option<String>,
    retry_at: i64,
    /// Why a change approved wasn't kept and was let go: the store refused it, or the deal it
    /// changes is no longer there.
    refused: Option<String>,
    /// The messages (their keys) open deals link to that are gone: not where they were, and
    /// nowhere else in their account by their Message-ID ([`crate::Session::follow_deal_links`]).
    gone: Vec<String>,
    /// When their links were last followed.
    pub(crate) followed_at: Option<i64>,
    /// How many times the store was restored from a backup: a change undone is put back only
    /// over the deals it was made to.
    restores: u32,
    /// The keys linked messages moved from and to, oldest first: a deal's form opened before a
    /// move still names the message by its old key.
    moves: Vec<(String, String)>,
}

impl Hub {
    /// Whether there's a store to keep deals in.
    pub fn available(&self) -> bool {
        self.available
    }

    /// Whether the store's deals have come.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Every deal, in the order made.
    pub fn deals(&self) -> &[Deal] {
        &self.deals
    }

    /// The deal `uid` names.
    pub fn deal(&self, uid: &str) -> Option<&Deal> {
        self.deals.iter().find(|d| d.uid == uid)
    }

    /// Whether the store keeps everything the window has: its deals came, and nothing is on its
    /// way or waiting to go.
    pub fn settled(&self) -> bool {
        self.loaded && !self.asking && !self.reload && self.outbox.is_empty() && self.error.is_none()
    }

    /// Why the changes couldn't be kept, while they wait to be sent again.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Why the last change let go wasn't kept, until a later batch is.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// Whether the message keyed `item` that a deal links to is gone: found neither where it was
    /// nor anywhere else in its account. One not found yet, its folder not read, isn't.
    pub fn gone(&self, item: &str) -> bool {
        self.gone.iter().any(|g| g == item)
    }

    /// How many times the store was restored from a backup ([`Hub::restored`]).
    pub(crate) fn restores(&self) -> u32 {
        self.restores
    }

    /// The key a linked message once keyed `item` has now: where its moves since took it.
    pub fn followed(&self, item: &str) -> String {
        let mut key = item;
        for (from, to) in &self.moves {
            if from == key {
                key = to;
            }
        }
        key.to_string()
    }

    /// The key the linked message keyed `item` now had when it was first linked (as far as the
    /// moves remembered go): the same for every key it has had, so a deal's form opened before
    /// a move is seen to name the same message.
    pub fn first_key(&self, item: &str) -> String {
        let mut key = item;
        for (from, to) in self.moves.iter().rev() {
            if to == key {
                key = from;
            }
        }
        key.to_string()
    }

    pub(crate) fn set_gone(&mut self, gone: Vec<String>) {
        self.gone = gone;
    }

    /// A change the person approved: made in the window's copy at once, kept by the store with
    /// the next batch.
    pub fn write(&mut self, write: HubWrite) -> Result<(), String> {
        if !self.available {
            return Err("there's no store for deals here: they're kept by MailCraft on a computer".into());
        }
        apply(&mut self.deals, &write)?;
        if let HubWrite::Follow { from, to, .. } = &write
            && from != to
        {
            if self.moves.len() >= FOLLOWED_KEPT {
                self.moves.remove(0);
            }
            self.moves.push((from.clone(), to.clone()));
        }
        self.outbox.push(write);
        Ok(())
    }

    /// Changes the person made by hand, all of them or, when one can't be made, none.
    pub fn write_all(&mut self, writes: Vec<HubWrite>) -> Result<(), String> {
        let mut trial = self.deals.clone();
        for write in &writes {
            apply(&mut trial, write)?;
        }
        for write in writes {
            self.write(write)?;
        }
        Ok(())
    }

    /// Read the deals again with the next batch.
    pub fn reload(&mut self) {
        self.reload = true;
    }

    /// The store was restored from a backup: its deals are the backup's now. What the window
    /// had, the changes approved and not yet kept, and the answer on its way are all of the store
    /// before it, so they're let go, and the deals are read again before any is offered. A change
    /// kept on the window's copy would otherwise save stale fields over a restored deal, or link
    /// one the restore took away, which the store refuses.
    pub fn restored(&mut self) {
        self.stale = self.asking;
        self.deals.clear();
        self.loaded = false;
        self.outbox.clear();
        self.sending.clear();
        self.reload = true;
        self.error = None;
        self.retry_at = 0;
        self.refused = None;
        self.gone.clear();
        self.followed_at = None;
        self.restores = self.restores.wrapping_add(1);
        self.moves.clear();
    }

    /// The batch to send the store now, at `now`: the store is there. None while one is on its
    /// way, or when nothing is to be sent or read.
    pub fn take(&mut self, now: i64) -> Option<Vec<HubWrite>> {
        self.available = true;
        let wanted = !self.loaded || self.reload || !self.outbox.is_empty();
        if self.asking || !wanted || (self.error.is_some() && now < self.retry_at) {
            return None;
        }
        self.asking = true;
        self.reload = false;
        self.sending = std::mem::take(&mut self.outbox);
        Some(self.sending.clone())
    }

    /// The store's answer to the batch sent, at `now`: every deal as it keeps them, then what was
    /// approved since made again over them. A batch the store couldn't take for being away is
    /// sent again a little later; one it refused is let go.
    pub fn stored(&mut self, answer: Result<Vec<Deal>, NotKept>, now: i64) {
        self.asking = false;
        if std::mem::take(&mut self.stale) {
            return;
        }
        match answer {
            Ok(deals) => {
                self.sending.clear();
                self.error = None;
                self.refused = None;
                self.take_deals(deals);
            }
            Err(NotKept::Refused { why, deals }) => {
                self.sending.clear();
                self.error = None;
                self.refused = Some(why);
                self.take_deals(deals);
            }
            Err(NotKept::Unavailable(why)) => {
                let mut again = std::mem::take(&mut self.sending);
                again.append(&mut self.outbox);
                self.outbox = again;
                self.error = Some(why);
                self.retry_at = now.saturating_add(RETRY_SECS);
            }
        }
    }

    /// `deals` as the store keeps them, with what was approved since made again over them; a
    /// change that no longer can be (its deal is gone) is let go, said as refused.
    fn take_deals(&mut self, deals: Vec<Deal>) {
        self.loaded = true;
        self.deals = deals;
        let (deals, mut dropped) = (&mut self.deals, None);
        self.outbox.retain(|write| apply(deals, write).map_err(|why| dropped = Some(why)).is_ok());
        if dropped.is_some() {
            self.refused = dropped;
        }
    }
}

#[cfg(test)]
mod tests;
