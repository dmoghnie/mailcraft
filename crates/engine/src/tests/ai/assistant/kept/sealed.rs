//! The chats kept sealed with a key in the system keychain (gap 41): read back with it, refused
//! changed or moved, sealed when kept plain before, and listed as locked without it.

use std::sync::{Arc, Mutex};

use super::*;
use crate::chat_seal::{self, ChatKeychain};
use mailcraft_store::Store;

/// A keychain in memory; `keeps: false` is one that won't keep a key, and `misses` how many
/// times it fails to give the one it has.
struct Keychain {
    key: Mutex<Option<String>>,
    keeps: bool,
    misses: Mutex<u32>,
}

impl Keychain {
    fn new() -> Arc<Keychain> {
        Arc::new(Keychain { key: Mutex::new(None), keeps: true, misses: Mutex::new(0) })
    }
}

impl ChatKeychain for Keychain {
    fn get(&self) -> Option<String> {
        let mut misses = self.misses.lock().unwrap();
        if *misses > 0 {
            *misses -= 1;
            return None;
        }
        self.key.lock().unwrap().clone()
    }
    fn set(&self, key: &str) -> Result<(), String> {
        if !self.keeps {
            return Err("the keychain is locked".into());
        }
        *self.key.lock().unwrap() = Some(key.to_string());
        Ok(())
    }
}

fn open(store: &Store, keychain: Option<&Arc<Keychain>>) -> Session {
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    if let Some(k) = keychain {
        s.lock_chats_with(k.clone());
    }
    store.flush_docs();
    s
}

/// A chat asked `said` and answered `answer`, kept.
fn kept_chat(s: &mut Session, said: &str, answer_with: &str) -> String {
    let c = send(s, None, said);
    let (q, _) = question(s);
    answer(s, q, answer_with);
    s.take_jobs();
    s.store.clone().unwrap().flush_docs();
    c
}

