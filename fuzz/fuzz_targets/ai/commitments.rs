//! What the model for quick decisions answered when asked for the commitments in a message, and
//! whether a later one fulfils one: whatever it says, reading it ends without a panic, and keeps
//! no more than its caps.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_engine::model::loops::{FOUND_A_MESSAGE, WHAT_MOST, found_from, fulfilled_from};

fuzz_target!(|data: &[u8]| {
    let Ok(answer) = std::str::from_utf8(data) else { return };
    let found = found_from(answer);
    assert!(found.len() <= FOUND_A_MESSAGE);
    for f in &found {
        assert!(!f.what.is_empty() && f.what.chars().count() <= WHAT_MOST);
        assert!(f.person.as_ref().is_none_or(|p| !p.is_empty() && p.chars().count() <= 200));
        assert!(f.due.as_ref().is_none_or(|d| d.len() == 10));
    }
    let _ = fulfilled_from(answer);
});
