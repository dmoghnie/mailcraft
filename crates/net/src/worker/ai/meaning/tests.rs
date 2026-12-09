use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};

use mailcraft_model::search::meaning::likeness;
use mailcraft_model::{AiApi, AiDone, AiEndpoint, AiWork, Event, Folder, Job, MessageKey, NearestIn, Summary};
use mailcraft_store::Store;
use mailcraft_store::search::{Meanings, meaning_identity};

use super::{FileMeanings, MeaningVectors, Nearby, NearestAsk, VectorsError, VectorsState};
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
    /// The method that fails, alone (`"nearest"`) or for one account (`"nearest a1"`).
    fails: Mutex<Option<(&'static str, VectorsError)>>,
    /// Every page of identities the same one, whatever is asked.
    round: Mutex<bool>,
    /// What a search answers, whatever is asked.
    found: Mutex<Option<Nearby>>,
    /// A search waits for word before it answers.
    gate: Mutex<Option<mpsc::Receiver<()>>>,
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
            Some((m, e)) if *m == method || *m == what => Err(e.clone()),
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

    fn nearest(&self, account: &str, ask: &NearestAsk<'_>) -> Result<Nearby, VectorsError> {
        self.called(&format!("nearest {account}"))?;
        if let Some(gate) = self.gate.lock().unwrap().take() {
            gate.recv().unwrap();
        }
        if let Some(found) = self.found.lock().unwrap().clone() {
            return Ok(found);
        }
        let sets = self.sets.lock().unwrap();
        let Some((_, set)) = sets.get(account).filter(|(model, _)| model == ask.model) else { return Ok(Nearby::default()) };
        let mut hits: Vec<(u64, i32)> = set
            .iter()
            .filter(|(id, _)| ask.among.is_none_or(|a| a.contains(id)))
            .filter_map(|(id, v)| likeness(ask.query, v).filter(|l| *l >= ask.least).map(|l| (*id, l)))
            .collect();
        hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        hits.truncate(ask.most);
        Ok(Nearby { count: set.len() as u64, hits })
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

/// A search for the likest messages, `most` an account at least `least` alike, of `accounts`
/// (each with the messages searched, none: all).
fn search(id: u64, query: Vec<i8>, most: u32, least: i32, accounts: &[(&str, Option<Vec<u64>>)]) -> Job {
    let accounts = accounts.iter().map(|(a, among)| NearestIn { account: (*a).into(), among: among.clone() }).collect();
    Job::Ai { work: AiWork::MeaningNearest { id, model: MODEL.into(), vector: query, most, least, accounts } }
}

/// Search `id`'s answer: what it found, the counts, and why it ended short.
type Found = (Vec<(String, Vec<(u64, i32)>)>, Vec<(String, u64)>, Option<String>);

fn found(p: &Pool, want: u64) -> Found {
    let answer = |seen: &[Event]| {
        seen.iter().find_map(|e| match e {
            Event::Ai { done: AiDone::MeaningNearest { id, hits, counts, error } } if *id == want => {
                Some((hits.clone(), counts.clone(), error.clone()))
            }
            _ => None,
        })
    };
    let seen = events_until(p, "the search answered", |s| answer(s).is_some());
    answer(&seen).unwrap()
}

/// A search limited to some messages finds the likest of those, though the account's likest
/// lie elsewhere; another model's vectors, and an account with none, count none; and what a
/// pass adds is found by the next search.
#[test]
fn a_search_finds_the_likest_among_the_messages_it_asks_about() {
    let store = Store::memory();
    let files = Arc::new(FileMeanings::new(store.clone()));
    let close: Vec<(u64, Vec<i8>)> = (1..=5).map(|id| (id, vec![120, 10, 10])).collect();
    files.add("a1", MODEL, close).unwrap();
    files.add("a1", MODEL, vec![(100, vec![10, 120, 10]), (101, vec![60, 60, 60]), (102, vec![10, 10, 100])]).unwrap();
    files.add("a3", "another model", vec![(1, vec![120, 10, 10])]).unwrap();
    files.settle("a1").unwrap();
    files.settle("a3").unwrap();
    let mut p = Pool::new(store, Arc::new(MemoryCredentials::default()));
    p.set_meanings(files.clone());
    let query = vec![120, 10, 10];

    p.submit(search(1, query.clone(), 2, i32::MIN, &[("a1", None)]));
    let (hits, counts, error) = found(&p, 1);
    assert_eq!((hits, counts, error), (vec![("a1".into(), vec![(1, 14_600), (2, 14_600)])], vec![("a1".into(), 8)], None));

    let among = Some(vec![100, 101, 102, 999]);
    p.submit(search(2, query.clone(), 2, i32::MIN, &[("a1", among.clone()), ("a2", None), ("a3", None)]));
    let (hits, counts, error) = found(&p, 2);
    assert_eq!(hits, [("a1".into(), vec![(101, 8_400), (100, 2_500)]), ("a2".into(), vec![]), ("a3".into(), vec![])]);
    assert_eq!((counts, error), (vec![("a1".into(), 8), ("a2".into(), 0), ("a3".into(), 0)], None));

    // Counts alone.
    p.submit(search(3, Vec::new(), 0, i32::MIN, &[("a1", None)]));
    assert_eq!(found(&p, 3), (vec![], vec![("a1".into(), 8)], None));

    // A pass adds one: the next search finds it, though the last read them a moment ago.
    files.add("a1", MODEL, vec![(103, vec![120, 10, 10])]).unwrap();
    files.settle("a1").unwrap();
    p.submit(search(4, query, 1, 8_000, &[("a1", among)]));
    assert_eq!(found(&p, 4), (vec![("a1".into(), vec![(101, 8_400)])], vec![("a1".into(), 9)], None));
}

/// A search stopped as it goes ends with why, keeping what it found; one that can't reach the
/// vectors ends with that; and one asking past the caps is refused before anything is asked.
#[test]
fn a_search_stopped_or_failing_or_asking_too_much_ends_with_why() {
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let fake = Fake::holding("a1", MODEL, &[1, 2]);
    let (go, gate) = mpsc::channel();
    *fake.gate.lock().unwrap() = Some(gate);
    p.set_meanings(fake.clone());
    p.submit(search(1, vec![1, 2, 3], 5, i32::MIN, &[("a1", None), ("a2", None)]));
    eventually("the search began", || fake.calls().contains(&"nearest a1".to_string()));
    p.submit(Job::Ai { work: AiWork::Cancel { id: 1 } });
    go.send(()).unwrap();
    let (hits, counts, error) = found(&p, 1);
    assert_eq!(error.as_deref(), Some("the search was stopped"));
    assert_eq!((hits, counts), (vec![("a1".into(), vec![(1, 14), (2, 14)])], vec![("a1".into(), 2)]), "what was found kept");
    assert!(!fake.calls().contains(&"nearest a2".to_string()), "stopped before the next account");

    *fake.fails.lock().unwrap() = Some(("nearest", VectorsError::Unavailable("the store stopped".into())));
    p.submit(search(2, vec![1, 2, 3], 5, i32::MIN, &[("a1", None)]));
    let (hits, counts, error) = found(&p, 2);
    assert_eq!((hits.len(), counts.len()), (0, 0));
    assert_eq!(error.as_deref(), Some("search by meaning's vectors can't be reached now: the store stopped"));

    fake.calls.lock().unwrap().clear();
    let many: Vec<(&str, Option<Vec<u64>>)> = vec![("a1", None); 33];
    p.submit(search(3, vec![1, 2, 3], 5, i32::MIN, &many));
    assert_eq!(found(&p, 3).2.as_deref(), Some("search by meaning searches at most 32 accounts at once"));
    p.submit(search(4, vec![1, 2, 3], 5, i32::MIN, &[("a1", Some((0..20_001).collect()))]));
    assert_eq!(found(&p, 4).2.as_deref(), Some("search by meaning searches among at most 20000 messages of an account"));
    p.submit(search(5, vec![1; 8193], 5, i32::MIN, &[("a1", None)]));
    assert_eq!(found(&p, 5).2.as_deref(), Some("the question's vector is longer than any model's"));
    assert!(fake.calls().is_empty(), "nothing asked of the vectors: {:?}", fake.calls());
}

/// One account whose vectors can't be read loses only its own likest: the accounts after it
/// are still searched, and the answer says why one is missing.
#[test]
fn a_search_goes_on_past_an_account_whose_vectors_cant_be_read() {
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let fake = Fake::holding("a2", MODEL, &[1]);
    fake.sets.lock().unwrap().insert("a3".into(), (MODEL.into(), BTreeMap::from([(2, vec![1, 2, 3])])));
    *fake.fails.lock().unwrap() = Some(("nearest a1", VectorsError::Unavailable("its file is locked".into())));
    p.set_meanings(fake.clone());
    p.submit(search(1, vec![1, 2, 3], 5, i32::MIN, &[("a1", None), ("a2", None), ("a3", None)]));
    let (hits, counts, error) = found(&p, 1);
    assert_eq!(hits, [("a2".into(), vec![(1, 14)]), ("a3".into(), vec![(2, 14)])]);
    assert_eq!(counts, [("a2".into(), 1), ("a3".into(), 1)], "the account that failed has no count");
    assert_eq!(error.as_deref(), Some("search by meaning's vectors can't be reached now: its file is locked"));
}

/// What the vectors answer is checked as any answer from elsewhere: each message once, among
/// those asked about, at least as alike as asked, likest first, no more than asked for.
#[test]
fn a_searchs_answer_from_where_the_vectors_are_kept_is_checked() {
    let mut p = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let fake = Fake::holding("a1", MODEL, &[]);
    let junk = vec![(7, 50), (3, 90), (7, 50), (8, 99), (4, -1), (5, 60), (6, 70), (u64::MAX, 90)];
    *fake.found.lock().unwrap() = Some(Nearby { count: 2, hits: junk });
    p.set_meanings(fake.clone());
    p.submit(search(1, vec![1, 2, 3], 3, 0, &[("a1", Some(vec![3, 4, 5, 6, 7, u64::MAX]))]));
    let (hits, counts, error) = found(&p, 1);
    assert_eq!(hits, [("a1".into(), vec![(3, 90), (u64::MAX, 90), (6, 70)])]);
    assert_eq!((counts, error), (vec![("a1".into(), 2)], None));
    // Past the most any search asks for: no more than that.
    let many: Vec<(u64, i32)> = (0..5_000).map(|id| (id, 1)).collect();
    *fake.found.lock().unwrap() = Some(Nearby { count: 5_000, hits: many });
    p.submit(search(2, vec![1, 2, 3], u32::MAX, 0, &[("a1", None)]));
    let (hits, _, _) = found(&p, 2);
    assert_eq!(hits.first().map(|(_, h)| h.len()), Some(1_000));
}