fn file(store: &Store, name: &str) -> Vec<u8> {
    std::fs::read(store.root().join(name)).unwrap()
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

fn listed(s: &mut Session) -> Vec<Value> {
    s.run("assistant.chats", &json!({})).unwrap()["chats"].as_array().unwrap().clone()
}

/// With a keychain, a chat and the list of them are kept sealed, nothing of them plain; the key
/// is made once, at the first chat, and they read back with it after a restart.
#[test]
fn chats_are_kept_sealed_and_read_back_with_the_keychains_key() {
    let mut s = ready("assistant-sealed");
    let keychain = Keychain::new();
    s.lock_chats_with(keychain.clone());
    assert!(keychain.get().is_none(), "no key made before a chat needs one");
    let c = kept_chat(&mut s, "Quarterly figures for Riley", "The figures are in.");
    let store = s.store.clone().unwrap();
    let key = keychain.get().expect("a key made for the first chat");
    for name in [format!("assistant-{c}.json"), "assistant.json".into()] {
        let bytes = file(&store, &name);
        assert!(chat_seal::is_sealed(&bytes), "{name} sealed");
        assert!(!holds(&bytes, "Quarterly") && !holds(&bytes, "figures are in"), "{name} holds nothing plain");
    }
    let mut again = open(&store, Some(&keychain));
    assert_eq!(listed(&mut again)[0]["title"], "Quarterly figures for Riley");
    assert_eq!(listed(&mut again)[0]["locked"], false);
    assert_eq!(chat(&mut again, &c)["chat"]["turns"][1]["text"], "The figures are in.");
    assert_eq!(again.locked_chats(), 0);
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    kept_chat(&mut again, "Another", "Yes.");
    assert_eq!(keychain.get(), Some(key), "the same key: never made again");
}

/// A sealed chat changed on the disk, or another chat's file put in its place, is refused: set
/// aside as damaged, and none of what the other said shows in it.
#[test]
fn a_changed_or_swapped_chat_file_is_refused() {
    let mut s = ready("assistant-sealed-changed");
    let keychain = Keychain::new();
    s.lock_chats_with(keychain.clone());
    let first = kept_chat(&mut s, "First chat", "About the first.");
    let second = kept_chat(&mut s, "Second chat", "About the second.");
    let store = s.store.clone().unwrap();
    let (first_file, second_file) = (format!("assistant-{first}.json"), format!("assistant-{second}.json"));
    // The second's file in the first's place.
    std::fs::write(store.root().join(&first_file), file(&store, &second_file)).unwrap();
    // The second's changed at its last byte.
    let mut changed = file(&store, &second_file);
    *changed.last_mut().unwrap() ^= 1;
    std::fs::write(store.root().join(&second_file), changed).unwrap();
    let mut again = open(&store, Some(&keychain));
    for (c, name) in [(&first, &first_file), (&second, &second_file)] {
        let v = chat(&mut again, c);
        assert!(!v.to_string().contains("About the"), "{c} refused: {v}");
        assert!(store.root().join(format!("{name}.bad")).exists(), "{name} set aside");
    }
}

/// Chats kept plain before (by a MailCraft before this, or with no keychain) read as they are,
/// and are sealed as the keychain is given: at once, not only at their next change.
#[test]
fn plain_chats_are_read_then_sealed() {
    let mut s = ready("assistant-sealed-plain");
    let c = kept_chat(&mut s, "Kept plain", "Plainly.");
    let store = s.store.clone().unwrap();
    let name = format!("assistant-{c}.json");
    assert!(holds(&file(&store, &name), "Plainly."), "no keychain: plain");
    let keychain = Keychain::new();
    let mut again = open(&store, Some(&keychain));
    for name in [name.as_str(), "assistant.json"] {
        let bytes = file(&store, name);
        assert!(chat_seal::is_sealed(&bytes) && !holds(&bytes, "Plainly") && !holds(&bytes, "Kept plain"), "{name} sealed at start");
    }
    assert_eq!(listed(&mut again)[0]["title"], "Kept plain");
    assert_eq!(chat(&mut again, &c)["chat"]["turns"][1]["text"], "Plainly.");
}

/// Without its key (a data folder from another computer, a keychain reset, or a copy with no
/// keychain), a sealed chat is listed as locked, never read as empty nor written over; it's
/// counted for the first start's list, and can be deleted. A new chat there is sealed with a key
/// of this keychain's.
#[test]
fn a_chat_without_its_key_is_listed_locked_and_can_be_deleted() {
    let mut s = ready("assistant-sealed-locked");
    s.lock_chats_with(Keychain::new());
    let c = kept_chat(&mut s, "Sealed elsewhere", "Far away.");
    let store = s.store.clone().unwrap();
    let name = format!("assistant-{c}.json");
    let sealed = file(&store, &name);

    let mut plain = open(&store, None);
    assert_eq!(plain.locked_chats(), 1, "no keychain: locked too");
    let elsewhere = Keychain::new();
    let mut again = open(&store, Some(&elsewhere));
    assert_eq!(again.locked_chats(), 1);
    let list = listed(&mut again);
    assert_eq!((list.len(), &list[0]["id"], &list[0]["locked"]), (1, &json!(c), &json!(true)), "{list:?}");
    let err = again.run("assistant.chat", &json!({"chat": c})).unwrap_err().to_string();
    assert!(err.contains("locked"), "{err}");
    assert!(again.assistant_shown(&c).is_none());
    // Old chats deleted as set: never a locked one, whose dates are sealed in it.
    assert_eq!(again.run("ai.keepChats", &json!({"days": 7})).unwrap()["deleted"], 0);
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    let new = kept_chat(&mut again, "A new one here", "Here.");
    assert_ne!(new, c);
    assert!(elsewhere.get().is_some(), "a key of this keychain's");
    assert!(chat_seal::is_sealed(&file(&store, &format!("assistant-{new}.json"))));
    assert_eq!(file(&store, &name), sealed, "the locked chat as it was");
    assert_eq!(again.locked_chats(), 1);

    again.run("assistant.delete", &json!({"chat": c})).unwrap();
    again.take_jobs();
    store.flush_docs();
    assert!(!store.root().join(&name).exists());
    assert_eq!(again.locked_chats(), 0);
    let list = listed(&mut open(&store, Some(&elsewhere)));
    assert_eq!((list.len(), &list[0]["title"]), (1, &json!("A new one here")));
}

/// A keychain that won't keep the key made: chats are kept plain that run, never lost, and
/// sealed at a start where it does.
#[test]
fn a_keychain_that_keeps_no_key_leaves_chats_plain() {
    let mut s = ready("assistant-sealed-unkept");
    s.lock_chats_with(Arc::new(Keychain { key: Mutex::new(None), keeps: false, misses: Mutex::new(0) }));
    let c = kept_chat(&mut s, "Not kept sealed", "Still kept.");
    let store = s.store.clone().unwrap();
    assert!(holds(&file(&store, &format!("assistant-{c}.json")), "Still kept."));
    let keychain = Keychain::new();
    let mut again = open(&store, Some(&keychain));
    assert!(chat_seal::is_sealed(&file(&store, &format!("assistant-{c}.json"))));
    assert_eq!(chat(&mut again, &c)["chat"]["turns"][1]["text"], "Still kept.");
}

/// A keychain that once fails to give the key it has: no key is made over it, which would lock
/// every chat sealed with the one it had.
#[test]
fn a_key_the_keychain_failed_to_give_once_is_never_replaced() {
    let mut s = ready("assistant-sealed-missed");
    let keychain = Keychain::new();
    s.lock_chats_with(keychain.clone());
    let first = kept_chat(&mut s, "Before the miss", "Kept.");
    let store = s.store.clone().unwrap();
    let key = keychain.get().unwrap();
    *keychain.misses.lock().unwrap() = 1;
    let mut again = open(&store, Some(&keychain));
    assert_eq!(again.locked_chats(), 1, "the miss: locked this once");
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    let second = kept_chat(&mut again, "After the miss", "Also kept.");
    assert_eq!(keychain.get(), Some(key), "the key kept, not replaced");
    let mut later = open(&store, Some(&keychain));
    assert_eq!(later.locked_chats(), 0);
    assert_eq!(chat(&mut later, &first)["chat"]["turns"][1]["text"], "Kept.");
    assert_eq!(chat(&mut later, &second)["chat"]["turns"][1]["text"], "Also kept.");
}

/// What chat `id`'s row in the list says: its title and when it was last changed.
fn row_of(s: &mut Session, id: &str) -> (Value, Value) {
    let list = listed(s);
    let row = list.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("{id} not listed: {list:?}"));
    (row["title"].clone(), row["updated"].clone())
}

