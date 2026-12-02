//! An account's vectors for search by meaning as their files read back: the meta and its pages,
//! each damaged any way, opened, searched, thinned and added to as the app does. The input is the
//! files one after another, each starting with its eight letters (`MCMEANM1` the meta first, then
//! `MCMEANP1` each page), as `mailcraft_store::search::hostile_meanings` splits them.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_store::search;

fuzz_target!(|data: &[u8]| {
    let store = search::hostile_meanings(data);
    search::exercise_meanings(&store);
});
