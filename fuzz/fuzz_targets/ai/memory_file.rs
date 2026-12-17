//! What MailCraft's AI remembers, as it's kept (`memory.json`, opened): whatever the file says,
//! it's read without a crash, within its caps, and what's read is written and read back the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_engine::memory::{self, FACTS_MOST, is_fact_id};

fuzz_target!(|data: &[u8]| {
    let Some(book) = memory::book_from_bytes(data) else { return };
    assert!(book.facts.len() <= FACTS_MOST);
    assert!(book.facts.iter().all(|(id, f)| is_fact_id(id) && f.id == *id && f.text.chars().count() <= memory::TEXT_MOST));
    assert!(book.changes.len() <= memory::CHANGES_MOST);
    let Ok(bytes) = serde_json::to_vec(&book) else { return };
    let back = memory::book_from_bytes(&bytes);
    assert!(back.as_ref().is_some_and(|b| b.facts == book.facts && b.changes == book.changes), "written and read back the same");
});
