//! A chat with MailCraft's AI as it's kept on this computer (gap 41), sealed or plain: read with
//! the key, another or none, without a crash; a sealed one is never read as anything but what
//! was sealed, and anything sealed reads back the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_engine::chat_seal::{self, ChatKey};

const NAME: &str = "assistant-c1.json";

fuzz_target!(|data: &[u8]| {
    let (Some(key), Some(other)) = (ChatKey::from_hex(&"ab".repeat(32)), ChatKey::from_hex(&"cd".repeat(32))) else { return };
    for k in [Some(&key), Some(&other), None] {
        let _ = chat_seal::locked(data, k);
        if chat_seal::open(data, NAME, k).is_ok() {
            assert!(!chat_seal::is_sealed(data) || k.is_some(), "a sealed file opened without its key");
        }
    }
    // What follows a header of this key's, so the reader gets as far as the cipher.
    if let Ok(empty) = chat_seal::seal(b"", NAME, &key, [7; chat_seal::NONCE_LEN]) {
        let mut file = empty.get(..chat_seal::HEADER_LEN).unwrap_or_default().to_vec();
        file.extend_from_slice(data);
        let _ = chat_seal::open(&file, NAME, Some(&key));
    }
    let sealed = chat_seal::seal(data, NAME, &key, [1; chat_seal::NONCE_LEN]).ok();
    let back = sealed.as_deref().and_then(|f| chat_seal::open(f, NAME, Some(&key)).ok());
    assert_eq!(back.as_deref(), Some(data), "sealed and read back the same");
});
