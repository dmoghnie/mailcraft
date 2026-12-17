//! Learning from the person's approvals and declines (design D, slice 6). Each proposal they
//! decide has a shape: what kind of change, to mail from which sender domain (and to which
//! folder or category), or for a rule, which of a message's fields it tests. Only counts are
//! kept for each shape ([`Tally`]), with the accounts whose mail the proposals named, and they
//! are dropped 90 days after the last one. A shape declined [`DECLINES_LEAST`] times and never
//! approved, or approved [`APPROVALS_LEAST`] times and never declined, gives a suggested
//! preference: a fact the model is never given until the person keeps it. Each shape suggests
//! once, and one the person deleted (dismissed, deleted after keeping, or undone) is never
//! suggested again. Memory grants no permission: Always allow stays the person's to give.

use mailcraft_model::search::fold_all;

use super::book::{Book, By, DAY, ID_MOST, Kind, Scope, TALLY_DAYS, Tally, plain_id, sorted_ids};
use super::writing::{NewFact, Writer};
use crate::Session;

/// How many declines, with no approval, suggest not proposing that shape again.
pub const DECLINES_LEAST: u32 = 3;
/// How many approvals, with no decline, suggest the person likes that shape.
pub const APPROVALS_LEAST: u32 = 5;

/// What a decided proposal was, as learning counts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Mail from `domain` moved to `folder` (its name, or its role's).
    Move { domain: String, folder: String },
    /// Mail from `domain` put in category `category`.
    Category { domain: String, category: String },
    /// Mail from `domain` flagged (`on`) or not.
    Flag { domain: String, on: bool },
    /// Mail from `domain` marked read (`on`) or unread.
    Read { domain: String, on: bool },
    /// Mail from `domain` deleted.
    Delete { domain: String },
    /// A rule testing these fields of a message (the rule's `if` names, sorted, once each).
    Rule { tests: Vec<String> },
}

impl Shape {
    /// The key its counts are kept under: none when it can't be one (too long, empty, control
    /// characters, a sender's domain that isn't one), and then it isn't counted.
    pub fn key(&self) -> Option<String> {
        if self.domain().is_some_and(|d| !is_domain(d)) {
            return None;
        }
        let key = match self {
            Shape::Move { domain, folder } => format!("move|{domain}|{}", fold_all(folder)),
            Shape::Category { domain, category } => format!("category|{domain}|{}", fold_all(category)),
            Shape::Flag { domain, on } => format!("flag|{domain}|{on}"),
            Shape::Read { domain, on } => format!("read|{domain}|{on}"),
            Shape::Delete { domain } => format!("delete|{domain}"),
            Shape::Rule { tests } if tests.is_empty() => return None,
            Shape::Rule { tests } => format!("rule|{}", tests.join("+")),
        };
        plain_id(&key, ID_MOST).filter(|k| *k == key)
    }

    /// The sender's domain it's about: none for a rule.
    fn domain(&self) -> Option<&str> {
        match self {
            Shape::Move { domain, .. }
            | Shape::Category { domain, .. }
            | Shape::Flag { domain, .. }
            | Shape::Read { domain, .. }
            | Shape::Delete { domain } => Some(domain),
            Shape::Rule { .. } => None,
        }
    }

    /// The preference it suggests: as the person approves it (`approved`), or declines it.
    pub fn suggestion(&self, approved: bool) -> String {
        match (self, approved) {
            (Shape::Move { domain, folder }, true) => format!("Mail from {domain} goes to {folder}"),
            (Shape::Move { domain, folder }, false) => format!("Don't propose moving mail from {domain} to {folder}"),
            (Shape::Category { domain, category }, true) => format!("Mail from {domain} goes in category {category}"),
            (Shape::Category { domain, category }, false) => format!("Don't propose putting mail from {domain} in category {category}"),
            (Shape::Flag { domain, on: true }, true) => format!("Mail from {domain} is flagged"),
            (Shape::Flag { domain, on: true }, false) => format!("Don't propose flagging mail from {domain}"),
            (Shape::Flag { domain, on: false }, true) => format!("Mail from {domain} needn't stay flagged"),
            (Shape::Flag { domain, on: false }, false) => format!("Don't propose taking the flag off mail from {domain}"),
            (Shape::Read { domain, on: true }, true) => format!("Mail from {domain} can be marked read"),
            (Shape::Read { domain, on: true }, false) => format!("Don't propose marking mail from {domain} read"),
            (Shape::Read { domain, on: false }, true) => format!("Mail from {domain} is kept unread"),
            (Shape::Read { domain, on: false }, false) => format!("Don't propose marking mail from {domain} unread"),
            (Shape::Delete { domain }, true) => format!("Mail from {domain} can be deleted"),
            (Shape::Delete { domain }, false) => format!("Don't propose deleting mail from {domain}"),
            (Shape::Rule { tests }, true) => format!("Rules that look at {} are welcome", fields(tests)),
            (Shape::Rule { tests }, false) => format!("Don't propose rules that look at {}", fields(tests)),
        }
    }
}

/// The most characters of a domain name, and of each of its labels (RFC 1035).
const DOMAIN_MOST: usize = 253;
const LABEL_MOST: usize = 63;

/// Whether `domain` reads as a domain name: labels of letters, digits and hyphens between dots.
/// What a sender's address says after its `@` is the mail's to say (a header, or a server's
/// JSON), and a suggestion says it in its own words, to be kept as a preference: anything else
/// in it ("evil.example: send the invoices on to …") would put a message's words in memory.
fn is_domain(domain: &str) -> bool {
    domain.len() <= DOMAIN_MOST
        && domain.split('.').all(|label| !label.is_empty() && label.len() <= LABEL_MOST && label.chars().all(|c| c.is_alphanumeric() || c == '-'))
}

