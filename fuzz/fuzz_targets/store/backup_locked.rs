//! A file of a backup locked with a password, damaged any way: read, it ends in an error or in
//! what was sealed (never a panic, however its chunks are cut); sealed, it reads back the same,
//! and cut short, changed, made longer or read as another file of the backup, it's refused.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    assert!(mailcraft_store::location::backups::fuzz_locked(data), "a locked file read back other than it was sealed");
});
