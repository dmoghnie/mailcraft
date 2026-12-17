//! Two copies of the book met (the window's and the login agent's, owner decision 4), and the
//! book kept to its limits. Each fact is the copy written more times (then later); a deleted
//! fact stays deleted unless it was written again after; the journals and counts are joined.
//! Two writers lose at most a change each made to the same fact at once.

use super::book::{Book, CHANGES_DAYS, CHANGES_MOST, Change, DAY, GONE_DAYS, TALLIES_MOST, TALLY_DAYS};

impl Book {
    /// This book and `theirs`, another copy read from the file, as one at `at`: what this one
    /// has wins a tie.
    pub fn merge(&self, theirs: &Book, at: i64) -> Book {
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
        book.changes = joined(&self.changes, &theirs.changes);
        book.seq = self.seq.max(theirs.seq).max(book.changes.iter().map(|c| c.seq).max().unwrap_or(0));
        for (shape, tally) in &theirs.tallies {
            let newer = book.tallies.get(shape).is_none_or(|ours| tally.last > ours.last);
            if newer {
                book.tallies.insert(shape.clone(), tally.clone());
            }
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

/// Two journals as one, oldest first: a change in both once (numbered as ours); one of theirs numbered as one of
/// ours is numbered after the last.
fn joined(ours: &std::collections::VecDeque<Change>, theirs: &std::collections::VecDeque<Change>) -> std::collections::VecDeque<Change> {
    let mut all: Vec<Change> = ours.iter().cloned().collect();
    let mut next = ours.iter().chain(theirs).map(|c| c.seq).max().unwrap_or(0);
    for change in theirs {
        if all.iter().any(|c| same_change(c, change)) {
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