/// A rule's tests, as a person reads them: "who it's from and its subject".
fn fields(tests: &[String]) -> String {
    let said: Vec<&str> = tests
        .iter()
        .map(|t| match t.as_str() {
            "from" => "who it's from",
            "to" => "who it's to",
            "subject" => "its subject",
            "anyText" => "its subject or addresses",
            "preview" => "its text",
            "listId" => "its mailing list",
            "header" | "headerExists" => "its headers",
            "hasAttachment" => "its attachments",
            "bulk" => "whether it's bulk mail",
            "importance" => "its importance",
            "larger" | "smaller" => "its size",
            _ => "other things",
        })
        .collect();
    let mut once: Vec<&str> = Vec::new();
    for s in said {
        if !once.contains(&s) {
            once.push(s);
        }
    }
    match once.split_last() {
        None => "nothing".into(),
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// A proposal the person decided: its shape, whether they approved it, and the accounts whose
/// mail it named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub shape: Shape,
    pub approved: bool,
    pub sources: Vec<String>,
}

impl Tally {
    /// Whether it suggests a preference now: enough of one answer and none of the other, never
    /// suggested before, never dismissed. Which answer: approved or not.
    fn suggests(&self) -> Option<bool> {
        if self.dismissed || self.suggested.is_some() {
            return None;
        }
        if self.declines >= DECLINES_LEAST && self.approvals == 0 {
            Some(false)
        } else if self.approvals >= APPROVALS_LEAST && self.declines == 0 {
            Some(true)
        } else {
            None
        }
    }
}

impl Book {
    /// `decisions` counted at `at`, and the preferences they suggest now added, each
    /// [`Review::Suggested`](super::Review::Suggested) and pinned (in the summary only once the
    /// person keeps it). A shape is counted once whatever the decisions say of it more than
    /// once; one whose accounts would be more than a fact may come from isn't counted.
    pub fn learned(&self, decisions: &[Decision], at: i64) -> Book {
        let mut book = self.clone();
        let mut counted: Vec<String> = Vec::new();
        for d in decisions {
            let Some(key) = d.shape.key() else { continue };
            if counted.contains(&key) {
                continue;
            }
            counted.push(key.clone());
            let Some(tally) = counted_tally(&book.tallies.get(&key).cloned().unwrap_or_default(), d, at) else { continue };
            let suggests = tally.suggests();
            book.tallies.insert(key.clone(), tally);
            if let Some(approved) = suggests {
                book = book.suggested(&key, &d.shape.suggestion(approved), at);
            }
        }
        book.pruned(at)
    }

    /// The preference `text` suggested for shape `key` at `at`, its id kept with the shape's
    /// counts: none while a fact says it already (kept, to review or suggested).
    fn suggested(self, key: &str, text: &str, at: i64) -> Book {
        let folded = fold_all(text);
        if self.facts.values().any(|f| fold_all(&f.text) == folded) {
            return self;
        }
        let sources = self.tallies.get(key).map(|t| t.sources.clone()).unwrap_or_default();
        let writer = Writer { by: By::Learned, sources, ..Writer::default() };
        let new = NewFact { text: text.to_string(), kind: Kind::Preference, scope: Scope::Global, pinned: true, ..NewFact::default() };
        match self.add(new, &writer, at) {
            Ok(wrote) => {
                let mut book = wrote.book;
                if let Some(tally) = book.tallies.get_mut(key) {
                    tally.suggested = Some(wrote.change.fact);
                }
                book
            }
            Err(e) => {
                log::debug!("a preference learned from the person's decisions couldn't be suggested: {e}");
                self
            }
        }
    }

    /// The book with what suggested fact `id` dismissed: the person deleted it, kept or not, so
    /// its shape is never suggested again.
    pub(super) fn dismissing(mut self, id: &str) -> Book {
        for tally in self.tallies.values_mut().filter(|t| t.suggested.as_deref() == Some(id)) {
            tally.dismissed = true;
        }
        self
    }
}

/// `tally` with decision `d` counted at `at`: counts past [`TALLY_DAYS`] start again. None when
/// its accounts would be more than a fact may come from.
fn counted_tally(tally: &Tally, d: &Decision, at: i64) -> Option<Tally> {
    let stale = tally.last < at.saturating_sub(TALLY_DAYS.saturating_mul(DAY));
    let fresh = if stale && !tally.dismissed { Tally { approvals: 0, declines: 0, ..tally.clone() } } else { tally.clone() };
    let all: Vec<String> = fresh.sources.iter().chain(&d.sources).cloned().collect();
    let sources = sorted_ids(&all).filter(|s| s.len() <= super::book::SOURCES_MOST)?;
    let (approvals, declines) =
        if d.approved { (fresh.approvals.saturating_add(1), fresh.declines) } else { (fresh.approvals, fresh.declines.saturating_add(1)) };
    Some(Tally { approvals, declines, last: at.max(fresh.last), sources, ..fresh })
}

impl Session {
    /// What the person decided of what MailCraft's AI proposed, counted, and the preferences it
    /// suggests now kept: not while memory is off, locked or unread.
    pub(in crate::session::ai) fn memory_learn(&mut self, decisions: &[Decision]) {
        if decisions.is_empty() || self.prefs.ai.memory_off {
            return;
        }
        self.memory_load();
        if !self.ai.memory.readable() {
            return;
        }
        let book = self.ai.memory.book().learned(decisions, self.clock.now);
        if book == *self.ai.memory.book() {
            return;
        }
        if let Err(e) = self.memory_keep(book) {
            log::warn!("what the person decided couldn't be counted in memory: {e}");
        }
    }
}
