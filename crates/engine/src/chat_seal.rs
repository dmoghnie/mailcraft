//! The assistant's chats sealed on this computer (gap 41): each chat's file, and the list of
//! them, encrypted with a key kept in the system keychain ([`ChatKeychain`]), never in a file.
//!
//! A sealed file: a line that names it, a version, the key's id, a nonce, then the chat's JSON
//! encrypted with AES-256-GCM. What's authenticated with it is the header and the file's own
//! name, so one chat's file put in another's place is refused, as is one changed. The key's id
//! (from SHA-256 of the key, not the key) tells a file sealed with another key, a data folder
//! from another computer or a keychain reset, from a damaged one. A plain file (JSON, as chats
//! were kept before) is read as it is.
//!
//! A file read is hostile: its header is checked against what's there, and nothing in it sizes
//! an allocation.

use std::borrow::Cow;

use aes_gcm::aead::consts::U12;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// What a sealed file begins with: never how JSON does.
pub const MAGIC: &[u8] = b"MAILCRAFT-CHAT\n";
const VERSION: u8 = 1;
const KEY_LEN: usize = 32;
const ID_LEN: usize = 8;
pub const NONCE_LEN: usize = 12;
/// How long a sealed file's header is: what [`locked`] needs of its start.
pub const HEADER_LEN: usize = MAGIC.len() + 1 + ID_LEN + NONCE_LEN;
/// What the key's id is made from with it, so it's no other hash of the key.
const ID_CONTEXT: &[u8] = b"MailCraft chats key id\0";

/// Where the chats' key is kept: the system keychain (through the app's `Credentials`). Where
/// there's none (the CLI, the tests, a portable copy, the browser, the phones), none is given to
/// the session, and chats are kept plain.
pub trait ChatKeychain: Send + Sync {
    /// The key kept, as [`ChatKey::to_hex`] wrote it; `None` when there's none.
    fn get(&self) -> Option<String>;
    /// `key` kept, replacing any.
    fn set(&self, key: &str) -> Result<(), String>;
}

/// The key that seals chats, and its id. Its bytes are wiped when it's dropped; its `Debug`
/// shows the id alone.
#[derive(Clone)]
pub struct ChatKey {
    key: Zeroizing<[u8; KEY_LEN]>,
    id: [u8; ID_LEN],
}

impl std::fmt::Debug for ChatKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut id = String::with_capacity(ID_LEN * 2);
        hex_into(&self.id, &mut id);
        f.debug_struct("ChatKey").field("id", &id).finish_non_exhaustive()
    }
}

impl ChatKey {
    pub fn from_bytes(key: Zeroizing<[u8; KEY_LEN]>) -> ChatKey {
        let mut hash = Sha256::new();
        hash.update(ID_CONTEXT);
        hash.update(key.as_slice());
        let digest = hash.finalize();
        let mut id = [0; ID_LEN];
        for (to, from) in id.iter_mut().zip(digest.iter()) {
            *to = *from;
        }
        ChatKey { key, id }
    }

    /// A new key from the system's secure randomness.
    pub fn random() -> Result<ChatKey, String> {
        let mut key = Zeroizing::new([0; KEY_LEN]);
        getrandom::fill(key.as_mut_slice()).map_err(|e| format!("no randomness for the chats' key: {e}"))?;
        Ok(ChatKey::from_bytes(key))
    }

    /// The key as the keychain keeps it: hex, written into the one buffer that's wiped when it's
    /// dropped (never grown, nor built of pieces, which would leave copies of the key unwiped).
    pub fn to_hex(&self) -> Zeroizing<String> {
        let mut text = Zeroizing::new(String::with_capacity(KEY_LEN * 2));
        hex_into(self.key.as_slice(), &mut text);
        text
    }

    /// A key the keychain kept back; `None` for anything but 64 hex digits.
    pub fn from_hex(text: &str) -> Option<ChatKey> {
        let text = text.trim().as_bytes();
        if text.len() != KEY_LEN * 2 {
            return None;
        }
        let mut key = Zeroizing::new([0; KEY_LEN]);
        let (pairs, _) = text.as_chunks::<2>();
        for (to, [high, low]) in key.iter_mut().zip(pairs) {
            let digit = |b: u8| char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok());
            *to = digit(*high)?.checked_mul(16)?.checked_add(digit(*low)?)?;
        }
        Some(ChatKey::from_bytes(key))
    }
}

