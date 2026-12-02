//! The assistant's ranked search, on demand: what ranking a few queries' plain words costs over
//! the made-up big mailbox, and a query with no plain words beside them. An ignored test, run in
//! release:
//!
//! ```text
//! cargo test -p mailcraft-engine --release --lib bench::ranked -- --ignored --nocapture
//! ```
//!
//! It prints each query's time, from a session just opened and again, and how many it found.

use std::time::Instant;

use crate::Session;
use crate::model::dates::Clock;
use crate::sample::big;
use crate::session::SearchScope;
use crate::store::Store;

#[test]
#[ignore = "a measurement: run in release"]
fn ranking_plain_words() {
    let store = Store::memory();
    big::generate(&store, 1_800_000_000, big::Shape::default()).unwrap();
    big::index(&store, big::ACCOUNT).unwrap();
    let mut s = Session::open(Some(store), Clock::new(1_800_000_000, 0));
    let folders = s.scope_folders(SearchScope::All);
    for q in ["quokka", "\"quokka\"", "subject:quokka", "quokka update", "thank update farpoint", "received:2026"] {
        for run in ["opened", "again"] {
            let t = Instant::now();
            let found = s.rank_aside(q, &folders, 20);
            let took = t.elapsed().as_secs_f64() * 1000.0;
            println!("{q} ({run}): {took:.0} ms, {} found, ranked {}", found.total, found.ranked);
        }
    }
}
