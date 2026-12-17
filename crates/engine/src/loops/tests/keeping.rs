//! Kept in `loops.json`: sealed with the chats' key where there's a keychain, read back after a
//! restart, locked without it; a damaged file set aside and never written over; done loops let
//! go after 90 days.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::Session;
use crate::chat_seal::{self, ChatKeychain};
use crate::tests::sample_session;
use mailcraft_store::Store;

/// A keychain in memory.
#[derive(Default)]
struct Keychain(Mutex<Option<String>>);

impl ChatKeychain for Keychain {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, key: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(key.to_string());
        Ok(())
    }
}

/// A session on `store` after a restart, with `keychain` when there's one.
fn reopened(store: &Store, keychain: Option<Arc<Keychain>>) -> Session {
    let mut s = Session::open(Some(store.clone()), mailcraft_model::dates::Clock::new(NOW, 0));
    if let Some(k) = keychain {
        s.lock_chats_with(k);
    }
    store.flush_docs();
    s
}

fn file(store: &Store) -> Vec<u8> {
    std::fs::read(store.root().join(LOOPS_DOC)).unwrap()
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

fn quarterly() -> LoopItem {
    LoopItem { goal: "Quarterly figures from Dana".into(), account: "sample".into(), ..agent_loop() }
}

#[test]
fn loops_are_kept_sealed_and_read_back_with_the_keychains_key() {
    let mut s = sample_session("loops-sealed");
    let keychain = Arc::new(Keychain::default());
    s.lock_chats_with(keychain.clone());
    s.loop_add(quarterly()).unwrap();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let bytes = file(&store);
    assert!(chat_seal::is_sealed(&bytes) && !holds(&bytes, "Quarterly"), "sealed, nothing plain");
    let mut again = reopened(&store, Some(keychain.clone()));
    assert_eq!(again.loop_items(), [quarterly()]);
    assert!(!again.loops_locked());
    // Without the key: locked, left as it is, and nothing changes it.
    for keychain in [None, Some(Arc::new(Keychain::default()))] {
        let mut away = reopened(&store, keychain);
        assert!(away.loops_locked() && away.loop_items().is_empty());
        assert_eq!(away.run("loops.open", &json!({})).unwrap()["locked"], true);
        let refused = away.loop_add(LoopItem { id: "l00000000bb".into(), ..quarterly() });
        assert!(matches!(refused, Err(crate::CmdError::Disabled(_))), "{refused:?}");
        store.flush_docs();
        assert_eq!(file(&store), bytes, "never written over");
    }
}

/// Without a keychain (the CLI, a portable copy), they're kept plain; once there's one, sealed.
#[test]
fn plain_loops_are_sealed_once_there_is_a_keychain() {
    let mut s = sample_session("loops-plain");
    s.loop_add(quarterly()).unwrap();
    let store = s.store.clone().unwrap();
    store.flush_docs();
    assert!(holds(&file(&store), "Quarterly"), "plain");
    let keychain = Arc::new(Keychain::default());
    let mut sealed = reopened(&store, Some(keychain.clone()));
    assert!(chat_seal::is_sealed(&file(&store)) && !holds(&file(&store), "Quarterly"));
    assert_eq!(sealed.loop_items(), [quarterly()]);
}

/// A damaged file is set aside as `.bad`, never written over; a loop in it that can't be one is
/// left out, the rest read.
#[test]
fn a_damaged_file_is_set_aside_and_a_bad_loop_left_out() {
    let s = sample_session("loops-damaged");
    let store = s.store.clone().unwrap();
    drop(s);
    std::fs::write(store.root().join(LOOPS_DOC), b"{\"loops\": [ not json").unwrap();
    let mut s = reopened(&store, None);
    assert!(s.loop_items().is_empty() && !s.loops_locked());
    s.loop_add(quarterly()).unwrap();
    store.flush_docs();
    assert_eq!(std::fs::read(store.root().join("loops.json.bad")).unwrap(), b"{\"loops\": [ not json");
    let good = serde_json::to_value(quarterly()).unwrap();
    let mixed = json!({"loops": [{"id": "bad"}, 5, "x", good, good, {"id": "l00000000cc", "account": "sample", "state": {"kind": "nonsense"}}]});
    std::fs::write(store.root().join(LOOPS_DOC), serde_json::to_vec(&mixed).unwrap()).unwrap();
    let mut s = reopened(&store, None);
    assert_eq!(s.loop_items(), [quarterly()], "the good one, once");
}

/// A file that can't be read at all (here a folder where the file goes; elsewhere the disk or
/// its permissions) isn't written over with the loops this run has: none.
#[test]
fn a_file_that_cant_be_read_isnt_written_over() {
    let s = sample_session("loops-unread");
    let store = s.store.clone().unwrap();
    drop(s);
    std::fs::create_dir(store.root().join(LOOPS_DOC)).unwrap();
    let mut s = reopened(&store, None);
    assert!(s.loop_items().is_empty());
    let refused = s.loop_add(quarterly());
    assert!(matches!(refused, Err(crate::CmdError::Failed(_))), "{refused:?}");
    assert!(s.loop_items().is_empty());
}

/// A removed account's loops go with it, as its chats do; another account's stay.
#[test]
fn a_removed_accounts_loops_go() {
    let mut s = sample_session("loops-removed");
    let home = LoopItem { id: id_from(2), account: "home".into(), ..quarterly() };
    s.loop_add(quarterly()).unwrap();
    s.loop_add(home.clone()).unwrap();
    s.remove_account("sample").unwrap();
    assert_eq!(s.loop_items(), std::slice::from_ref(&home));
    let store = s.store.clone().unwrap();
    store.flush_docs();
    assert_eq!(reopened(&store, None).loop_items(), [home], "kept so");
}

/// No more than [`OPEN_MOST`] open; a second of one id is refused.
#[test]
fn open_loops_are_capped() {
    let mut s = sample_session("loops-capped");
    for i in 0..OPEN_MOST {
        s.loop_add(LoopItem { id: id_from(i as u64), ..quarterly() }).unwrap();
    }
    let over = s.loop_add(LoopItem { id: id_from(9_999), ..quarterly() });
    assert!(matches!(over, Err(crate::CmdError::Failed(_))), "{over:?}");
    s.loop_step(&id_from(0), Trigger::Person(PersonAct::Done { summary: String::new() })).unwrap();
    s.loop_add(LoopItem { id: id_from(9_999), ..quarterly() }).unwrap();
    assert!(s.loop_add(LoopItem { id: id_from(9_999), ..quarterly() }).is_err(), "its id is kept");
}

/// What a file holds is read one loop at a time, at most [`KEPT_MOST`]; done and failed loops
/// go 90 days after they last changed, the oldest first past [`KEPT_MOST`].
#[test]
fn loops_are_read_and_let_go_within_their_caps() {
    let many: Vec<serde_json::Value> =
        (0..KEPT_MOST + 20).map(|i| serde_json::to_value(LoopItem { id: id_from(i as u64), ..agent_loop() }).unwrap()).collect();
    assert_eq!(crate::loops::keeping::sound_loops(many).len(), KEPT_MOST);
    let done = |id: u64, updated: i64| LoopItem { id: id_from(id), state: LoopState::Done { summary: String::new() }, updated, ..agent_loop() };
    let old_open = LoopItem { id: id_from(1), updated: NOW - 400 * DAY, ..agent_loop() };
    let items = vec![old_open.clone(), done(2, NOW - 91 * DAY), done(3, NOW - 89 * DAY)];
    let kept: Vec<String> = crate::loops::keeping::pruned(items, NOW).into_iter().map(|l| l.id).collect();
    assert_eq!(kept, [id_from(1), id_from(3)], "open ones stay however old");
    let full: Vec<LoopItem> =
        (0..KEPT_MOST as u64 + 2).map(|i| if i < 3 { done(i, NOW - DAY + i as i64) } else { LoopItem { id: id_from(i), ..agent_loop() } }).collect();
    let kept = crate::loops::keeping::pruned(full, NOW);
    assert_eq!(kept.len(), KEPT_MOST);
    assert!(!kept.iter().any(|l| l.id == id_from(0) || l.id == id_from(1)) && kept.iter().any(|l| l.id == id_from(2)), "the oldest closed went");
}
