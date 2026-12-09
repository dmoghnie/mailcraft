//! Search by meaning's vectors kept in the agents' store, through the window's worker and the
//! private test helper, as the network layer's pass and searches reach them.
use super::super::super::meanings::{AgentMeanings, forget_removed_accounts};
use super::super::{ControlRequest, Events, STORE_REFUSED, STORE_UNAVAILABLE, meaning_answer};
use mailcraft_engine::model::search::meaning::{likeness, quantized};
use mailcraft_engine::model::{AccountConfig, AiDone, AiWork, Event, Job, NearestIn};
use mailcraft_engine::store::Store;
use mailcraft_net::worker::{MeaningVectors, MemoryCredentials, NearestAsk, Pool, VectorsError, VectorsState};
use serde_json::json;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MODEL: &str = "http://localhost:11434 nomic-embed-text";

/// A store made in a folder of the test's own, its first start (initdb) over before any request
/// is timed.
#[allow(clippy::unwrap_used)]
fn made(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-meanings-{name}-{}", std::process::id()));
    pollster::block_on(async {
        let db = mailcraft_agent_store::open(&root.join("agent-store")).await.unwrap();
        db.close().await.unwrap();
    });
    root
}

#[allow(clippy::unwrap_used)]
fn started(root: &Path) -> Events {
    Events::start(root, egui::Context::default()).unwrap()
}

/// A unit vector's quantized parts, pointing mostly along `axis`.
#[allow(clippy::unwrap_used)]
fn along(axis: usize, dims: usize) -> Vec<i8> {
    let v: Vec<f32> = (0..dims).map(|n| if n == axis { 4.0 } else { 0.5 }).collect();
    quantized(&v).unwrap()
}

fn ask<'a>(query: &'a [i8], most: usize, among: Option<&'a HashSet<u64>>) -> NearestAsk<'a> {
    NearestAsk { model: MODEL, query, most, least: i32::MIN, among }
}

