//! Search by meaning's vectors: kept across a reopen in each layout, found likest first, another
//! model's starting anew, the dead let go, and a damaged file set aside.

use super::*;

/// A vector pointing mostly along part `at` of `dims`.
fn toward(at: usize, dims: usize) -> Vec<i8> {
    (0..dims).map(|i| if i == at { 120 } else { 10 }).collect()
}

#[test]
fn vectors_are_kept_found_likest_first_and_made_again_for_another_model() {
    for (kind, dir, store) in layouts("meaning") {
        let mut m = Meanings::open(&store, "a1").unwrap();
        assert!(m.is_empty() && m.model().is_empty(), "{kind}");
        // Past a page, so the next add changes two pages and the meta.
        let many: Vec<(u64, Vec<i8>)> = (0..MEANING_PAGE_VECTORS as u64 + 3).map(|id| (id, toward(1, 4))).collect();
        m.add(&store, "a1", "ollama nomic", many).unwrap();
        m.add(&store, "a1", "ollama nomic", vec![(9000, toward(0, 4)), (9001, toward(2, 4)), (9002, vec![1, 2]), (1, toward(3, 4))]).unwrap();
        assert_eq!(m.len(), MEANING_PAGE_VECTORS + 5, "{kind}: one of another length and one known passed over");
        let store = reopen(kind, &dir, store);
        let m = Meanings::open(&store, "a1").unwrap();
        assert_eq!((m.len(), m.model()), (MEANING_PAGE_VECTORS + 5, "ollama nomic"), "{kind}");
        assert!(m.has(9001) && !m.has(9002), "{kind}");
        let found = m.nearest(&toward(0, 4), 3, i32::MIN);
        assert_eq!(found.first().map(|f| f.0), Some(9000), "{kind}: {found:?}");
        assert_eq!(found.len(), 3);
        assert!(found.windows(2).all(|w| w[0].1 >= w[1].1), "likest first");
        assert!(m.nearest(&[1, 2, 3], 3, i32::MIN).is_empty(), "another model's query");
        let least = found.first().map_or(0, |f| f.1);
        assert_eq!(m.nearest(&toward(0, 4), 3, least).len(), 1, "{kind}: the least likeness kept");
        // Another model: the old vectors go.
        let mut m = m;
        m.add(&store, "a1", "openai small", vec![(5, toward(0, 3))]).unwrap();
        let store = reopen(kind, &dir, store);
        let m = Meanings::open(&store, "a1").unwrap();
        assert_eq!((m.len(), m.model(), m.has(9000)), (1, "openai small", false), "{kind}");
    }
}

#[test]
fn the_dead_go_once_a_quarter_are_and_a_damaged_file_is_set_aside() {
    for (kind, dir, store) in layouts("meaning-dead") {
        let mut m = Meanings::open(&store, "a1").unwrap();
        m.add(&store, "a1", "m", (0..8).map(|id| (id, toward(id as usize % 4, 4))).collect()).unwrap();
        let live: HashSet<u64> = (0..7).collect();
        assert_eq!(m.keep_only(&store, "a1", &live).unwrap(), 0, "{kind}: one in eight dead is kept");
        let live: HashSet<u64> = (0..5).collect();
        assert_eq!(m.keep_only(&store, "a1", &live).unwrap(), 3, "{kind}");
        let store = reopen(kind, &dir, store);
        let m = Meanings::open(&store, "a1").unwrap();
        assert_eq!((m.len(), m.has(4), m.has(5), m.model()), (5, true, false, "m"), "{kind}");
        // A page cut short: the vectors start anew, nothing fails.
        let page = store.account_dir("a1").join("meaning").join("v1").join("p0.bin");
        let bytes = store.files.read(&page).unwrap();
        store.files.write(&page, bytes.get(..bytes.len() - 1).unwrap()).unwrap();
        let m = Meanings::open(&store, "a1").unwrap();
        assert!(m.is_empty(), "{kind}");
        assert!(Meanings::open(&store, "a1").unwrap().is_empty(), "{kind}: set aside, not read again");
    }
}

#[test]
fn a_message_is_known_by_its_message_id_and_size_wherever_it_is() {
    let at = |folder: &str, uid| MessageKey { account: "a1".into(), folder: folder.into(), validity: 7, uid };
    assert_eq!(meaning_identity(&at("INBOX", 1), "<x@y>", 10), meaning_identity(&at("Archive", 9), " <x@y> ", 10), "moved");
    assert_ne!(meaning_identity(&at("INBOX", 1), "<x@y>", 10), meaning_identity(&at("INBOX", 1), "<x@y>", 11));
    assert_ne!(meaning_identity(&at("INBOX", 1), "", 10), meaning_identity(&at("INBOX", 2), "", 10), "none: by where it is");
}

/// The fuzz target's way in, over its seed cut short at every byte and with a byte changed
/// throughout: read, searched, thinned and added to without a panic.
#[test]
fn damaged_vectors_never_panic() {
    let seed = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/seeds/search_meaning/two_pages")).unwrap();
    let store = hostile_meanings(&seed);
    assert_eq!(Meanings::open(&store, "a1").unwrap().len(), 5, "the seed reads whole");
    for end in 0..seed.len() {
        exercise_meanings(&hostile_meanings(&seed[..end]));
    }
    for at in 0..seed.len() {
        let mut changed = seed.clone();
        changed[at] ^= 0xa5;
        exercise_meanings(&hostile_meanings(&changed));
    }
}
