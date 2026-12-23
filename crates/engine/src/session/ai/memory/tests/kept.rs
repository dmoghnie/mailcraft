//! The memory book kept: sealed with the chats' key where there's a keychain, plain where there's
//! none, never written over while locked, a damaged file set aside, merged with a copy written
//! meanwhile; the person's commands, Undo, and a removed account's facts going with it.

use std::sync::{Arc, Mutex};

use mailcraft_store::Store;
use serde_json::{Value, json};

use super::super::kept::MEMORY_DOC;
use super::super::{Book, By, FACTS_MOST, Fact, Kind, NewFact, Review, Writer, book_from_bytes};
use crate::chat_seal::{self, ChatKeychain};
use crate::tests::sample_session;
use crate::{CmdError, Session};

/// A keychain in memory, holding `key` (hex) once one is made or given.
#[derive(Default)]
pub(super) struct Keychain {
    key: Mutex<Option<String>>,
}

impl ChatKeychain for Keychain {
    fn get(&self) -> Option<String> {
        self.key.lock().unwrap().clone()
    }
    fn set(&self, key: &str) -> Result<(), String> {
        *self.key.lock().unwrap() = Some(key.to_string());
        Ok(())
    }
}

pub(super) fn flushed(s: &Session) -> Store {
    let store = s.store.clone().unwrap();
    store.flush_docs();
    store
}

/// A session on `store` as MailCraft starts again, with `keychain` if any.
pub(super) fn reopen(store: &Store, keychain: Option<&Arc<Keychain>>) -> Session {
    let mut s = Session::open(Some(store.clone()), s_clock());
    if let Some(k) = keychain {
        s.lock_chats_with(k.clone());
    }
    s
}

fn s_clock() -> mailcraft_model::dates::Clock {
    mailcraft_model::dates::Clock::new(1_791_979_200, 0)
}

fn add(s: &mut Session, text: &str) -> Value {
    s.run("memory.add", &json!({"text": text, "kind": "business"})).unwrap()
}

fn texts(s: &mut Session) -> Vec<String> {
    let listed = s.run("memory.list", &json!({})).unwrap();
    let mut out: Vec<String> = listed["facts"].as_array().unwrap().iter().map(|f| f["text"].as_str().unwrap().to_string()).collect();
    out.sort();
    out
}

