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
pub struct Link {
    pub kind: LinkKind,
    pub account: String,
    pub item: String,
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

/// `link` checked: a message's key starts with its account.
pub fn check_link(link: &Link) -> Result<(), String> {
    let keyed = match link.kind {
        LinkKind::Task => true,
        LinkKind::Message => link.item.strip_prefix(link.account.as_str()).is_some_and(|rest| rest.starts_with(':')),
    };
    if !keyed || link.account.is_empty() || link.item.is_empty() || !plain(&link.account, 256) || !plain(&link.item, 2048) {
        return Err("a link is a task or a message, by its account and key".into());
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
            let kept = deals.iter_mut().find(|d| d.uid == *deal).ok_or("that deal isn't in the hub")?;
            if !kept.links.contains(link) {
                if kept.links.len() >= LINKS_MOST {
                    return Err(format!("a deal links to at most {LINKS_MOST} tasks and messages"));
                }
                kept.links.push(link.clone());
            }
        }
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

    /// A change the person approved: made in the window's copy at once, kept by the store with
    /// the next batch.
    pub fn write(&mut self, write: HubWrite) -> Result<(), String> {
        if !self.available {
            return Err("there's no store for deals here: they're kept by MailCraft on a computer".into());
        }
        apply(&mut self.deals, &write)?;
        self.outbox.push(write);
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
mod tests {
    use super::*;

    fn deal(uid: &str, title: &str) -> Deal {
        Deal { uid: uid.into(), title: title.into(), ..Deal::default() }
    }

    fn task(uid: &str) -> Link {
        Link { kind: LinkKind::Task, account: "sample".into(), item: uid.into() }
    }

    /// What's approved shows at once, goes to the store in one batch at a time, and what's
    /// approved while one is on its way stays over the store's answer. A batch the store couldn't
    /// keep is sent again later, before what came after it.
    #[test]
    fn approved_changes_show_at_once_and_reach_the_store_in_order() {
        let mut hub = Hub::default();
        assert!(hub.write(HubWrite::Save { deal: deal("d1", "Rebrand") }).is_err(), "no store, no hub");
        assert_eq!(hub.take(0), Some(Vec::new()), "the deals are read first");
        assert_eq!(hub.take(0), None, "one batch at a time");
        hub.stored(Ok(Vec::new()), 0);
        assert!(hub.loaded() && hub.take(0).is_none(), "nothing to send");
        hub.write(HubWrite::Save { deal: deal("d1", "Rebrand") }).unwrap();
        hub.write(HubWrite::Link { deal: "d1".into(), link: task("t1") }).unwrap();
        assert!(hub.write(HubWrite::Link { deal: "d9".into(), link: task("t1") }).is_err());
        assert_eq!(hub.deals()[0].links, [task("t1")]);
        let sent = hub.take(0).unwrap();
        assert_eq!(sent.len(), 2);
        hub.write(HubWrite::Link { deal: "d1".into(), link: task("t2") }).unwrap();
        hub.stored(Err(NotKept::Unavailable("the store stopped".into())), 100);
        assert_eq!(hub.error(), Some("the store stopped"));
        assert!(hub.take(110).is_none(), "tried again a little later");
        let again = hub.take(130).unwrap();
        assert_eq!(again.len(), 3);
        assert_eq!(again[..2], sent[..]);
        hub.write(HubWrite::Save { deal: Deal { stage: Stage::Won, ..deal("d1", "Rebrand") } }).unwrap();
        let kept = Deal { links: vec![task("t1"), task("t2")], ..deal("d1", "Rebrand") };
        hub.stored(Ok(vec![kept]), 130);
        assert_eq!(hub.deals()[0].stage, Stage::Won, "approved since, over the store's answer");
        assert_eq!(hub.deals()[0].links.len(), 2, "a save keeps the links");
        assert!(hub.error().is_none());
    }

    /// A batch the store refused is let go with the deals it gave, so what's approved after it
    /// still reaches the store; one approved since that can't be made on them is let go too.
    #[test]
    fn a_refused_batch_holds_back_nothing_approved_after_it() {
        let mut hub = Hub::default();
        assert!(hub.take(0).is_some());
        hub.stored(Ok(vec![deal("d1", "Rebrand"), deal("d2", "Tidy")]), 0);
        hub.write(HubWrite::Link { deal: "d2".into(), link: task("t1") }).unwrap();
        let refused = hub.take(0).unwrap();
        // Approved while it's on its way: one for a deal the store no longer has, one it has.
        hub.write(HubWrite::Link { deal: "d2".into(), link: task("t2") }).unwrap();
        hub.write(HubWrite::Link { deal: "d1".into(), link: task("t3") }).unwrap();
        hub.stored(Err(NotKept::Refused { why: "deal unavailable".into(), deals: vec![deal("d1", "Rebrand")] }), 0);
        assert_eq!(hub.error(), None, "not sent again");
        assert!(hub.refused().is_some());
        assert_eq!(hub.deals().len(), 1);
        let next = hub.take(0).unwrap();
        assert_ne!(next, refused);
        assert_eq!(next, [HubWrite::Link { deal: "d1".into(), link: task("t3") }]);
        hub.stored(Ok(vec![Deal { links: vec![task("t3")], ..deal("d1", "Rebrand") }]), 0);
        assert!(hub.settled() && hub.refused().is_none());
    }

    /// After a restore, the window's copy and what's approved but not kept are of the store before
    /// it: let go, with the answer on its way, and the deals read again before any is offered.
    #[test]
    fn a_restore_reads_the_deals_again_and_lets_go_of_what_was_before_it() {
        let mut hub = Hub::default();
        assert!(hub.take(0).is_some());
        hub.stored(Ok(vec![Deal { stage: Stage::Won, ..deal("d1", "Rebrand") }, deal("d2", "Later")]), 0);
        hub.write(HubWrite::Link { deal: "d2".into(), link: task("t1") }).unwrap();
        assert!(hub.take(0).is_some());
        hub.write(HubWrite::Save { deal: deal("d2", "Later still") }).unwrap();
        hub.restored();
        assert!(!hub.loaded() && hub.deals().is_empty() && !hub.settled());
        assert!(hub.write(HubWrite::Link { deal: "d2".into(), link: task("t2") }).is_err(), "no deal is offered meanwhile");
        // The answer to the batch sent before the restore is let go unread.
        hub.stored(Ok(vec![deal("d2", "Later")]), 0);
        assert!(!hub.loaded());
        assert_eq!(hub.take(0), Some(Vec::new()), "only read");
        hub.stored(Ok(vec![Deal { stage: Stage::Proposal, ..deal("d1", "Rebrand") }]), 0);
        assert!(hub.settled());
        assert_eq!((hub.deals().len(), hub.deals()[0].stage), (1, Stage::Proposal));
    }

    #[test]
    fn a_deal_is_checked_as_the_store_checks_it() {
        let ok = Deal { value: Some("12500.50".into()), currency: Some("EUR".into()), next_step: Some("2024-02-29".into()), ..deal("d1", "Rebrand") };
        assert!(check(&ok).is_ok());
        for bad in [
            deal("d 1", "Rebrand"),
            deal("d1", " "),
            Deal { value: Some("12,500".into()), currency: Some("EUR".into()), ..ok.clone() },
            Deal { value: Some("12500".into()), currency: None, ..ok.clone() },
            Deal { next_step: Some("2026-02-29".into()), ..ok.clone() },
        ] {
            assert!(check(&bad).is_err(), "{bad:?}");
        }
        let message = |item: &str| Link { kind: LinkKind::Message, account: "sample".into(), item: item.into() };
        assert!(check_link(&message("sample:1:4:INBOX")).is_ok() && check_link(&message("work:1:4:INBOX")).is_err());
    }
}