/// A copy with no keychain (the CLI) lists the app's sealed chats as locked, and keeps that list
/// plain: a later run with the key reads each one's name and dates from it again, never the
/// blanks it was listed with, and none is taken for old and deleted for them.
#[test]
fn chats_listed_locked_by_a_copy_without_the_key_keep_their_names_and_dates() {
    let mut s = ready("assistant-sealed-cli");
    let keychain = Keychain::new();
    s.lock_chats_with(keychain.clone());
    let c = kept_chat(&mut s, "Sealed by the app", "Kept.");
    let store = s.store.clone().unwrap();
    let mut cli = open(&store, None);
    assert_eq!(listed(&mut cli)[0]["locked"], true);
    cli.take_jobs();
    store.flush_docs();
    let mut app = open(&store, Some(&keychain));
    assert_eq!(row_of(&mut app, &c), (json!("Sealed by the app"), json!(NOW)));
    assert_eq!(app.run("ai.keepChats", &json!({"days": 7})).unwrap()["deleted"], 0, "not taken for old");
    assert_eq!(chat(&mut app, &c)["chat"]["title"], "Sealed by the app");
    app.take_jobs();
    store.flush_docs();
    assert_eq!(row_of(&mut open(&store, Some(&keychain)), &c), (json!("Sealed by the app"), json!(NOW)));
}

/// A keychain that failed to give the key at the start, and gave it when a chat was kept: the
/// chats listed as locked meanwhile keep their names and dates, that run and the next.
#[test]
fn chats_listed_locked_through_a_keychain_miss_keep_their_names_and_dates() {
    let mut s = ready("assistant-sealed-miss-names");
    let keychain = Keychain::new();
    s.lock_chats_with(keychain.clone());
    let first = kept_chat(&mut s, "Before the miss", "Kept.");
    let store = s.store.clone().unwrap();
    *keychain.misses.lock().unwrap() = 1;
    let mut again = open(&store, Some(&keychain));
    assert_eq!(again.locked_chats(), 1);
    again.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    local(&mut again, "Local");
    kept_chat(&mut again, "After the miss", "Also kept.");
    assert_eq!(chat(&mut again, &first)["chat"]["title"], "Before the miss", "read once the key came");
    again.take_jobs();
    store.flush_docs();
    let mut later = open(&store, Some(&keychain));
    assert_eq!(row_of(&mut later, &first), (json!("Before the miss"), json!(NOW)));
    assert_eq!(later.run("ai.keepChats", &json!({"days": 7})).unwrap()["deleted"], 0);
    assert_eq!(chat(&mut later, &first)["chat"]["title"], "Before the miss");
}
