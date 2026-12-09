use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mailcraft_model::{AiApi, AiDone, AiEndpoint, AiWork, Event, Folder, Job, MessageKey, Summary};
use mailcraft_store::Store;
use mailcraft_store::search::{Meanings, meaning_identity};

use super::{FileMeanings, MeaningVectors, VectorsError, VectorsState};
use crate::fakes::fake_ai::ModelServer;
use crate::waiting::{events_until, eventually};
use crate::worker::{MemoryCredentials, Pool};

const MODEL: &str = "ollama nomic-embed-text";

/// Vectors kept in memory, as another backend than files keeps them: its pages of identities
/// two at a time, what it was asked kept in order, and a method made to fail.
#[derive(Default)]
struct Fake {
    sets: Mutex<HashMap<String, (String, BTreeMap<u64, Vec<i8>>)>>,
    calls: Mutex<Vec<String>>,
    fails: Mutex<Option<(&'static str, VectorsError)>>,
    /// Every page of identities the same one, whatever is asked.
    round: Mutex<bool>,
}

impl Fake {
    fn holding(account: &str, model: &str, ids: &[u64]) -> Arc<Fake> {
        let fake = Arc::new(Fake::default());
        let set = ids.iter().map(|id| (*id, vec![1, 2, 3])).collect();
        fake.sets.lock().unwrap().insert(account.into(), (model.into(), set));
        fake
    }

