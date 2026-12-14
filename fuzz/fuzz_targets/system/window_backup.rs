//! What MailCraft's window answers `mailcraft-cli backup` over its socket, and the backup a
//! request asks for, damaged any way: never a panic, an answer's texts and lists within their
//! caps and read back the same written again, and an ask only for a folder with a full path.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    assert!(mailcraft_net::instance::backup::fuzz_answer(data), "an answer or an ask past its caps");
});
