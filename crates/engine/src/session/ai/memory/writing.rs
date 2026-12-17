//! Writing the book: adding, changing, deleting, keeping and undoing facts. Each write leaves the
//! book it was given as it was and returns a new one, with the change it journaled. A fact a
//! run an arriving message started writes is kept "To review" (owner decision 6), and such a run
//! changes no fact but those.

use std::collections::BTreeSet;

use mailcraft_model::search::fold_all;
use sha2::{Digest, Sha256};

use super::book::{Book, By, Change, DUE_MOST, FACTS_MOST, Fact, Gone, ID_MOST, Kind, LINKS_MOST, Link, Review, Scope, TEXT_MOST, plain_id};
use super::privacy::{looks_secret, sources_for};

/// Why a write was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MemoryError {
    #[error("a memory needs some text")]
    Empty,
    #[error("a memory is at most {TEXT_MOST} characters")]
    TooLong,
    #[error("Memory doesn't keep passwords, keys or card numbers")]
    Secret,
    #[error("that isn't something a memory can be about")]
    BadScope,
    #[error("a memory links at most {LINKS_MOST} items, each one MailCraft knows")]
    BadLinks,
    #[error("that due day isn't one")]
    BadDue,
    #[error("a memory can come from at most 8 accounts")]
    TooManySources,
    #[error("memory is full: delete some memories first")]
    Full,
    #[error("there's no memory {0}")]
    NotFound(String),
    #[error("a run an arriving message started can change only the memories it wrote, which are to review")]
    MailRun,
    #[error("there's no change {0} to undo")]
    NoChange(u64),
    #[error("it changed since: undo the later change first")]
    ChangedSince,
}

/// Who writes, and what they hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writer {
    pub by: By,
    /// The chat, and the tool call in it, that writes.
    pub chat: Option<String>,
    pub call: Option<String>,
    /// A run an arriving message started: what it writes is to review.
    pub from_mail: bool,
    /// The accounts whose mail the writer holds (a chat's, and a deal's it links): a fact it
    /// writes comes from them too. None for the person's own words.
    pub sources: Vec<String>,
    /// The facts, by id, the model it writes for may be given ([`super::visible`]); none: every
    /// one a model is given. Another is none to it: not changed, nor found the same as one it
    /// says, so a write tells it nothing of a fact it may not read.
    pub sees: Option<BTreeSet<String>>,
}

impl Writer {
    /// The person, on the Memory page or with a command.
    pub fn person() -> Writer {
        Writer::default()
    }

    /// Whether it knows of `fact`: the person all; a model's run those a model may be given that
    /// its model may read.
    fn sees(&self, fact: &Fact) -> bool {
        self.by == By::Person || (fact.for_model() && self.sees.as_ref().is_none_or(|ids| ids.contains(&fact.id)))
    }

    fn by_mail(&self) -> bool {
        self.from_mail || matches!(self.by, By::Automation { by_mail: true, .. })
    }

    /// Whether it may change `fact`: the person any; a run an arriving message started only
    /// those still to review; anyone else those a model is given.
    fn may_change(&self, fact: &Fact) -> bool {
        match self.by {
            By::Person => true,
            _ if self.by_mail() => fact.review == Review::ToReview,
            _ => fact.for_model(),
        }
    }
}

/// A fact to add.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewFact {
    pub text: String,
    pub kind: Kind,
    pub scope: Scope,
    pub links: Vec<Link>,
    pub due: Option<i64>,
    pub pinned: bool,
}

/// A change to a fact: what's none stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
    pub text: Option<String>,
    pub kind: Option<Kind>,
    pub scope: Option<Scope>,
    pub pinned: Option<bool>,
    /// `Some(None)`: no longer due.
    pub due: Option<Option<i64>>,
}

/// A write done: the new book, and the change it journaled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrote {
    pub book: Book,
    pub change: Change,
}