/// `bytes` as hex, pushed onto `out` a digit at a time: nothing else is allocated.
fn hex_into(bytes: &[u8], out: &mut String) {
    for b in bytes {
        for digit in [b >> 4, b & 0x0f] {
            out.push(char::from_digit(u32::from(digit), 16).unwrap_or('0'));
        }
    }
}

/// Why a chat's file can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// Sealed with a key this computer's keychain hasn't (or with none to read it by).
    #[error("this chat is locked: its key isn't in this computer's keychain")]
    Locked,
    #[error("this chat was kept by a newer MailCraft")]
    Newer,
    /// Cut short, changed, or another chat's file in its place.
    #[error("this chat's file is damaged ({0})")]
    Damaged(&'static str),
}

/// Whether a file (or its start) is sealed: plain ones are JSON.
pub fn is_sealed(start: &[u8]) -> bool {
    start.starts_with(MAGIC)
}

/// Whether a sealed file, by its start ([`HEADER_LEN`] bytes), can't be opened with `key`: sealed
/// with another key or none here, or by a newer MailCraft. A plain one never is; one too short
/// to say is damaged, not locked.
pub fn locked(start: &[u8], key: Option<&ChatKey>) -> bool {
    match header(start) {
        Ok((_, id, _)) => key.is_none_or(|k| k.id != id),
        Err(e) => e == Error::Newer,
    }
}

/// A sealed file's header: its bytes, the key's id and the nonce.
fn header(file: &[u8]) -> Result<(&[u8], [u8; ID_LEN], [u8; NONCE_LEN]), Error> {
    let rest = file.strip_prefix(MAGIC).ok_or(Error::Damaged("it isn't a chat"))?;
    match rest.first() {
        Some(&VERSION) => {}
        Some(v) if *v > VERSION => return Err(Error::Newer),
        _ => return Err(Error::Damaged("its version")),
    }
    let id = rest.get(1..=ID_LEN).and_then(|b| <[u8; ID_LEN]>::try_from(b).ok()).ok_or(Error::Damaged("it's cut short"))?;
    let nonce =
        rest.get(1 + ID_LEN..1 + ID_LEN + NONCE_LEN).and_then(|b| <[u8; NONCE_LEN]>::try_from(b).ok()).ok_or(Error::Damaged("it's cut short"))?;
    let head = file.get(..HEADER_LEN).ok_or(Error::Damaged("it's cut short"))?;
    Ok((head, id, nonce))
}

/// What's authenticated with the chat: its file's header and name.
fn associated(head: &[u8], name: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(head.len().saturating_add(name.len()));
    aad.extend_from_slice(head);
    aad.extend_from_slice(name.as_bytes());
    aad
}

fn cipher(key: &ChatKey) -> Result<Aes256Gcm, Error> {
    Aes256Gcm::new_from_slice(key.key.as_slice()).map_err(|_| Error::Damaged("its key"))
}

/// `plain` sealed as file `name` with `key`; `nonce` is 12 bytes from the system's secure
/// randomness, never used before with this key.
pub fn seal(plain: &[u8], name: &str, key: &ChatKey, nonce: [u8; NONCE_LEN]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(HEADER_LEN.saturating_add(plain.len()).saturating_add(16));
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&key.id);
    out.extend_from_slice(&nonce);
    let aad = associated(&out, name);
    let sealed =
        cipher(key)?.encrypt(&Nonce::<U12>::from(nonce), Payload { msg: plain, aad: &aad }).map_err(|_| Error::Damaged("it couldn't be sealed"))?;
    out.extend(sealed);
    Ok(out)
}

/// `plain` sealed as [`seal`] seals it, with a fresh nonce from the system's randomness.
pub fn seal_fresh(plain: &[u8], name: &str, key: &ChatKey) -> Result<Vec<u8>, String> {
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|e| format!("no randomness to seal a chat: {e}"))?;
    seal(plain, name, key, nonce).map_err(|e| e.to_string())
}

