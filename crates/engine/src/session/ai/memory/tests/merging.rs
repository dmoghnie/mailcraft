//! Two copies of the book written apart (the window and the login agent) meeting.

use super::super::{Book, Edit, Tally, Writer};
use super::{AT, added, assistant};

fn edit(text: &str) -> Edit {
    Edit { text: Some(text.into()), ..Edit::default() }
}

#[test]
fn each_side_keeps_its_own_new_facts_and_the_later_change() {
    let (base, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let (ours, mine) = added(&base, "Closed in August", &assistant());
    let (theirs, their_new) = added(&base, "Prefers calls", &assistant());
    let theirs = theirs.update(&fact.id, edit("Ships on Fridays"), &assistant(), AT + 9).unwrap().book;
    let met = ours.merge(&theirs, &base, AT + 10);
    assert_eq!(met.facts.len(), 3);
    assert!(met.facts.contains_key(&mine.id) && met.facts.contains_key(&their_new.id));
    assert_eq!(met.facts[&fact.id].text, "Ships on Fridays", "written more times wins");
    assert_eq!(theirs.merge(&ours, &base, AT + 10).facts, met.facts, "the same whichever side merges");
}

#[test]
fn a_deleted_fact_stays_deleted_unless_written_again() {
    let (base, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let deleted = base.forget(&fact.id, &Writer::person(), AT + 1).unwrap().book;
    let met = base.merge(&deleted, &base, AT + 2);
    assert!(!met.facts.contains_key(&fact.id), "the old copy doesn't bring it back");
    assert!(met.gone.contains_key(&fact.id));

    let rewritten = base.update(&fact.id, edit("Ships on Mondays"), &assistant(), AT + 1).unwrap().book;
    let rewritten = rewritten.update(&fact.id, edit("Ships on Sundays"), &assistant(), AT + 2).unwrap().book;
    let met = deleted.merge(&rewritten, &base, AT + 3);
    assert_eq!(met.facts[&fact.id].text, "Ships on Sundays", "written again after it was deleted");
    assert!(!met.gone.contains_key(&fact.id));
}

#[test]
fn the_journals_join_with_numbers_used_once() {
    let base = Book::default();
    let (ours, _) = added(&base, "Ships on Tuesdays", &assistant());
    let (theirs, _) = added(&base, "Prefers calls", &assistant());
    let met = ours.merge(&theirs, &base, AT);
    let mut seqs: Vec<u64> = met.changes.iter().map(|c| c.seq).collect();
    assert_eq!(seqs.len(), 2);
    seqs.dedup();
    assert_eq!(seqs.len(), 2, "two changes numbered 1 apart: one is numbered again");
    assert_eq!(met.seq, 2);
    assert_eq!(met.merge(&theirs, &base, AT).changes, met.changes, "a change in both is kept once");
}

#[test]
fn the_higher_epoch_and_the_later_counts_win() {
    let tally = |last: i64| Tally { approvals: 1, last, ..Tally::default() };
    let ours = Book { epoch: 3, tallies: [("move".to_string(), tally(AT - 5))].into(), ..Book::default() };
    let theirs = Book { epoch: 5, tallies: [("move".to_string(), tally(AT))].into(), ..Book::default() };
    let met = ours.merge(&theirs, &Book::default(), AT);
    assert_eq!(met.epoch, 5);
    assert_eq!(met.tallies["move"].last, AT);
}

#[test]
fn what_this_copy_dropped_since_it_read_the_file_stays_dropped() {
    let (base, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let base =
        Book { tallies: [("move".to_string(), Tally { approvals: 2, last: AT, sources: vec!["work".into()], ..Tally::default() })].into(), ..base };
    // Undone here: the change leaves the journal, and the file still has it.
    let undone = base.undo(1, AT + 1).unwrap().book;
    let met = undone.merge(&base, &base, AT + 2);
    assert!(met.changes.is_empty() && !met.facts.contains_key(&fact.id));
    // The account removed here: its counts don't come back from the file either.
    let removed = base.forget_account("work", AT + 1);
    let met = removed.merge(&base, &base, AT + 2);
    assert!(met.facts.is_empty() && met.changes.is_empty() && met.tallies.is_empty());
    // What the other copy wrote since still comes in.
    let (theirs, theirs_new) = added(&base, "Prefers calls", &Writer { sources: vec!["home".into()], ..assistant() });
    let met = removed.merge(&theirs, &base, AT + 2);
    assert!(met.facts.contains_key(&theirs_new.id));
    assert_eq!(met.changes.len(), 1);
}