/// `text` as a fact holds it: control characters and runs of spaces made one space, trimmed.
pub fn tidy(text: &str) -> String {
    let spaced: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` tidied, for a fact to hold: one with nothing, too long, or holding a secret refused.
pub fn clean_text(text: &str) -> Result<String, MemoryError> {
    let text = tidy(text);
    if text.is_empty() {
        Err(MemoryError::Empty)
    } else if text.chars().count() > TEXT_MOST {
        Err(MemoryError::TooLong)
    } else if looks_secret(&text) {
        Err(MemoryError::Secret)
    } else {
        Ok(text)
    }
}

fn due_of(due: Option<i64>) -> Result<Option<i64>, MemoryError> {
    match due {
        Some(d) if d.unsigned_abs() > DUE_MOST.unsigned_abs() => Err(MemoryError::BadDue),
        _ => Ok(due),
    }
}

fn links_of(links: Vec<Link>) -> Result<Vec<Link>, MemoryError> {
    let mut links = links;
    links.sort();
    links.dedup();
    if links.len() > LINKS_MOST || !links.iter().all(Link::is_sound) { Err(MemoryError::BadLinks) } else { Ok(links) }
}

fn optional_id(id: Option<&String>) -> Option<String> {
    id.and_then(|i| plain_id(i, ID_MOST))
}

impl Book {
    /// `new` remembered by `writer` at `at`; one whose text, folded, is a fact's about the same
    /// changes that fact instead.
    pub fn add(&self, new: NewFact, writer: &Writer, at: i64) -> Result<Wrote, MemoryError> {
        let text = clean_text(&new.text)?;
        let scope = new.scope.normalized().ok_or(MemoryError::BadScope)?;
        let folded = fold_all(&text);
        if let Some(same) = self.facts.values().filter(|f| writer.sees(f)).find(|f| f.scope == scope && fold_all(&f.text) == folded) {
            if !writer.may_change(same) {
                return Err(MemoryError::MailRun);
            }
            let edit = Edit { text: Some(text), kind: Some(new.kind), scope: None, pinned: Some(new.pinned || same.pinned), due: new.due.map(Some) };
            // The person saying it themselves keeps it.
            return self.update_links(&same.id, edit, new.links, writer, at, writer.by == By::Person);
        }
        if self.facts.len() >= FACTS_MOST {
            return Err(MemoryError::Full);
        }
        let links = links_of(new.links)?;
        let sources = sources_for(&writer.sources, &links).ok_or(MemoryError::TooManySources)?;
        let id = self.new_id(&text, at).ok_or(MemoryError::Full)?;
        let by_mail = writer.by_mail();
        let fact = Fact {
            id: id.clone(),
            kind: new.kind,
            scope,
            text,
            sources,
            links,
            due: due_of(new.due)?,
            pinned: new.pinned && !by_mail,
            by: writer.by.clone(),
            // Learned from decisions: a suggestion, given to no model till the person keeps it.
            review: if by_mail {
                Review::ToReview
            } else if writer.by == By::Learned {
                Review::Suggested
            } else {
                Review::Kept
            },
            created: at,
            updated: at,
            used: None,
            rev: 1,
        };
        let mut book = self.clone();
        book.gone.remove(&id);
        book.facts.insert(id.clone(), fact.clone());
        Ok(book.journaled(writer, at, id, None, Some(fact)))
    }

    /// Fact `id` changed by `writer` at `at`.
    pub fn update(&self, id: &str, edit: Edit, writer: &Writer, at: i64) -> Result<Wrote, MemoryError> {
        self.update_links(id, edit, Vec::new(), writer, at, false)
    }

    /// Fact `id` changed, and linking `links` too. What it comes from grows by the accounts of
    /// what it links, and by the writer's unless the person writes: their own words add none.
    /// `keep`: the person said it themselves, so it's kept.
    fn update_links(&self, id: &str, edit: Edit, links: Vec<Link>, writer: &Writer, at: i64, keep: bool) -> Result<Wrote, MemoryError> {
        let before = self.writable(id, writer)?;
        let mut fact = before.clone();
        if let Some(text) = &edit.text {
            fact.text = clean_text(text)?;
        }
        if let Some(scope) = &edit.scope {
            fact.scope = scope.normalized().ok_or(MemoryError::BadScope)?;
        }
        if let Some(kind) = edit.kind {
            fact.kind = kind;
        }
        if let Some(due) = edit.due {
            fact.due = due_of(due)?;
        }
        if keep {
            fact.review = Review::Kept;
        }
        // What's to review is pinned only once the person keeps it.
        if let Some(pinned) = edit.pinned {
            fact.pinned = pinned && fact.review != Review::ToReview && !writer.by_mail();
        }
        if !links.is_empty() {
            fact.links = links_of(fact.links.iter().cloned().chain(links).collect())?;
        }
        let held: Vec<String> =
            if writer.by == By::Person { fact.sources.clone() } else { fact.sources.iter().chain(&writer.sources).cloned().collect() };
        fact.sources = sources_for(&held, &fact.links).ok_or(MemoryError::TooManySources)?;
        fact.by = writer.by.clone();
        fact.updated = at;
        fact.rev = fact.rev.saturating_add(1);
        let mut book = self.clone();
        book.facts.insert(id.to_string(), fact.clone());
        if writer.by == By::Person {
            book.epoch = book.epoch.saturating_add(1);
        }
        Ok(book.journaled(writer, at, id.to_string(), Some(before.clone()), Some(fact)))
    }

    /// Fact `id` deleted by `writer` at `at`.
    pub fn forget(&self, id: &str, writer: &Writer, at: i64) -> Result<Wrote, MemoryError> {
        let before = self.writable(id, writer)?.clone();
        let mut book = self.clone();
        book.facts.remove(id);
        book.gone.insert(id.to_string(), Gone { rev: before.rev, at });
        if writer.by == By::Person {
            // A suggestion learned from decisions, deleted by the person, isn't made again.
            book = book.dismissing(id);
            book.epoch = book.epoch.saturating_add(1);
        }
        Ok(book.journaled(writer, at, id.to_string(), Some(before), None))
    }

    /// Fact `id`, to review or suggested, kept by the person or deleted.
    pub fn review(&self, id: &str, keep: bool, at: i64) -> Result<Wrote, MemoryError> {
        let person = Writer::person();
        if !keep {
            return self.forget(id, &person, at);
        }
        let before = self.writable(id, &person)?.clone();
        let fact = Fact { review: Review::Kept, updated: at, rev: before.rev.saturating_add(1), ..before.clone() };
        let mut book = self.clone();
        book.facts.insert(id.to_string(), fact.clone());
        book.epoch = book.epoch.saturating_add(1);
        Ok(book.journaled(&person, at, id.to_string(), Some(before), Some(fact)))
    }

    /// Change `seq` undone by the person at `at`: the fact as it was before, if it's still as
    /// the change left it. The change leaves the journal.
    pub fn undo(&self, seq: u64, at: i64) -> Result<Wrote, MemoryError> {
        let change = self.change(seq).ok_or(MemoryError::NoChange(seq))?.clone();
        if !self.undoable(&change) {
            return Err(MemoryError::ChangedSince);
        }
        let now = self.facts.get(&change.fact);
        let mut book = self.clone();
        book.changes.retain(|c| c.seq != seq);
        let gone_rev = book.gone.get(&change.fact).map_or(0, |g| g.rev);
        let now_rev = now.map_or(0, |f| f.rev);
        match &change.before {
            Some(before) => {
                let rev = before.rev.max(gone_rev).max(now_rev).saturating_add(1);
                book.gone.remove(&change.fact);
                book.facts.insert(change.fact.clone(), Fact { updated: at, rev, ..before.clone() });
            }
            None => {
                book.facts.remove(&change.fact);
                book.gone.insert(change.fact.clone(), Gone { rev: now_rev, at });
                book = book.dismissing(&change.fact);
            }
        }
        book.epoch = book.epoch.saturating_add(1);
        Ok(Wrote { book: book.pruned(at), change })
    }

    /// Whether `change` can still be undone: its fact is as the change left it (deleted, when
    /// it deleted it).
    pub fn undoable(&self, change: &Change) -> bool {
        match (self.facts.get(&change.fact), &change.after) {
            (Some(now), Some(after)) => now.same_as(after),
            (None, None) => true,
            _ => false,
        }
    }

    /// Everything deleted at `at`: facts, journal and counts. It can't be undone; each fact's id
    /// is kept a while so no copy of the book brings it back.
    pub fn clear(&self, at: i64) -> Book {
        let gone = self.facts.values().map(|f| (f.id.clone(), Gone { rev: f.rev, at })).chain(self.gone.clone()).collect();
        let style = self.without_style(at).style;
        Book { gone, seq: self.seq, epoch: self.epoch.saturating_add(1), style, ..Book::default() }.pruned(at)
    }

    /// The facts from account `account`, or about it, deleted at `at` with their changes and
    /// counts: the account was removed. It can't be undone.
    pub fn forget_account(&self, account: &str, at: i64) -> Book {
        let of = |f: &Fact| f.sources.iter().any(|s| s == account) || matches!(&f.scope, Scope::Account { id } if id == account);
        let mut book = self.clone();
        let dropped: Vec<Fact> = book.facts.values().filter(|f| of(f)).cloned().collect();
        for fact in &dropped {
            book.facts.remove(&fact.id);
            book.gone.insert(fact.id.clone(), Gone { rev: fact.rev, at });
        }
        book.changes.retain(|c| !c.before.as_ref().is_some_and(of) && !c.after.as_ref().is_some_and(of));
        book.tallies.retain(|_, t| !t.sources.iter().any(|s| s == account));
        if book.style.as_ref().is_some_and(|s| s.sources.iter().any(|s| s == account)) {
            book = book.without_style(at);
        }
        book.epoch = book.epoch.saturating_add(1);
        book.pruned(at)
    }

    /// Facts `ids` recalled at `at`: not a change to them, so neither journaled nor counted.
    pub fn recalled(&self, ids: &[String], at: i64) -> Book {
        let mut book = self.clone();
        for id in ids {
            if let Some(fact) = book.facts.get_mut(id) {
                fact.used = Some(at);
            }
        }
        book
    }

    /// The book with every chat's summary of it to be made again: what models may read changed.
    pub fn with_epoch_bumped(&self) -> Book {
        Book { epoch: self.epoch.saturating_add(1), ..self.clone() }
    }

    /// Fact `id`, if `writer` may change it; a suggestion, or a fact its model may not read, is
    /// none to a model's run.
    fn writable(&self, id: &str, writer: &Writer) -> Result<&Fact, MemoryError> {
        let fact = self.facts.get(id).filter(|f| writer.sees(f)).ok_or_else(|| MemoryError::NotFound(id.to_string()))?;
        if writer.may_change(fact) { Ok(fact) } else { Err(MemoryError::MailRun) }
    }

    /// The book with the change to fact `fact` journaled, the journal kept to its limits.
    fn journaled(mut self, writer: &Writer, at: i64, fact: String, before: Option<Fact>, after: Option<Fact>) -> Wrote {
        self.seq = self.seq.saturating_add(1);
        let change = Change {
            seq: self.seq,
            at,
            by: writer.by.clone(),
            chat: optional_id(writer.chat.as_ref()),
            call: optional_id(writer.call.as_ref()),
            fact,
            before,
            after,
        };
        self.changes.push_back(change.clone());
        Wrote { book: self.pruned(at), change }
    }

    /// An id for a new fact with `text`, written at `at`: `k` and ten digits of a hash, one no
    /// fact has nor had lately.
    fn new_id(&self, text: &str, at: i64) -> Option<String> {
        (0u32..64).find_map(|n| {
            let hash = Sha256::digest(format!("{}\u{1f}{at}\u{1f}{n}\u{1f}{text}", self.seq).as_bytes());
            let first = <[u8; 8]>::try_from(hash.get(..8)?).ok()?;
            let id = format!("k{:010}", u64::from_be_bytes(first) % 10_000_000_000);
            (!self.facts.contains_key(&id) && !self.gone.contains_key(&id)).then_some(id)
        })
    }
}