/// File `name`'s chat as JSON: a plain one as it is, a sealed one opened with `key`.
pub fn open<'a>(file: &'a [u8], name: &str, key: Option<&ChatKey>) -> Result<Cow<'a, [u8]>, Error> {
    if !is_sealed(file) {
        return Ok(Cow::Borrowed(file));
    }
    let (head, id, nonce) = header(file)?;
    let key = key.filter(|k| k.id == id).ok_or(Error::Locked)?;
    let sealed = file.get(HEADER_LEN..).ok_or(Error::Damaged("it's cut short"))?;
    let aad = associated(head, name);
    let plain = cipher(key)?
        .decrypt(&Nonce::<U12>::from(nonce), Payload { msg: sealed, aad: &aad })
        .map_err(|_| Error::Damaged("it was changed, or is another chat's"))?;
    Ok(Cow::Owned(plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> ChatKey {
        ChatKey::from_bytes(Zeroizing::new([n; KEY_LEN]))
    }

    const NAME: &str = "assistant-c1.json";
    const CHAT: &[u8] = br#"{"id":"c1","title":"Quarterly figures"}"#;

    /// Sealed, a chat reads back with its key and name; the file holds none of it, and a plain
    /// one reads as it is.
    #[test]
    fn a_sealed_chat_reads_back_and_holds_nothing_plain() {
        let k = key(7);
        let file = seal(CHAT, NAME, &k, [3; NONCE_LEN]).unwrap();
        assert!(is_sealed(&file) && !is_sealed(CHAT));
        assert!(!file.windows(9).any(|w| w == b"Quarterly"), "nothing of the chat in the file");
        assert_eq!(open(&file, NAME, Some(&k)).unwrap().as_ref(), CHAT);
        assert_eq!(open(CHAT, NAME, None).unwrap().as_ref(), CHAT, "a plain one as it is");
        assert!(!locked(&file[..HEADER_LEN], Some(&k)));
        let fresh = seal_fresh(CHAT, NAME, &k).unwrap();
        assert_ne!(fresh, seal_fresh(CHAT, NAME, &k).unwrap(), "a fresh nonce each time");
        assert_eq!(open(&fresh, NAME, Some(&k)).unwrap().as_ref(), CHAT);
    }

    /// Changed anywhere, cut short, or put in another chat's place, a sealed file is refused as
    /// damaged; with another key or none, it's locked.
    #[test]
    fn a_changed_moved_or_foreign_chat_is_refused() {
        let k = key(7);
        let file = seal(CHAT, NAME, &k, [3; NONCE_LEN]).unwrap();
        for at in MAGIC.len()..file.len() {
            let mut changed = file.clone();
            changed[at] ^= 0x20;
            assert!(open(&changed, NAME, Some(&k)).is_err(), "changed at {at}");
        }
        for len in 0..file.len() {
            assert!(open(&file[..len], NAME, Some(&k)).is_err() || !is_sealed(&file[..len]), "cut at {len}");
        }
        assert_eq!(open(&file, "assistant-c2.json", Some(&k)).unwrap_err(), Error::Damaged("it was changed, or is another chat's"));
        assert_eq!(open(&file, NAME, Some(&key(8))).unwrap_err(), Error::Locked);
        assert_eq!(open(&file, NAME, None).unwrap_err(), Error::Locked);
        assert!(locked(&file, Some(&key(8))) && locked(&file, None));
        let mut newer = file.clone();
        newer[MAGIC.len()] = VERSION + 1;
        assert_eq!(open(&newer, NAME, Some(&k)).unwrap_err(), Error::Newer);
        assert!(locked(&newer, Some(&k)));
    }

    /// The keychain keeps the key as hex, read back the same; anything else isn't a key, and its
    /// `Debug` shows only the id.
    #[test]
    fn the_key_is_kept_as_hex_and_never_shown() {
        let k = key(0xab);
        let text = k.to_hex();
        assert_eq!((text.len(), text.capacity()), (64, 64), "written into a buffer of its size");
        assert_eq!(&text[..4], "abab");
        let back = ChatKey::from_hex(&text).unwrap();
        assert_eq!((back.id, back.key.as_slice()), (k.id, k.key.as_slice()));
        for bad in ["", "abc", &"g".repeat(64), &"a".repeat(63), &"é".repeat(32)] {
            assert!(ChatKey::from_hex(bad).is_none(), "{bad}");
        }
        assert!(!format!("{k:?}").contains(&text[..16]));
        let r = ChatKey::random().unwrap();
        assert_ne!(r.id, ChatKey::random().unwrap().id);
    }
}
