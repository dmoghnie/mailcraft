//! A chat with MailCraft's AI as it's kept on this computer (gap 41), sealed or plain: read with
//! the key, another or none, without a crash; a sealed one is never read as anything but what
//! was sealed, and anything sealed reads back the same. Read as a chat, its files (what its model
//! made) are never more than a chat may hold.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_engine::chat_seal::{self, ChatKey};
use mailcraft_engine::{CHAT_FILES_BYTES_MOST, CHAT_FILES_MOST, Chat};

const NAME: &str = "assistant-c1.json";

/// `plain` read as a chat, as MailCraft reads one kept: within its caps when it reads.
fn as_chat(plain: &[u8]) {
    if let Ok(chat) = serde_json::from_slice::<Chat>(plain) {
        assert!(chat.files.len() <= CHAT_FILES_MOST, "at most {CHAT_FILES_MOST} files");
        assert!(chat.files.iter().map(|f| f.data.len()).sum::<usize>() <= CHAT_FILES_BYTES_MOST, "within the bytes a chat's files may take");
        assert!(chat.files.iter().all(|f| !f.id.is_empty() && !f.data.is_empty()), "each file has an id and bytes");
    }
}

fuzz_target!(|data: &[u8]| {
    as_chat(data);
    let (Some(key), Some(other)) = (ChatKey::from_hex(&"ab".repeat(32)), ChatKey::from_hex(&"cd".repeat(32))) else { return };
    for k in [Some(&key), Some(&other), None] {
        let _ = chat_seal::locked(data, k);
        if let Ok(plain) = chat_seal::open(data, NAME, k) {
            assert!(!chat_seal::is_sealed(data) || k.is_some(), "a sealed file opened without its key");
            as_chat(&plain);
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