fn file(store: &Store) -> Vec<u8> {
    store.load_doc_bytes(MEMORY_DOC).unwrap().unwrap()
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn with_a_keychain_memory_is_kept_sealed_and_read_back() {
    let mut s = sample_session("memory-sealed");
    let keychain: Arc<Keychain> = Arc::default();
    s.lock_chats_with(keychain.clone());
    add(&mut s, "Ships on Tuesdays");
    let store = flushed(&s);
    let bytes = file(&store);
    assert!(chat_seal::is_sealed(&bytes));
    assert!(!holds(&bytes, "Ships on"), "nothing of it plain");
    let mut again = reopen(&store, Some(&keychain));
    assert_eq!(texts(&mut again), ["Ships on Tuesdays"]);
}

#[test]
fn without_a_keychain_memory_is_kept_plain() {
    let mut s = sample_session("memory-plain");
    add(&mut s, "Ships on Tuesdays");
    let store = flushed(&s);
    let bytes = file(&store);
    assert!(!chat_seal::is_sealed(&bytes));
    assert_eq!(book_from_bytes(&bytes).unwrap().facts.len(), 1);
    assert_eq!(texts(&mut reopen(&store, None)), ["Ships on Tuesdays"]);
}

#[test]
fn a_locked_book_is_never_written_over() {
    let mut s = sample_session("memory-locked");
    s.lock_chats_with(Arc::new(Keychain::default()));
    add(&mut s, "Ships on Tuesdays");
    let store = flushed(&s);
    let before = file(&store);
    // Another computer's keychain: a key of its own.
    let other = Arc::new(Keychain { key: Mutex::new(Some("cd".repeat(32))) });
    let mut elsewhere = reopen(&store, Some(&other));
    assert!(elsewhere.memory_locked());
    assert_eq!(elsewhere.run("memory.list", &json!({})).unwrap()["locked"], true);
    for (id, params) in [("memory.add", json!({"text": "x"})), ("memory.clear", json!({})), ("memory.undo", json!({"change": 1}))] {
        let refused = elsewhere.run(id, &params);
        assert!(matches!(&refused, Err(CmdError::Disabled(why)) if why.contains("locked")), "{id}: {refused:?}");
    }
    elsewhere.memory_forget_account("sample");
    assert_eq!(file(&flushed(&elsewhere)), before, "left as it was");
}

#[test]
fn a_newer_mailcrafts_book_is_read_never_written() {
    let s = sample_session("memory-newer");
    let store = flushed(&s);
    let newer = json!({"version": 2, "facts": {}});
    store.save_doc_bytes_later(MEMORY_DOC, newer.to_string().into_bytes()).unwrap();
    let mut s = reopen(&store, None);
    assert!(s.memory_locked());
    assert!(s.run("memory.add", &json!({"text": "x"})).is_err());
    assert_eq!(file(&store), newer.to_string().into_bytes());
}

#[test]
fn a_damaged_book_is_set_aside() {
    let s = sample_session("memory-damaged");
    let store = flushed(&s);
    store.save_doc_bytes_later(MEMORY_DOC, b"{\"facts\": [".to_vec()).unwrap();
    store.flush_docs();
    let mut s = reopen(&store, None);
    assert!(texts(&mut s).is_empty());
    assert!(!s.memory_locked());
    assert!(store.root().join(format!("{MEMORY_DOC}.bad")).exists(), "set aside");
    add(&mut s, "Ships on Tuesdays");
    assert_eq!(texts(&mut s), ["Ships on Tuesdays"]);
}

#[test]
fn the_persons_changes_are_undone_with_undo() {
    let mut s = sample_session("memory-undo");
    let id = add(&mut s, "Ships on Tuesdays")["id"].as_str().unwrap().to_string();
    s.run("memory.update", &json!({"id": id, "text": "Ships on Fridays", "pinned": true})).unwrap();
    s.run("memory.delete", &json!({"id": id})).unwrap();
    assert!(texts(&mut s).is_empty());
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(texts(&mut s), ["Ships on Fridays"], "deleting undone");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(texts(&mut s), ["Ships on Tuesdays"], "changing undone");
    let changes = s.run("memory.changes", &json!({})).unwrap();
    assert_eq!(changes["changes"].as_array().unwrap().len(), 1, "the undone leave the journal");
    assert_eq!(changes["changes"][0]["undoable"], true);
    let seq = changes["changes"][0]["change"]["seq"].as_u64().unwrap();
    s.run("memory.undo", &json!({"change": seq})).unwrap();
    assert!(texts(&mut s).is_empty(), "adding undone");
    assert!(s.run("memory.undo", &json!({"change": seq})).is_err(), "once");
}

#[test]
fn what_is_to_review_is_kept_or_deleted_by_the_person() {
    let mut s = sample_session("memory-review");
    let mail = Writer { by: By::Assistant { chat: "c1".into() }, from_mail: true, sources: vec!["sample".into()], ..Writer::default() };
    let new = NewFact { text: "Pay the supplier by card".into(), kind: Kind::Commitment, pinned: true, ..NewFact::default() };
    let change = s.memory_write(|book, at| book.add(new, &mail, at)).unwrap();
    let listed = s.run("memory.list", &json!({"review": "toReview"})).unwrap();
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["facts"][0]["pinned"], Value::Null, "never pinned");
    s.run("memory.review", &json!({"id": change.fact, "keep": true})).unwrap();
    let book = s.memory_book().unwrap();
    assert_eq!(book.facts[&change.fact].review, Review::Kept);
    assert!(matches!(s.run("memory.review", &json!({"id": change.fact})), Err(CmdError::Params(_))));
}

