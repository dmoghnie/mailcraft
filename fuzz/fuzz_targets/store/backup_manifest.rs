//! A folder backup's `backup.json`, the name of a folder found among dated backups, and the record
//! of a restore beside a data folder, damaged any way: every file a backup is taken to list stays
//! inside the backup, it reads back the same once written, a name taken for a backup's is
//! exactly the one MailCraft writes, and a restore's record taken names only folders beside the
//! data folder's two under the names a restore gives them.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    assert!(mailcraft_store::location::backups::fuzz_manifest(data), "a backup's list or name read isn't one MailCraft writes");
    assert!(mailcraft_store::location::backups::fuzz_restore_record(data), "a restore's record names a folder it mustn't");
});
