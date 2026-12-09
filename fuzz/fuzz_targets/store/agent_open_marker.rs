//! The two small files beside the agents' store that MailCraft reads as it opens it: the open
//! marker (which path, computer and folder had the store open) and this computer's id. Whatever
//! they hold, reading them never panics; a marker says the folder was copied only by what it
//! names, and an id is 32 hexadecimal digits the file holds.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::path::Path;

#[path = "../../../crates/agent-store/src/backup/current/said.rs"]
mod said;

const CLUSTER: &str = "/data/MailCraft/agent-store";
const HERE: &str = "0123456789abcdef0123456789abcdef";

fuzz_target!(|data: &[u8]| {
    let cluster = Path::new(CLUSTER);
    let unknown = said::names_another(data, cluster, None, None);
    let known = said::names_another(data, cluster, Some(HERE), Some(42));
    // Knowing this computer and this folder can only find more differences, never fewer.
    assert!(!unknown || known);
    if data.is_empty() {
        assert!(!known);
    }
    if let Ok(text) = std::str::from_utf8(data)
        && let Some(id) = said::computer_id(text)
    {
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(text.trim(), id);
    }
});