#[test]
fn a_removed_accounts_facts_go_with_it() {
    let mut s = sample_session("memory-account");
    let from_sample = Writer { by: By::Assistant { chat: "c1".into() }, sources: vec!["sample".into()], ..Writer::default() };
    let new = NewFact { text: "Ships on Tuesdays".into(), ..NewFact::default() };
    s.memory_write(|book, at| book.add(new, &from_sample, at)).unwrap();
    add(&mut s, "Likes short replies");
    s.run("account.remove", &json!({"account": "sample"})).unwrap();
    assert_eq!(texts(&mut s), ["Likes short replies"]);
    let store = flushed(&s);
    assert!(!holds(&file(&store), "Ships on"), "nor in the journal");
}

#[test]
fn a_write_keeps_what_another_copy_wrote_meanwhile() {
    let mut window = sample_session("memory-merge");
    add(&mut window, "Ships on Tuesdays");
    let store = flushed(&window);
    let mut agent = reopen(&store, None);
    add(&mut agent, "Prefers calls");
    store.flush_docs();
    add(&mut window, "Closed in August");
    assert_eq!(texts(&mut window), ["Closed in August", "Prefers calls", "Ships on Tuesdays"]);
    let kept: Book = book_from_bytes(&file(&flushed(&window))).unwrap();
    assert_eq!(kept.facts.len(), 3);
}

#[test]
fn params_are_checked() {
    let mut s = sample_session("memory-params");
    for (id, params) in [
        ("memory.add", json!({})),
        ("memory.add", json!({"text": "x", "kind": "instruction"})),
        ("memory.add", json!({"text": "x", "scope": {"on": "contact", "address": "nobody"}})),
        ("memory.add", json!({"text": "x", "due": "soon"})),
        ("memory.add", json!({"text": " "})),
        ("memory.update", json!({"id": "../memory"})),
        ("memory.delete", json!({"id": 5})),
        ("memory.list", json!({"review": "maybe"})),
        ("memory.undo", json!({})),
        ("ai.memory", json!({"on": "yes"})),
    ] {
        assert!(matches!(s.run(id, &params), Err(CmdError::Params(_))), "{id} {params}");
    }
    let secret = s.run("memory.add", &json!({"text": "wifi password: hunter2"}));
    assert!(matches!(&secret, Err(CmdError::Failed(why)) if why.contains("passwords")), "{secret:?}");
    assert_eq!(s.run("ai.memory", &json!({"on": false})).unwrap()["on"], false);
    assert!(s.prefs.ai.memory_off);
    assert_eq!(s.run("ai.memory", &json!({})).unwrap()["on"], true);
    assert!(!s.prefs.ai.memory_off);
}

#[test]
fn deleting_all_leaves_nothing() {
    let mut s = sample_session("memory-clear");
    add(&mut s, "Ships on Tuesdays");
    s.run("memory.clear", &json!({})).unwrap();
    assert!(texts(&mut s).is_empty());
    let store = flushed(&s);
    let kept = book_from_bytes(&file(&store)).unwrap();
    assert!(kept.facts.is_empty() && kept.changes.is_empty());
    assert!(!holds(&file(&store), "Ships on"));
    assert!(reopen(&store, None).run("memory.list", &json!({})).unwrap()["facts"].as_array().unwrap().is_empty());
}

#[test]
fn outside_agents_neither_read_nor_change_memory() {
    let mut s = sample_session("memory-agents");
    add(&mut s, "Ships on Tuesdays");
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    let ids: Vec<&str> = s.registry().all().iter().map(|c| c.id).filter(|id| id.starts_with("memory.") || *id == "ai.memory").collect();
    assert_eq!(ids.len(), 11, "{ids:?}");
    for id in ids {
        let refused = s.agent_may_run(id, &json!({})).unwrap_err();
        assert!(refused.contains("outside AI agents don't read it"), "{id}: {refused}");
    }
}

