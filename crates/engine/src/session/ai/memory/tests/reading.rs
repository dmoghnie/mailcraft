//! The book's file read as hostile input, and any book written and read back the same.

use proptest::prelude::*;
use serde_json::{Value, json};

use super::super::{Book, By, Edit, FACTS_MOST, Kind, NewFact, Review, Scope, Writer, book_from_bytes, is_fact_id};
use super::{AT, added, assistant, mail_run};

fn fact(id: &str, text: &str) -> Value {
    json!({"id": id, "kind": "business", "scope": {"on": "global"}, "text": text, "by": {"who": "person"}, "review": "kept", "created": 1, "updated": 1, "rev": 1})
}

fn read(value: Value) -> Book {
    book_from_bytes(value.to_string().as_bytes()).unwrap()
}

#[test]
fn what_isnt_a_book_is_damaged() {
    for bytes in [&b""[..], b"[]", b"\"text\"", b"{\"facts\": ", &[0xff, 0xfe, 0]] {
        assert!(book_from_bytes(bytes).is_none(), "{bytes:?}");
        assert!(serde_json::from_slice::<Book>(bytes).is_err(), "damaged, to be set aside");
    }
    assert_eq!(read(json!({})), Book::default());
}

#[test]
fn each_entry_that_doesnt_read_is_dropped_alone() {
    let mut facts = serde_json::Map::new();
    let mut put = |id: &str, f: Value| facts.insert(id.into(), f);
    put("k0000000001", fact("k0000000001", "Kept"));
    put("k0000000002", fact("k0000000002", &"x".repeat(501)));
    put("k0000000003", fact("k0000000003", "two\nlines"));
    put("k0000000004", fact("k0000000009", "a different id"));
    put("nope", fact("nope", "a bad id"));
    let mut unknown = fact("k0000000005", "an instruction");
    unknown["kind"] = json!("instruction");
    put("k0000000005", unknown);
    let mut scope = fact("k0000000006", "about no one");
    scope["scope"] = json!({"on": "contact", "address": "NoAt"});
    put("k0000000006", scope);
    let mut sources = fact("k0000000007", "unsorted");
    sources["sources"] = json!(["work", "home"]);
    put("k0000000007", sources);
    let mut links = fact("k0000000008", "a bad link");
    links["links"] = json!([{"on": "message", "id": ""}]);
    put("k0000000008", links);
    let book = read(
        json!({"version": 1, "facts": facts, "changes": [{"seq": 4, "at": 1, "by": {"who": "learned"}, "fact": "bad"}, "junk"], "tallies": {"move": {"approvals": "many"}}, "seq": 2}),
    );
    assert_eq!(book.facts.keys().collect::<Vec<_>>(), ["k0000000001"]);
    assert!(book.changes.is_empty() && book.tallies.is_empty());
}

#[test]
fn a_change_reads_only_with_facts_of_its_own() {
    let change = |after: Value| json!({"changes": [{"seq": 7, "at": 1, "by": {"who": "person"}, "fact": "k0000000001", "after": after}]});
    let book = read(change(fact("k0000000001", "Kept")));
    assert_eq!(book.changes.len(), 1);
    assert_eq!(book.seq, 7, "numbered past the journal's last");
    assert!(read(change(fact("k0000000002", "another's"))).changes.is_empty());
    assert!(read(change(Value::Null)).changes.is_empty(), "a change of nothing");
}

#[test]
fn a_newer_books_file_is_read_and_marked_never_to_write() {
    let mut facts = serde_json::Map::new();
    facts.insert("k0000000001".into(), fact("k0000000001", "Kept"));
    let book = read(json!({"version": 2, "facts": facts, "somethingNew": true}));
    assert!(book.newer);
    assert_eq!(book.facts.len(), 1);
    assert!(!read(json!({"version": 1})).newer);
}

#[test]
fn the_file_sizes_nothing() {
    let facts: serde_json::Map<String, Value> = (0..FACTS_MOST + 10).map(|n| (format!("k{n:010}"), fact(&format!("k{n:010}"), "x"))).collect();
    assert_eq!(read(json!({"facts": facts})).facts.len(), FACTS_MOST);
    let book = read(json!({"seq": u64::MAX, "epoch": -1, "facts": [1, 2, 3], "changes": {"a": 1}}));
    assert_eq!((book.epoch, book.facts.len()), (0, 0));
}