#[test]
fn a_pass_keeps_vectors_and_a_search_finds_them_through_the_store() {
    let root = made("round-trip");
    let events = started(&root);
    let vectors = events.meanings();
    let account = "test:1";
    assert_eq!(vectors.state(account), Ok(VectorsState::default()));
    // As a pass keeps them: identities across the top bit, and more than a request takes.
    let ids: Vec<u64> = (0..130u64).map(|n| if n % 2 == 0 { n } else { u64::MAX - n }).collect();
    let kept: Vec<(u64, Vec<i8>)> = ids.iter().enumerate().map(|(n, id)| (*id, along(n % 8, 8))).collect();
    vectors.add(account, MODEL, kept.clone()).unwrap();
    assert_eq!(vectors.state(account), Ok(VectorsState { model: MODEL.into(), dims: 8, count: 130 }));
    // Listed a page at a time, smallest first.
    let first = vectors.known(account, None, 100).unwrap();
    let rest = vectors.known(account, first.last().copied(), 100).unwrap();
    let mut all = ids.clone();
    all.sort_unstable();
    assert_eq!([first, rest].concat(), all);
    // The likest, as the files' own likeness has them, ties by identity.
    let query = along(3, 8);
    let found = vectors.nearest(account, &ask(&query, 3, None)).unwrap();
    let mut expected: Vec<(u64, i32)> = kept.iter().map(|(id, v)| (*id, likeness(&query, v).unwrap())).collect();
    expected.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    expected.truncate(3);
    assert_eq!((found.count, found.hits), (130, expected));
    // Among some messages only; the count alone; another model's question.
    let among: HashSet<u64> = [ids[0], ids[1], 424_242].into_iter().collect();
    let found = vectors.nearest(account, &ask(&query, 10, Some(&among))).unwrap();
    assert_eq!(found.hits.iter().map(|(id, _)| *id).collect::<HashSet<_>>(), [ids[0], ids[1]].into_iter().collect());
    assert_eq!(vectors.nearest(account, &ask(&query, 0, None)).map(|f| (f.count, f.hits.len())), Ok((130, 0)));
    // The count alone with no question at all, as the spam check asks it before a pass has said
    // how many there are: the store takes no empty vector, yet the count is answered.
    assert_eq!(vectors.nearest(account, &ask(&[], 0, None)).map(|f| (f.count, f.hits.len())), Ok((130, 0)));
    let unasked = NearestAsk { model: "another model", ..ask(&[], 0, None) };
    assert_eq!(vectors.nearest(account, &unasked).map(|f| (f.count, f.hits.len())), Ok((0, 0)));
    assert_eq!(vectors.nearest("test:none", &ask(&[], 0, None)).map(|f| (f.count, f.hits.len())), Ok((0, 0)));
    let other = NearestAsk { model: "another model", ..ask(&query, 5, None) };
    assert_eq!(vectors.nearest(account, &other).map(|f| (f.count, f.hits.len())), Ok((0, 0)));
    // Mail gone: its vectors go.
    vectors.drop_ids(account, &ids[..30]).unwrap();
    assert_eq!(vectors.state(account).map(|s| s.count), Ok(100));
    vectors.settle(account).unwrap();
    // The widest vectors go in as many requests as fit on a line.
    let wide: Vec<(u64, Vec<i8>)> = (0..40u64).map(|n| (n, along(usize::try_from(n).unwrap(), 8192))).collect();
    vectors.add("test:2", MODEL, wide).unwrap();
    assert_eq!(vectors.state("test:2"), Ok(VectorsState { model: MODEL.into(), dims: 8192, count: 40 }));
    // A removed account's go; the other's stay.
    vectors.account_removed("test:2");
    assert_eq!(vectors.state("test:2"), Ok(VectorsState::default()));
    assert_eq!(vectors.state(account).map(|s| s.count), Ok(100));

    // The pool's search reads them through the store too.
    let mut pool = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    pool.set_meanings(Arc::new(events.meanings()));
    let accounts = vec![NearestIn { account: account.into(), among: None }];
    pool.submit(Job::Ai { work: AiWork::MeaningNearest { id: 7, model: MODEL.into(), vector: query.clone(), most: 2, least: i32::MIN, accounts } });
    let until = Instant::now() + Duration::from_secs(60);
    let answer = loop {
        let came = pool.poll().into_iter().find_map(|e| match e {
            Event::Ai { done: AiDone::MeaningNearest { id: 7, hits, counts, error } } => Some((hits, counts, error)),
            _ => None,
        });
        if let Some(answer) = came {
            break answer;
        }
        assert!(Instant::now() < until, "the search never answered");
        std::thread::sleep(Duration::from_millis(20));
    };
    let direct = vectors.nearest(account, &ask(&query, 2, None)).unwrap();
    assert_eq!(answer, (vec![(account.to_string(), direct.hits)], vec![(account.to_string(), 100)], None));
    drop(pool);
    drop(events);
    std::fs::remove_dir_all(root).unwrap();
}

/// An account removed while the store couldn't let its vectors go: they go as the store next
/// opens, those of the accounts kept stay; with accounts that can't be read, or read as none,
/// nothing goes.
#[test]
fn a_removed_accounts_vectors_left_behind_go_as_the_store_opens() {
    let root = made("removed");
    let events = started(&root);
    let vectors = Arc::new(events.meanings());
    for account in ["a1", "a2", "a3"] {
        vectors.add(account, MODEL, vec![(1, along(0, 8))]).unwrap();
    }
    let unreadable = Store::failing();
    unreadable.save_accounts(&[]).unwrap();
    unreadable.fail(Some("accounts.json"), None);
    assert!(forget_removed_accounts(vectors.clone(), &unreadable).is_none());
    // A missing accounts list, or a damaged one (set aside as it's read), reads as no accounts:
    // that isn't taken to mean every account was removed.
    assert!(forget_removed_accounts(vectors.clone(), &Store::memory()).is_none());
    let damaged = root.join("damaged");
    std::fs::create_dir_all(&damaged).unwrap();
    std::fs::write(damaged.join("accounts.json"), "{ not json").unwrap();
    assert!(forget_removed_accounts(vectors.clone(), &Store::open(&damaged).unwrap()).is_none());
    let counts: Vec<u64> = ["a1", "a2", "a3"].iter().map(|a| vectors.state(a).unwrap().count).collect();
    assert_eq!(counts, [1, 1, 1]);
    let store = Store::memory();
    let kept = |id: &str| AccountConfig { id: id.into(), ..AccountConfig::default() };
    store.save_accounts(&[kept("a1"), kept("a3")]).unwrap();
    forget_removed_accounts(vectors.clone(), &store).unwrap().join().unwrap();
    let counts: Vec<u64> = ["a1", "a2", "a3"].iter().map(|a| vectors.state(a).unwrap().count).collect();
    assert_eq!(counts, [1, 0, 1]);
    drop(events);
    std::fs::remove_dir_all(root).unwrap();
}

