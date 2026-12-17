//! The assistant's grep, on demand: what looking for a pattern through every message of the
//! made-up big mailbox costs (its texts as the index keeps them), with no limit and as the tool
//! limits it. An ignored test, run in release:
//!
//! ```text
//! cargo test -p mailcraft-engine --release --lib bench::grep -- --ignored --nocapture
//! ```
//!
//! It prints each grep's time, how many messages it looked through and how many had a line that
//! matched.

use std::time::Instant;

use regex::Regex;

use crate::Session;
use crate::model::dates::Clock;
use crate::sample::big;
use crate::session::SearchScope;
use crate::store::Store;

#[test]
#[ignore = "a measurement: run in release"]
fn grep_every_message() {
    let store = Store::memory();
    big::generate(&store, 1_800_000_000, big::Shape::default()).unwrap();
    big::index(&store, big::ACCOUNT).unwrap();
    let mut s = Session::open(Some(store), Clock::new(1_800_000_000, 0));
    let folders = s.scope_folders(SearchScope::All);
    for (pattern, most) in [(r"qu[o0]kka", usize::MAX), (r"qu[o0]kka", 20), (r"farp\w+t.{0,40}upd", usize::MAX), (r"zzqq\d", usize::MAX)] {
        let re = Regex::new(&format!("(?i){pattern}")).unwrap();
        for run in ["opened", "again"] {
            let t = Instant::now();
            let g = s.grep_aside(&re, "", &folders, 0, most, usize::MAX);
            let took = t.elapsed().as_secs_f64() * 1000.0;
            let most = if most == usize::MAX { "all".to_string() } else { most.to_string() };
            println!("{pattern} (at most {most}, {run}): {took:.0} ms, {} of {} looked through, {} matched", g.looked, g.total, g.found.len());
        }
    }
}
