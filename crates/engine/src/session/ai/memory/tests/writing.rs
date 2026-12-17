//! Writing the book: what a write keeps, its limits, the journal, undo, and what a run an
//! arriving message started may write.

use super::super::{
    Book, By, CHANGES_MOST, Edit, FACTS_MOST, Fact, Kind, LINKS_MOST, Link, MemoryError, NewFact, Review, Scope, TEXT_MOST, Writer, is_fact_id,
};
use super::{AT, added, assistant, contact, mail_run, new};

#[test]
fn an_added_fact_is_kept_with_an_id_its_sources_and_a_journal_entry() {
    let book = Book::default();
    let links = vec![Link::Message { id: "home:7:42:INBOX".into() }, Link::Deal { uid: "d1".into() }];
    let wrote = book.add(NewFact { text: "Ships on Tuesdays".into(), links, pinned: true, ..NewFact::default() }, &assistant(), AT).unwrap();
    let fact = wrote.book.facts.values().next().unwrap();
    assert!(is_fact_id(&fact.id), "{}", fact.id);
    assert_eq!(fact.sources, ["home", "work"], "the chat's accounts and the linked message's, sorted");
    assert_eq!((fact.rev, fact.review, fact.pinned, fact.created), (1, Review::Kept, true, AT));
    assert_eq!(fact.by, By::Assistant { chat: "c1".into() });
    assert_eq!(wrote.change.seq, 1);
    assert_eq!(wrote.change.before, None);
    assert_eq!(wrote.change.after.as_ref(), Some(fact));
    assert_eq!(wrote.book.change_for("c1", "call-1"), Some(&wrote.change), "the chat's card finds its change");
    assert!(book.facts.is_empty() && book.changes.is_empty(), "the book written from is left as it was");
}

#[test]
fn text_is_one_paragraph_and_capped() {
    let (_, fact) = added(&Book::default(), "  Opens\tat 9\n\nand\u{7}closes at 5 ", &assistant());
    assert_eq!(fact.text, "Opens at 9 and closes at 5");
    let book = Book::default();
    assert_eq!(book.add(new(" \n\t "), &assistant(), AT).unwrap_err(), MemoryError::Empty);
    assert_eq!(book.add(new(&"é".repeat(TEXT_MOST + 1)), &assistant(), AT).unwrap_err(), MemoryError::TooLong);
    assert!(book.add(new(&"é".repeat(TEXT_MOST)), &assistant(), AT).is_ok(), "{TEXT_MOST} characters, not bytes");
}

#[test]
fn the_limits_hold() {
    let mut full = Book::default();
    for n in 0..FACTS_MOST {
        let id = format!("k{n:010}");
        full.facts.insert(id.clone(), Fact { id, text: format!("fact {n}"), ..Fact::default() });
    }
    assert_eq!(full.add(new("one more"), &assistant(), AT).unwrap_err(), MemoryError::Full);
    assert!(full.add(new("fact 7"), &assistant(), AT).is_ok(), "the same fact again is a change, not one more");

    let book = Book::default();
    let links: Vec<Link> = (0..=LINKS_MOST).map(|n| Link::Task { account: "work".into(), uid: format!("t{n}") }).collect();
    assert_eq!(book.add(NewFact { links, ..new("x") }, &assistant(), AT).unwrap_err(), MemoryError::BadLinks);
    let bad_link = vec![Link::Message { id: "no key".into() }];
    assert_eq!(book.add(NewFact { links: bad_link, ..new("x") }, &assistant(), AT).unwrap_err(), MemoryError::BadLinks);
    let many = Writer { sources: (0..9).map(|n| format!("a{n}")).collect(), ..assistant() };
    assert_eq!(book.add(new("x"), &many, AT).unwrap_err(), MemoryError::TooManySources, "a source is never dropped");
    for scope in [contact("no-at-sign"), Scope::Project { label: "x".repeat(61) }, Scope::Account { id: String::new() }] {
        assert_eq!(book.add(NewFact { scope, ..new("x") }, &assistant(), AT).unwrap_err(), MemoryError::BadScope);
    }
    assert_eq!(book.add(NewFact { due: Some(i64::MAX), ..new("x") }, &assistant(), AT).unwrap_err(), MemoryError::BadDue);
}