/// The window drops the store's events as it quits, while the pool still holds search by
/// meaning's handle: that must not keep the store's worker waiting, nor the quit with it.
#[test]
fn the_store_stops_though_the_pool_holds_search_by_meanings_handle() {
    let root = made("quit");
    let events = started(&root);
    let mut pool = Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()));
    let vectors = Arc::new(events.meanings());
    pool.set_meanings(vectors.clone());
    assert_eq!(vectors.state("test:1"), Ok(VectorsState::default()));
    let (dropped, gone) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(events);
        let _ = dropped.send(());
    });
    assert!(gone.recv_timeout(Duration::from_secs(60)).is_ok(), "the store's worker never stopped");
    // Asked after, the store is said to have stopped, at once.
    let asked = Instant::now();
    assert!(matches!(vectors.state("test:1"), Err(VectorsError::Unavailable(_))));
    assert!(matches!(vectors.add("test:1", MODEL, vec![(1, along(0, 8))]), Err(VectorsError::Unavailable(_))));
    assert!(asked.elapsed() < Duration::from_secs(1));
    drop(pool);
    std::fs::remove_dir_all(root).unwrap();
}

/// A store that can't open answers search by meaning that it can't be reached, at once, so the
/// pass ends to be tried again later and a search goes by words alone.
#[test]
fn a_store_that_cant_open_is_unavailable_to_search_by_meaning() {
    let root = std::env::temp_dir().join(format!("mailcraft-agent-meanings-closed-{}", std::process::id()));
    let data = root.join("agent-store");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("PG_VERSION"), "unsupported").unwrap();
    let events = started(&root);
    let vectors: AgentMeanings = events.meanings();
    let asked = Instant::now();
    assert_eq!(vectors.state("test:1"), Err(VectorsError::Unavailable(STORE_UNAVAILABLE.into())));
    let query = along(0, 8);
    assert_eq!(vectors.nearest("test:1", &ask(&query, 5, None)), Err(VectorsError::Unavailable(STORE_UNAVAILABLE.into())));
    assert!(asked.elapsed() < Duration::from_secs(30), "took {:?}", asked.elapsed());
    drop(events);
    std::fs::remove_dir_all(root).unwrap();
}

/// Only the window's own worker reaches the vectors: an agent asking for them by name is refused
/// as any other private method is, before the store is asked.
#[test]
fn an_agent_cant_reach_search_by_meanings_vectors() {
    let root = made("external");
    let events = started(&root);
    events.meanings().add("test:1", MODEL, vec![(1, along(0, 8))]).unwrap();
    let query = super::super::super::meanings::encoded(&along(0, 8));
    for (method, params) in [
        ("local.meaningNearest", json!({"account":"test:1","model":MODEL,"query":query,"most":5,"least":0})),
        ("local.meaningKnown", json!({"account":"test:1","most":5})),
        ("local.meaningForget", json!({"except":[]})),
    ] {
        let (req, answer) = ControlRequest::new(method, params);
        events.request(req);
        assert_eq!(answer.recv_timeout(Duration::from_secs(30)).unwrap(), json!({"ok":false,"error":"Unknown external storage method"}));
    }
    assert_eq!(events.meanings().state("test:1").map(|s| s.count), Ok(1));
    drop(events);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_helpers_answers_are_told_apart() {
    use mailcraft_agent_store::unix_worker::Refused;
    let refused = io::Error::other(Refused("Invalid account".into()));
    assert_eq!(meaning_answer(Err(refused)), Err(VectorsError::Store("Invalid account".into())));
    assert_eq!(meaning_answer(Err(io::ErrorKind::StorageFull.into())), Err(VectorsError::Full));
    assert!(matches!(meaning_answer(Err(io::ErrorKind::ResourceBusy.into())), Err(VectorsError::Unavailable(_))));
    assert_eq!(meaning_answer(Err(io::ErrorKind::PermissionDenied.into())), Err(VectorsError::Store(STORE_REFUSED.into())));
    assert!(matches!(meaning_answer(Err(io::ErrorKind::UnexpectedEof.into())), Err(VectorsError::Unavailable(_))));
    assert_eq!(meaning_answer(Ok(json!({"value":{"count":3}}))), Ok(json!({"count":3})));
}