    fn called(&self, what: &str) -> Result<(), VectorsError> {
        self.calls.lock().unwrap().push(what.to_string());
        let method = what.split(' ').next().unwrap();
        match self.fails.lock().unwrap().as_ref() {
            Some((m, e)) if *m == method => Err(e.clone()),
            _ => Ok(()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn ids(&self, account: &str) -> Vec<u64> {
        self.sets.lock().unwrap().get(account).map(|(_, s)| s.keys().copied().collect()).unwrap_or_default()
    }
}

impl MeaningVectors for Fake {
    fn state(&self, account: &str) -> Result<VectorsState, VectorsError> {
        self.called(&format!("state {account}"))?;
        let sets = self.sets.lock().unwrap();
        let Some((model, set)) = sets.get(account) else { return Ok(VectorsState::default()) };
        Ok(VectorsState { model: model.clone(), dims: 3, count: set.len() as u64 })
    }

    fn known(&self, account: &str, after: Option<u64>, most: usize) -> Result<Vec<u64>, VectorsError> {
        self.called(&format!("known {account}"))?;
        let from = if *self.round.lock().unwrap() { None } else { after };
        let ids = self.ids(account);
        Ok(ids.into_iter().filter(|id| from.is_none_or(|a| *id > a)).take(most.min(2)).collect())
    }

    fn add(&self, account: &str, model: &str, vectors: Vec<(u64, Vec<i8>)>) -> Result<(), VectorsError> {
        self.called(&format!("add {account} {}", vectors.len()))?;
        let mut sets = self.sets.lock().unwrap();
        let set = sets.entry(account.into()).or_default();
        if set.0 != model {
            *set = (model.into(), BTreeMap::new());
        }
        for (id, v) in vectors {
            set.1.entry(id).or_insert(v);
        }
        Ok(())
    }

    fn drop_ids(&self, account: &str, ids: &[u64]) -> Result<(), VectorsError> {
        self.called(&format!("drop {account} {ids:?}"))?;
        if let Some((_, set)) = self.sets.lock().unwrap().get_mut(account) {
            set.retain(|id, _| !ids.contains(id));
        }
        Ok(())
    }

    fn settle(&self, account: &str) -> Result<(), VectorsError> {
        self.called(&format!("settle {account}"))
    }

    fn account_removed(&self, account: &str) {
        let _ = self.called(&format!("removed {account}"));
        self.sets.lock().unwrap().remove(account);
    }
}

/// What a pass reported last, once it finished: its id's report.
fn pass_ended(seen: &[Event], want: u64) -> Option<(u64, u64, Option<String>)> {
    seen.iter().find_map(|e| match e {
        Event::Ai { done: AiDone::Meaning { id, embedded, total, finished: true, error, .. } } if *id == want => {
            Some((*embedded, *total, error.clone()))
        }
        _ => None,
    })
}

/// Account `a1`'s folders: each listed with its messages' uids and dates (a uid's message
/// dated the uid times a thousand), its messages' identities returned.
fn mailbox(store: &Store, folders: &[(&str, &[u32])]) -> HashMap<String, Vec<u64>> {
    let folder = |path: &str| Folder { account: "a1".into(), path: path.into(), selectable: true, ..Default::default() };
    let all: Vec<Folder> = folders.iter().map(|(path, _)| folder(path)).collect();
    store.save_folders("a1", &all).unwrap();
    let mut ids = HashMap::new();
    for (path, uids) in folders {
        let key = |uid: u32| MessageKey { account: "a1".into(), folder: (*path).into(), validity: 7, uid };
        let messages: Vec<Summary> = uids
            .iter()
            .map(|uid| Summary { key: key(*uid), subject: format!("{path} {uid}"), date: i64::from(*uid) * 1000, ..Default::default() })
            .collect();
        ids.insert(path.to_string(), messages.iter().map(|m| meaning_identity(&m.key, &m.message_id, m.size)).collect());
        let state =
            mailcraft_store::FolderState { validity: 7, uid_next: 9, messages: messages.into_iter().map(Into::into).collect(), ..Default::default() };
        store.save_folder("a1", path, &state).unwrap();
    }
    ids
}

fn pass(id: u64, server: &ModelServer) -> Job {
    let endpoint = AiEndpoint { api: AiApi::Ollama, url: server.base.clone(), model: "nomic-embed-text".into() };
    Job::Ai { work: AiWork::Meaning { id, account: "a1".into(), endpoint, key: None, model: MODEL.into() } }
}

/// The texts each request to the model held, in turn.
fn texts_sent(server: &ModelServer) -> Vec<Vec<String>> {
    let input = |b: &serde_json::Value| b["input"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
    server.seen().iter().map(|r| input(&r.body)).collect()
}

/// The pass over vectors kept elsewhere than in files: what it lacks embedded, newest first,
/// and kept a turn at a time; what it has read a page at a time; the vectors of mail gone let
/// go only after a whole listing; settled at the end either way.
#[test]
fn a_pass_over_another_backend_embeds_only_what_it_lacks_newest_first() {
    let store = Store::failing();
    let ids = mailbox(&store, &[("INBOX", &[1, 2, 3, 4]), ("Plans", &[1, 2])]);
    let inbox = &ids["INBOX"];
    let (dead_one, dead_two) = (u64::MAX - 1, u64::MAX);
    let held = [inbox[0], inbox[1], inbox[2], dead_one, dead_two];
    let fake = Fake::holding("a1", MODEL, &held);
    let server = ModelServer::start();
    let mut p = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    p.set_meanings(fake.clone());
    // Plans' list can't be read: nothing is let go, and only the Inbox's new message is sent.
    let plans_body = store.body_path(&MessageKey { account: "a1".into(), folder: "Plans".into(), validity: 7, uid: 1 });
    let plans_dir = plans_body.parent().and_then(std::path::Path::parent).and_then(std::path::Path::file_name).unwrap();
    store.fail(Some(&format!("{}/state.json", plans_dir.to_string_lossy())), None);
    p.submit(pass(1, &server));
    let seen = events_until(&p, "the pass ended", |s| pass_ended(s, 1).is_some());
    assert_eq!(pass_ended(&seen, 1), Some((4, 4, None)));
    let calls = fake.calls();
    assert_eq!(calls.iter().filter(|c| c.starts_with("known")).count(), 4, "five identities, two a page, then an empty page: {calls:?}");
    assert!(!calls.iter().any(|c| c.starts_with("drop")), "{calls:?}");
    assert_eq!(calls.last().map(String::as_str), Some("settle a1"));
    let sent = texts_sent(&server);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].len() == 1 && sent[0][0].contains("Subject: INBOX 4"), "{sent:?}");
    // Read whole: the dead let go, and Plans' two sent newest first.
    store.fail(None, None);
    fake.calls.lock().unwrap().clear();
    p.submit(pass(2, &server));
    let seen = events_until(&p, "the second pass ended", |s| pass_ended(s, 2).is_some());
    assert_eq!(pass_ended(&seen, 2), Some((6, 6, None)));
    let calls = fake.calls();
    assert!(
        calls.contains(&format!("drop a1 {:?}", [dead_one, dead_two])) || calls.contains(&format!("drop a1 {:?}", [dead_two, dead_one])),
        "{calls:?}"
    );
    assert!(calls.contains(&"add a1 2".to_string()), "{calls:?}");
    assert_eq!(calls.last().map(String::as_str), Some("settle a1"));
    let sent = texts_sent(&server);
    assert_eq!(sent.len(), 2);
    assert!(sent[1].len() == 2 && sent[1][0].contains("Subject: Plans 2") && sent[1][1].contains("Subject: Plans 1"), "newest first: {sent:?}");
    let kept: HashSet<u64> = fake.ids("a1").into_iter().collect();
    assert_eq!(kept, ids.values().flatten().copied().collect::<HashSet<u64>>());
}

/// Where the vectors are kept can't be reached, or has no room, or lists without end: the pass
/// ends with why, and is settled.
#[test]
fn an_unreachable_full_or_endless_backend_ends_the_pass_with_its_error() {
    let store = Store::memory();
    let ids = mailbox(&store, &[("INBOX", &[1, 2])]);
    let server = ModelServer::start();
    let mut p = Pool::new(store, Arc::new(MemoryCredentials::default()));
    let unreachable = Fake::holding("a1", MODEL, &[]);
    *unreachable.fails.lock().unwrap() = Some(("state", VectorsError::Unavailable("the store stopped".into())));
    p.set_meanings(unreachable.clone());
    p.submit(pass(1, &server));
    let seen = events_until(&p, "the pass ended", |s| pass_ended(s, 1).is_some());
    let error = pass_ended(&seen, 1).and_then(|(_, _, e)| e);
    assert_eq!(error.as_deref(), Some("search by meaning's vectors can't be reached now: the store stopped"));
    assert_eq!(unreachable.calls().last().map(String::as_str), Some("settle a1"));
    assert!(server.seen().is_empty(), "nothing sent to the model");

    let full = Fake::holding("a1", MODEL, &[]);
    *full.fails.lock().unwrap() = Some(("add", VectorsError::Full));
    p.set_meanings(full.clone());
    p.submit(pass(2, &server));
    let seen = events_until(&p, "the second pass ended", |s| pass_ended(s, 2).is_some());
    let error = pass_ended(&seen, 2).and_then(|(_, _, e)| e);
    assert_eq!(error.as_deref(), Some("there's no room left for search by meaning's vectors"));
    assert_eq!(full.calls().last().map(String::as_str), Some("settle a1"));

    let endless = Fake::holding("a1", MODEL, &ids["INBOX"]);
    *endless.round.lock().unwrap() = true;
    p.set_meanings(endless.clone());
    p.submit(pass(3, &server));
    let seen = events_until(&p, "the third pass ended", |s| pass_ended(s, 3).is_some());
    let error = pass_ended(&seen, 3).and_then(|(_, _, e)| e);
    assert_eq!(error.as_deref(), Some("the vectors kept were listed out of order"));
    assert_eq!(endless.calls().iter().filter(|c| c.starts_with("known")).count(), 2, "stopped at the second page");
}

/// An account removed: its vectors go from where they're kept.
#[test]
fn a_removed_accounts_vectors_go() {
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let fake = Fake::holding("a1", MODEL, &[1, 2]);
    p.set_meanings(fake.clone());
    p.submit(Job::Remove { account: "a1".into() });
    eventually("the vectors let go", || fake.calls().contains(&"removed a1".to_string()));
    assert!(fake.ids("a1").is_empty());
}

/// The files list their identities a page at a time, smallest first, and keep their rule of
/// letting the dead go only once more than a quarter are.
#[test]
fn files_list_their_vectors_in_pages_and_let_the_dead_go_by_the_quarter() {
    let store = Store::memory();
    let files = FileMeanings::new(store.clone());
    assert_eq!(files.state("a1"), Ok(VectorsState::default()));
    assert_eq!(files.known("a1", None, 2), Ok(Vec::new()));
    let five = [5, 1, 9, 3, 7].map(|id| (id, vec![1_i8, 2, 3])).to_vec();
    files.add("a1", "m", five).unwrap();
    assert_eq!(files.state("a1"), Ok(VectorsState { model: "m".into(), dims: 3, count: 5 }));
    let pages: Vec<Vec<u64>> = [None, Some(3), Some(7), Some(9)].iter().map(|after| files.known("a1", *after, 2).unwrap()).collect();
    assert_eq!(pages, [vec![1, 3], vec![5, 7], vec![9], vec![]]);
    assert_eq!(files.known("a1", None, 0), Ok(Vec::new()));
    // One of five dead: kept. Two: let go.
    files.drop_ids("a1", &[1]).unwrap();
    files.settle("a1").unwrap();
    assert_eq!(Meanings::open(&store, "a1").unwrap().len(), 5);
    files.drop_ids("a1", &[1, 3]).unwrap();
    files.settle("a1").unwrap();
    let kept: HashSet<u64> = Meanings::open(&store, "a1").unwrap().vectors().map(|(id, _)| id).collect();
    assert_eq!(kept, HashSet::from([5, 7, 9]));
    // Settled, they're read again: what the files hold now.
    assert_eq!(files.state("a1").map(|s| s.count), Ok(3));
}