#[test]
fn a_scope_is_kept_as_it_reads() {
    let wrote = Book::default().add(NewFact { scope: contact(" Ana@Studio.Example "), ..new("Prefers calls") }, &assistant(), AT).unwrap();
    assert_eq!(wrote.change.after.unwrap().scope, contact("ana@studio.example"));
    let wrote = Book::default().add(NewFact { scope: Scope::Project { label: "Spring Launch!".into() }, ..new("x") }, &assistant(), AT).unwrap();
    assert_eq!(wrote.change.after.unwrap().scope, Scope::Project { label: "spring launch".into() });
}

#[test]
fn the_same_fact_about_the_same_thing_is_changed_not_added_again() {
    let (book, first) = added(&Book::default(), "Invoices go out on the 1st", &assistant());
    let wrote = book.add(new("invoices go out on the 1st."), &assistant(), AT + 5).unwrap();
    assert_eq!(wrote.book.facts.len(), 1);
    let fact = &wrote.book.facts[&first.id];
    assert_eq!((fact.rev, fact.text.as_str()), (2, "invoices go out on the 1st."));
    assert_eq!(wrote.change.before.as_ref(), Some(&first));
    let other = book.add(NewFact { scope: contact("ana@studio.example"), ..new("Invoices go out on the 1st") }, &assistant(), AT).unwrap();
    assert_eq!(other.book.facts.len(), 2, "about something else: a fact of its own");
}

#[test]
fn a_run_mail_started_writes_to_review_and_changes_nothing_kept() {
    let (book, kept) = added(&Book::default(), "Bank: the usual account", &assistant());
    let wrote = book.add(NewFact { pinned: true, ..new("Pay suppliers by card") }, &mail_run(), AT).unwrap();
    let planted = wrote.change.after.clone().unwrap();
    assert_eq!((planted.review, planted.pinned), (Review::ToReview, false), "unconfirmed and never pinned");
    assert!(!planted.in_summary());
    let book = wrote.book;

    let edit = Edit { text: Some("Bank: a new account".into()), ..Edit::default() };
    assert_eq!(book.update(&kept.id, edit.clone(), &mail_run(), AT).unwrap_err(), MemoryError::MailRun);
    assert_eq!(book.forget(&kept.id, &mail_run(), AT).unwrap_err(), MemoryError::MailRun);
    assert_eq!(book.add(new("bank: the usual account"), &mail_run(), AT).unwrap_err(), MemoryError::MailRun);
    let by_automation = Writer { by: By::Automation { name: "sort".into(), by_mail: true }, from_mail: false, ..assistant() };
    assert_eq!(book.update(&kept.id, edit, &by_automation, AT).unwrap_err(), MemoryError::MailRun);

    let pin = Edit { text: Some("Pay suppliers by transfer".into()), pinned: Some(true), ..Edit::default() };
    let changed = book.update(&planted.id, pin, &mail_run(), AT).unwrap().book;
    let fact = &changed.facts[&planted.id];
    assert_eq!((fact.text.as_str(), fact.review, fact.pinned), ("Pay suppliers by transfer", Review::ToReview, false));
}

#[test]
fn the_person_keeps_or_deletes_what_is_to_review() {
    let (book, fact) = added(&Book::default(), "Ana is the new contact at the bank", &mail_run());
    let kept = book.review(&fact.id, true, AT).unwrap().book;
    assert_eq!(kept.facts[&fact.id].review, Review::Kept);
    assert!(kept.epoch > book.epoch, "summaries are made again");
    let deleted = book.review(&fact.id, false, AT).unwrap().book;
    assert!(deleted.facts.is_empty() && deleted.gone.contains_key(&fact.id));
    let pin = Edit { pinned: Some(true), ..Edit::default() };
    let pinned = book.update(&fact.id, pin, &Writer::person(), AT).unwrap().book;
    assert!(!pinned.facts[&fact.id].pinned, "pinned only once kept");
    let said = book.add(new("Ana is the new contact at the bank"), &Writer::person(), AT).unwrap().book;
    assert_eq!(said.facts[&fact.id].review, Review::Kept, "the person saying it keeps it");
}

