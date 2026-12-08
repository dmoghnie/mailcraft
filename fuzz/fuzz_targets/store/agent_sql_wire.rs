//! What the agents' SQL client reads from the store's own PostgreSQL server: a row description's
//! column names, a data row's values and an error's fields. A short or lying message is an
//! error, never a panic or an allocation the message didn't pay for.
#![no_main]

use libfuzzer_sys::fuzz_target;

#[allow(dead_code)]
#[path = "../../../crates/agent-store/src/scratch/tables/wire.rs"]
mod wire;

fuzz_target!(|data: &[u8]| {
    if let Ok(names) = wire::columns(data) {
        assert!(names.len() <= i16::MAX as usize);
    }
    if let Ok(row) = wire::values(data) {
        assert!(row.len() <= i16::MAX as usize);
        let bytes: usize = row.iter().flatten().map(String::len).sum();
        assert!(bytes <= data.len().saturating_mul(3));
    }
    let _ = wire::server_error(data);
});
