//! A folder backup's `backup.json`, and the name of a folder found among dated backups, damaged
//! any way: every file it's taken to list stays inside the backup, it reads back the same once
//! written, and a name taken for a backup's is exactly the one MailCraft writes.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    assert!(mailcraft_store::location::backups::fuzz_manifest(data), "a backup's list or name read isn't one MailCraft writes");
});