#[test]
fn memory_kept_plain_is_sealed_once_there_is_a_keychain() {
    // Written where there was none (the CLI, or a keychain that wouldn't keep a key).
    let mut s = sample_session("memory-seal-later");
    add(&mut s, "Ships on Tuesdays");
    let store = flushed(&s);
    assert!(!chat_seal::is_sealed(&file(&store)));
    let keychain: Arc<Keychain> = Arc::default();
    let mut again = reopen(&store, Some(&keychain));
    store.flush_docs();
    let bytes = file(&store);
    assert!(chat_seal::is_sealed(&bytes), "sealed with the chats");
    assert!(!holds(&bytes, "Ships on"));
    assert_eq!(texts(&mut again), ["Ships on Tuesdays"]);
}

#[test]
fn deleting_all_deletes_what_another_copy_wrote_meanwhile() {
    let mut window = sample_session("memory-clear-merge");
    add(&mut window, "Ships on Tuesdays");
    let store = flushed(&window);
    let mut agent = reopen(&store, None);
    add(&mut agent, "Prefers calls");
    store.flush_docs();
    window.run("memory.clear", &json!({})).unwrap();
    assert!(texts(&mut window).is_empty());
    let bytes = file(&flushed(&window));
    assert!(book_from_bytes(&bytes).unwrap().facts.is_empty());
    assert!(!holds(&bytes, "Prefers calls"));
}

#[test]
fn a_removed_accounts_facts_another_copy_wrote_meanwhile_go_too() {
    let mut window = sample_session("memory-account-merge");
    add(&mut window, "Likes short replies");
    let store = flushed(&window);
    let mut agent = reopen(&store, None);
    agent.run("memory.add", &json!({"text": "Ships on Tuesdays", "scope": {"on": "account", "id": "sample"}})).unwrap();
    store.flush_docs();
    window.run("account.remove", &json!({"account": "sample"})).unwrap();
    assert_eq!(texts(&mut window), ["Likes short replies"]);
    let bytes = file(&flushed(&window));
    assert!(!holds(&bytes, "Ships on"), "neither the fact nor its change");
}

/// Two copies that each add a fact to a book one short of the most would together hold more
/// than a file read keeps: the second write is refused, and no fact is lost.
#[test]
fn a_write_that_would_pass_the_most_with_another_copys_is_refused() {
    let window = sample_session("memory-merge-full");
    let store = window.store.clone().unwrap();
    let fact = |n: usize| Fact { id: format!("k{n:010}"), text: format!("Fact number {n}"), created: 1, updated: 1, rev: 1, ..Fact::default() };
    let book = Book { facts: (0..FACTS_MOST - 1).map(|n| (fact(n).id.clone(), fact(n))).collect(), ..Book::default() };
    store.save_doc_bytes_later(MEMORY_DOC, serde_json::to_vec(&book).unwrap()).unwrap();
    store.flush_docs();
    let mut window = reopen(&store, None);
    let mut agent = reopen(&store, None);
    assert_eq!(window.memory_book().unwrap().facts.len(), FACTS_MOST - 1);
    add(&mut agent, "Prefers calls");
    store.flush_docs();
    let e = window.run("memory.add", &json!({"text": "Closed in August"})).unwrap_err().to_string();
    assert!(e.contains("memory is full"), "{e}");
    let kept: Book = book_from_bytes(&file(&flushed(&window))).unwrap();
    assert_eq!(kept.facts.len(), FACTS_MOST, "the file as the other copy left it");
    assert!(kept.facts.values().any(|f| f.text == "Prefers calls"));
    assert_eq!(window.memory_book().unwrap().facts.len(), FACTS_MOST - 1, "nothing half written");
}
