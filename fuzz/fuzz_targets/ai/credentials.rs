//! What's said to MailCraft's AI, or a kept script's code (a plugin's too), looked through for
//! what looks like a key or a password, and each one found replaced by `secret("name")` as the
//! person would have it: without a panic, whatever the text.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let _ = mailcraft_engine::credentials_against(text);
});
