//! Read the same backup envelope as the native restore without launching PostgreSQL.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../../crates/agent-store/src/backup/format.rs"]
mod format;

fuzz_target!(|data: &[u8]| {
    if let Some((tables, checksum)) = format::decode(data) {
        let envelope = serde_json::json!({"format":"mailcraft-agent-store-v1","tables":tables,"sha256":checksum});
        let bytes = serde_json::to_vec(&envelope).unwrap();
        if bytes.len() <= format::MAX_BYTES {
            assert_eq!(format::decode(&bytes), Some((tables, checksum)));
        }
    }
});