#[test]
fn each_change_number_reads_once_and_leaves_room_for_more() {
    let change = |seq: u64, id: &str| json!({"seq": seq, "at": AT, "by": {"who": "person"}, "fact": id, "after": fact(id, "Kept")});
    let mut facts = serde_json::Map::new();
    for id in ["k0000000001", "k0000000002"] {
        facts.insert(id.into(), fact(id, "Kept"));
    }
    let book = read(json!({"facts": facts, "changes": [change(5, "k0000000001"), change(5, "k0000000002"), change(u64::MAX, "k0000000002")]}));
    assert_eq!(book.changes.iter().map(|c| (c.seq, c.fact.as_str())).collect::<Vec<_>>(), [(5, "k0000000001")]);
    // A number at the end of what a file can say: the next changes still have their own.
    let book = read(json!({"seq": u64::MAX}));
    let one = book.add(super::new("Ships on Tuesdays"), &assistant(), AT).unwrap();
    let two = one.book.add(super::new("Closed in August"), &assistant(), AT).unwrap();
    assert_ne!(one.change.seq, two.change.seq);
    let undone = two.book.undo(two.change.seq, AT).unwrap().book;
    assert_eq!(undone.facts.values().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["Ships on Tuesdays"], "the latest undone");
}

/// A book written by a run of writes: adds by the person, the assistant and a run mail
/// started, changes, deletes, keeps and undos.
fn written(steps: &[(u8, u8, String)]) -> Book {
    let writers = [Writer::person(), assistant(), mail_run(), Writer { by: By::Automation { name: "sort".into(), by_mail: false }, ..assistant() }];
    let scopes = [Scope::Global, Scope::Contact { address: "ana@studio.example".into() }, Scope::Project { label: "launch".into() }];
    let mut book = Book::default();
    for (n, (what, who, text)) in steps.iter().enumerate() {
        let at = AT + i64::try_from(n).unwrap_or(0);
        let writer = &writers[usize::from(*who) % writers.len()];
        let id = book.facts.keys().nth(usize::from(*who) % book.facts.len().max(1)).cloned().unwrap_or_default();
        let next = match what % 6 {
            0 | 1 => {
                let new = NewFact {
                    text: text.clone(),
                    kind: Kind::ALL[usize::from(*who) % 4],
                    scope: scopes[usize::from(*what) % 3].clone(),
                    due: (what % 2 == 0).then_some(20_000),
                    pinned: who % 2 == 0,
                    ..NewFact::default()
                };
                book.add(new, writer, at).map(|w| w.book)
            }
            2 => book.update(&id, Edit { text: Some(text.clone()), pinned: Some(true), ..Edit::default() }, writer, at).map(|w| w.book),
            3 => book.forget(&id, writer, at).map(|w| w.book),
            4 => book.review(&id, who % 2 == 0, at).map(|w| w.book),
            _ => book.undo(book.seq.saturating_sub(u64::from(*who % 3)), at).map(|w| w.book),
        };
        book = next.unwrap_or(book);
    }
    book
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn any_book_reads_back_the_same(steps in prop::collection::vec((any::<u8>(), any::<u8>(), "[A-Za-z][A-Za-z ,.'é]{0,40}"), 0..40)) {
        let book = written(&steps);
        let bytes = serde_json::to_vec(&book).unwrap();
        let back = book_from_bytes(&bytes).unwrap();
        prop_assert_eq!(&back, &book);
        prop_assert!(book.facts.iter().all(|(id, f)| is_fact_id(id) && f.id == *id && !book.gone.contains_key(id)));
        prop_assert!(book.facts.values().all(|f| f.review != Review::ToReview || !f.pinned), "what's to review is never pinned");
    }

    #[test]
    fn any_bytes_read_without_a_crash(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = book_from_bytes(&bytes);
    }
}

#[test]
fn a_fact_written_reads_back() {
    let (book, fact) = added(&Book::default(), "Ships on Tuesdays", &mail_run());
    let back = book_from_bytes(&serde_json::to_vec(&book).unwrap()).unwrap();
    assert_eq!(back.facts[&fact.id], fact);
    assert_eq!(back.change_for("c1", "call-1").map(|c| c.seq), Some(1));
}