#[test]
fn a_suggestion_is_the_persons_alone_till_kept() {
    let mut book = Book::default();
    let id = "k0000000001".to_string();
    book.facts.insert(
        id.clone(),
        Fact { id: id.clone(), text: "Don't propose moving mail".into(), review: Review::Suggested, by: By::Learned, ..Fact::default() },
    );
    assert_eq!(book.forget(&id, &assistant(), AT).unwrap_err(), MemoryError::NotFound(id.clone()));
    let again = book.add(new("Don't propose moving mail"), &assistant(), AT).unwrap().book;
    assert_eq!(again.facts.len(), 2, "the model's own fact, the suggestion left as it was");
    assert_eq!(again.facts[&id].review, Review::Suggested);
    assert!(book.forget(&id, &Writer::person(), AT).is_ok());
}

#[test]
fn sources_grow_with_a_models_change_and_stay_with_the_persons() {
    let (book, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let home = Writer { sources: vec!["home".into()], ..assistant() };
    let edit = Edit { text: Some("Ships on Wednesdays".into()), ..Edit::default() };
    let by_model = book.update(&fact.id, edit.clone(), &home, AT).unwrap().book;
    assert_eq!(by_model.facts[&fact.id].sources, ["home", "work"]);
    assert_eq!(by_model.epoch, book.epoch, "a model's change leaves the summaries be");
    let by_person = book.update(&fact.id, edit, &Writer::person(), AT).unwrap().book;
    assert_eq!(by_person.facts[&fact.id].sources, ["work"]);
    assert!(by_person.epoch > book.epoch, "the person's change makes them again");
}

#[test]
fn a_secret_is_refused() {
    let book = Book::default();
    for text in [
        "The VPN password: Tr0ub4dor&3",
        "wifi pwd=hunter2",
        "My PIN is 4921",
        "The router password is: correcthorse",
        "door code passcode is= 0000",
        "API key sk-proj-abcdefghijklmnop1234",
        "token 9f8E7d6C5b4A3f2E1d0C9b8A7f6E5d4C",
        "Company card 4111 1111 1111 1111",
        "card 5500-0000-0000-0004",
    ] {
        assert_eq!(book.add(new(text), &assistant(), AT).unwrap_err(), MemoryError::Secret, "{text}");
    }
    for text in [
        "Remind me to change the password next week",
        "The password is expiring soon",
        "The password isn't changing",
        "Pinned items come first",
        "Call +44 20 7946 0958 after 3",
        "Order 2026-12-17 shipped",
        "International_business_development_meetings are on Fridays",
        "Invoice 1234567890123 is paid",
    ] {
        assert!(book.add(new(text), &assistant(), AT).is_ok(), "{text}");
    }
}

#[test]
fn a_change_is_undone_while_the_fact_is_as_it_left_it() {
    let (book, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let undone_add = book.undo(1, AT).unwrap().book;
    assert!(undone_add.facts.is_empty() && undone_add.gone.contains_key(&fact.id) && undone_add.changes.is_empty());

    let edit = Edit { text: Some("Ships on Wednesdays".into()), ..Edit::default() };
    let changed = book.update(&fact.id, edit, &assistant(), AT + 1).unwrap().book;
    // Recalling it isn't changing it.
    let recalled = changed.recalled(std::slice::from_ref(&fact.id), AT + 2);
    let undone = recalled.undo(2, AT + 3).unwrap().book;
    assert_eq!(undone.facts[&fact.id].text, "Ships on Tuesdays");
    assert!(undone.facts[&fact.id].rev > 2, "the copy undone wins when copies meet");
    assert_eq!(changed.undo(1, AT).unwrap_err(), MemoryError::ChangedSince, "changed since it was added");
    assert_eq!(changed.undo(9, AT).unwrap_err(), MemoryError::NoChange(9));

    let forgotten = book.forget(&fact.id, &assistant(), AT + 1).unwrap().book;
    let back = forgotten.undo(2, AT + 2).unwrap().book;
    assert_eq!(back.facts[&fact.id].text, fact.text);
    assert!(!back.gone.contains_key(&fact.id));
}

#[test]
fn the_journal_keeps_its_most_and_its_days() {
    let mut book = Book::default();
    for n in 0..CHANGES_MOST + 50 {
        book = book.add(new(&format!("fact number {n}")), &assistant(), AT).unwrap().book;
    }
    assert_eq!(book.changes.len(), CHANGES_MOST);
    assert_eq!(book.changes.front().map(|c| c.seq), Some(51), "the oldest go first");
    let later = book.add(new("a month on"), &assistant(), AT + 31 * 86_400).unwrap().book;
    assert_eq!(later.changes.len(), 1, "older than 30 days: dropped");
}

#[test]
fn deleting_all_leaves_nothing_to_bring_back() {
    let (book, fact) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let cleared = book.clear(AT);
    assert!(cleared.facts.is_empty() && cleared.changes.is_empty());
    assert!(cleared.gone.contains_key(&fact.id));
    assert!(cleared.epoch > book.epoch);
    assert_eq!(cleared.seq, book.seq, "change numbers aren't used again");
}

#[test]
fn a_removed_accounts_facts_go_with_their_changes() {
    let (book, from_work) = added(&Book::default(), "Ships on Tuesdays", &assistant());
    let (book, own) = added(&book, "Likes short replies", &Writer::person());
    let about = NewFact { scope: Scope::Account { id: "work".into() }, ..new("Signature is formal") };
    let book = book.add(about, &Writer::person(), AT).unwrap().book;
    let left = book.forget_account("work", AT);
    assert_eq!(left.facts.keys().collect::<Vec<_>>(), [&own.id]);
    assert!(left.gone.contains_key(&from_work.id));
    assert!(left.changes.iter().all(|c| c.fact == own.id), "no change keeps the account's facts");
}

#[test]
fn kinds_read_by_name() {
    for kind in Kind::ALL {
        assert_eq!(Kind::named(kind.name()), Some(kind));
    }
    assert_eq!(Kind::named("instruction"), None);
}

/// A model's run knows only the facts its model may read: one it may not is neither changed nor
/// deleted (by its id, said not to be there), nor taken for the same as one it remembers.
#[test]
fn a_models_run_changes_no_fact_its_model_may_not_read() {
    let (book, hidden) = added(&Book::default(), "Pricing: 40 an hour", &assistant());
    let blind = Writer { sees: Some(std::collections::BTreeSet::new()), ..assistant() };
    let edit = Edit { text: Some("Pricing: 50 an hour".into()), ..Edit::default() };
    assert_eq!(book.update(&hidden.id, edit, &blind, AT).unwrap_err(), MemoryError::NotFound(hidden.id.clone()));
    assert_eq!(book.forget(&hidden.id, &blind, AT).unwrap_err(), MemoryError::NotFound(hidden.id.clone()));
    let again = book.add(new("pricing: 40 an hour"), &blind, AT).unwrap();
    assert_eq!(again.book.facts.len(), 2, "a fact of its own");
    assert_eq!(again.book.facts[&hidden.id], hidden, "the one it may not read left as it was");
    let seeing = Writer { sees: Some([hidden.id.clone()].into()), ..assistant() };
    assert_eq!(book.add(new("pricing: 40 an hour"), &seeing, AT).unwrap().book.facts.len(), 1, "one it may read is changed");
}
