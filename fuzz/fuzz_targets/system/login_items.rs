//! What a Mac's `sfltool dumpbtm` prints of the items that start at sign-in, read for whether
//! Login Items allow MailCraft's launch agent. Whatever it holds, reading it never panics, and it
//! says "turned off" only where a record says "disallowed".
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../../apps/mailcraft/src/platform/sign_in/login_items.rs"]
mod login_items;

const PLIST: &str = "/Users/ann/Library/LaunchAgents/io.github.zidan44.MailCraft.plist";

fuzz_target!(|data: &[u8]| {
    let dump = String::from_utf8_lossy(data);
    let said = login_items::allowed(&dump, PLIST);
    if said == Some(false) {
        assert!(dump.contains("disallowed"));
    }
    if said.is_some() {
        assert!(dump.contains("URL") && dump.contains("Disposition"));
    }
});
