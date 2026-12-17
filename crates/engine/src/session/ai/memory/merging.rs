//! Two copies of the book met (the window's and the login agent's, owner decision 4), and the
//! book kept to its limits. Each fact is the copy written more times (then later); a deleted
//! fact stays deleted unless it was written again after; the journals and counts are joined,
//! less what this copy dropped since the file was last read (an undone change, a removed
//! account's), which the other copy still has. Two writers lose at most a change each made to
//! the same fact at once.

use std::collections::VecDeque;

use super::book::{Book, CHANGES_DAYS, CHANGES_MOST, Change, DAY, GONE_DAYS, TALLIES_MOST, TALLY_DAYS};

impl Book {
    /// This book and `theirs`, the copy in the file now, as one at `at`; `base` is the copy this
    /// one was written from (the file as last read or written here). What this one has wins a
    /// tie; a change or count `base` had that this one hasn't was dropped here, and stays so.
    pub fn merge(&self, theirs: &Book, base: &Book, at: i64) -> Book {
        let mut book = self.clone();
        for (id, gone) in &theirs.gone {
            let ours = book.gone.entry(id.clone()).or_insert(*gone);
            if gone.rev > ours.rev || (gone.rev == ours.rev && gone.at > ours.at) {
                *ours = *gone;
            }
        }
        for (id, fact) in &theirs.facts {
            let newer = book.facts.get(id).is_none_or(|ours| (fact.rev, fact.updated) > (ours.rev, ours.updated));
            if newer {
                book.facts.insert(id.clone(), fact.clone());
            }
        }
        let gone = book.gone.clone();
        book.facts.retain(|id, fact| gone.get(id).is_none_or(|g| fact.rev > g.rev));
        let facts_now: Vec<String> = book.facts.keys().filter(|id| book.gone.contains_key(*id)).cloned().collect();
        for id in facts_now {
            book.gone.remove(&id);
        }
        book.changes = joined(&self.changes, &theirs.changes, &base.changes);
        book.seq = self.seq.max(theirs.seq).max(book.changes.iter().map(|c| c.seq).max().unwrap_or(0));
        for (shape, tally) in &theirs.tallies {
            let dropped_here = !book.tallies.contains_key(shape) && base.tallies.get(shape) == Some(tally);
            let newer = book.tallies.get(shape).is_none_or(|ours| tally.last > ours.last);
            if newer && !dropped_here {
                book.tallies.insert(shape.clone(), tally.clone());
            }
        }
        // What either copy suggested, or the person dismissed, stays so: whichever copy's counts
        // were kept (theirs, when counted later than this one's dismissal).
        for (shape, kept) in &mut book.tallies {
            for copy in [self.tallies.get(shape), theirs.tallies.get(shape)].into_iter().flatten() {
                kept.dismissed |= copy.dismissed;
                if kept.suggested.is_none() {
                    kept.suggested.clone_from(&copy.suggested);
                }
            }
        }
        // The style written more times (then later); ours on a tie.
        if let Some(style) = &theirs.style
            && book.style.as_ref().is_none_or(|ours| (style.rev, style.updated) > (ours.rev, ours.updated))
        {
            book.style = Some(style.clone());
        }
        book.epoch = self.epoch.max(theirs.epoch);
        book.newer = self.newer || theirs.newer;
        book.pruned(at)
    }

    /// The book at `at` with what's past its days dropped, and the journal and counts to their
    /// most: the oldest go first, a dismissed shape last.
    pub fn pruned(mut self, at: i64) -> Book {
        let since = |days: i64| at.saturating_sub(days.saturating_mul(DAY));
        self.gone.retain(|_, g| g.at >= since(GONE_DAYS));
        self.changes.retain(|c| c.at >= since(CHANGES_DAYS));
        while self.changes.len() > CHANGES_MOST {
            self.changes.pop_front();
        }
        self.tallies.retain(|_, t| t.dismissed || t.last >= since(TALLY_DAYS));
        if self.tallies.len() > TALLIES_MOST {
            let mut by_age: Vec<(bool, i64, String)> = self.tallies.iter().map(|(k, t)| (t.dismissed, t.last, k.clone())).collect();
            by_age.sort();
            let over = self.tallies.len().saturating_sub(TALLIES_MOST);
            for (_, _, key) in by_age.into_iter().take(over) {
                self.tallies.remove(&key);
            }
        }
        self
    }
}

/// Whether `a` and `b` are the same change, whatever each copy numbered it.
fn same_change(a: &Change, b: &Change) -> bool {
    Change { seq: 0, ..a.clone() } == Change { seq: 0, ..b.clone() }
}

/// Two journals as one, oldest first: a change in both once (numbered as ours), one dropped
/// here since `base` left out; one of theirs numbered as one of ours is numbered after the last.
fn joined(ours: &VecDeque<Change>, theirs: &VecDeque<Change>, base: &VecDeque<Change>) -> VecDeque<Change> {
    let mut all: Vec<Change> = ours.iter().cloned().collect();
    let mut next = ours.iter().chain(theirs).map(|c| c.seq).max().unwrap_or(0);
    for change in theirs {
        if all.iter().chain(base).any(|c| same_change(c, change)) {
            continue;
        }
        let taken = all.iter().any(|c| c.seq == change.seq);
        let seq = if taken {
            next = next.saturating_add(1);
            next
        } else {
            change.seq
        };
        all.push(Change { seq, ..change.clone() });
    }
    all.sort_by_key(|c| (c.at, c.seq));
    all.into()
}
