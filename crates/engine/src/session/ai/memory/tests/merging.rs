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
    let met = ours.merge(&theirs, AT + 10);
    assert_eq!(met.facts.len(), 3);
    assert!(met.facts.contains_key(&mine.id) && met.facts.contains_key(&their_new.id));
    assert_eq!(met.facts[&fact.id].text, "Ships on Fridays", "written more times wins");
    assert_eq!(theirs.merge(&ours, AT + 10).facts, met.facts, "the same whichever side merges");
}

#[test]
fn a_deleted_fact_stays_deleted_unless_written_again() {
    let (base, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let deleted = base.forget(&fact.id, &Writer::person(), AT + 1).unwrap().book;
    let met = base.merge(&deleted, AT + 2);
    assert!(!met.facts.contains_key(&fact.id), "the old copy doesn't bring it back");
    assert!(met.gone.contains_key(&fact.id));

    let rewritten = base.update(&fact.id, edit("Ships on Mondays"), &assistant(), AT + 1).unwrap().book;
    let rewritten = rewritten.update(&fact.id, edit("Ships on Sundays"), &assistant(), AT + 2).unwrap().book;
    let met = deleted.merge(&rewritten, AT + 3);
    assert_eq!(met.facts[&fact.id].text, "Ships on Sundays", "written again after it was deleted");
    assert!(!met.gone.contains_key(&fact.id));
}

#[test]
fn the_journals_join_with_numbers_used_once() {
    let base = Book::default();
    let (ours, _) = added(&base, "Ships on Tuesdays", &assistant());
    let (theirs, _) = added(&base, "Prefers calls", &assistant());
    let met = ours.merge(&theirs, AT);
    let mut seqs: Vec<u64> = met.changes.iter().map(|c| c.seq).collect();
    assert_eq!(seqs.len(), 2);
    seqs.dedup();
    assert_eq!(seqs.len(), 2, "two changes numbered 1 apart: one is numbered again");
    assert_eq!(met.seq, 2);
    assert_eq!(met.merge(&theirs, AT).changes, met.changes, "a change in both is kept once");
}

#[test]
fn the_higher_epoch_and_the_later_counts_win() {
    let tally = |last: i64| Tally { approvals: 1, last, ..Tally::default() };
    let ours = Book { epoch: 3, tallies: [("move".to_string(), tally(AT - 5))].into(), ..Book::default() };
    let theirs = Book { epoch: 5, tallies: [("move".to_string(), tally(AT))].into(), ..Book::default() };
    let met = ours.merge(&theirs, AT);
    assert_eq!(met.epoch, 5);
    assert_eq!(met.tallies["move"].last, AT);
}
