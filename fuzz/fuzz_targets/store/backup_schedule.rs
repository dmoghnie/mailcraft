//! A data folder's backup schedule (`backups.json`), damaged any way: whatever is taken from it
//! is a schedule MailCraft writes (a plain set, a number to keep in range, an absolute folder,
//! a dated backup's name), and reads back the same once written.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    assert!(mailcraft_store::location::backups::fuzz_schedule(data), "a backup schedule read isn't one MailCraft writes");
});
