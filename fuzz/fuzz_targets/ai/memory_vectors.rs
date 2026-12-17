//! The vectors MailCraft's AI recalls memory by, as they're kept (`memory-vectors.json`, opened):
//! whatever the file says, it's read without a crash, within its caps, every vector one a model
//! could have made and all of one length, and what's read is written and read back the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_engine::memory::{self, FACTS_MOST, is_fact_id};
use mailcraft_model::search::meaning::could_be_quantized;

fuzz_target!(|data: &[u8]| {
    let Some(vectors) = memory::vectors_from_bytes(data) else { return };
    assert!(vectors.by_id.len() <= FACTS_MOST);
    let dims = vectors.by_id.values().next().map(|v| v.parts.len());
    assert!(vectors.by_id.iter().all(|(id, v)| is_fact_id(id) && could_be_quantized(&v.parts) && Some(v.parts.len()) == dims));
    let Ok(bytes) = serde_json::to_vec(&vectors) else { return };
    assert_eq!(memory::vectors_from_bytes(&bytes).as_ref(), Some(&vectors), "written and read back the same");
});
