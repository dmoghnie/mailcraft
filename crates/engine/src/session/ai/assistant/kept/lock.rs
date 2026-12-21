//! The chats' files sealed with a key from the system keychain (gap 41, `chat_seal.rs`): read
//! whether sealed or plain, written sealed when the session has a keychain, plain when it has
//! none. The key is asked of the keychain once a run, when a sealed file is first read or a chat
//! first written, and made the first time one is written and the keychain has none.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{CHAT_DOC, HEADS_DOC};
use crate::Session;
use crate::chat_seal::{self, ChatKey, ChatKeychain};
use mailcraft_store::{Store, StoreError};

/// Where the session's key for chats stands.
#[derive(Default)]
pub(in crate::session::ai::assistant) struct Lock {
    /// The keychain the key is kept in: none, chats are kept plain.
    keychain: Option<Arc<dyn ChatKeychain>>,
    key: Key,
}

#[derive(Default)]
enum Key {
    /// The keychain isn't asked yet.
    #[default]
    NotAsked,
    /// It has none: one is made when a chat is first written.
    Missing,
    Have(ChatKey),
    /// It wouldn't keep one made this run: chats are written plain till MailCraft starts again.
    Unkept,
}

/// A chat's file read: what it holds, or that it's locked.
pub(in crate::session::ai) enum Kept<T> {
    Read(T),
    /// Sealed with a key this keychain hasn't (or kept by a newer MailCraft): left as it is.
    Locked,
}

/// The standing instructions' file (`settings/instructions.rs`), sealed as the chats are.
pub(in crate::session::ai) const INSTRUCTIONS_DOC: &str = "ai-instructions.json";

/// What MailCraft's AI remembers (`memory/kept.rs`), sealed as the chats are.
pub(in crate::session::ai) const MEMORY_DOC: &str = "memory.json";

/// The vectors memory is recalled by (`memory/vectors.rs`), sealed as the chats are.
pub(in crate::session::ai) const MEMORY_VECTORS_DOC: &str = "memory-vectors.json";

/// The chat files kept (their names), the list's, the standing instructions', the open loops',
/// the commitments', memory's, its vectors' and the agents'.
fn chat_files(store: &Store) -> Vec<String> {
    let others = [
        HEADS_DOC,
        INSTRUCTIONS_DOC,
        mailcraft_model::loops::LOOPS_DOC,
        mailcraft_model::loops::COMMITMENTS_DOC,
        MEMORY_DOC,
        MEMORY_VECTORS_DOC,
        crate::blueprints::AGENTS_DOC,
    ]
    .map(String::from);
    store.doc_names(CHAT_DOC).into_iter().filter(|n| n.ends_with(".json")).chain(others).collect()
}

/// `value` kept as file `name`: sealed with `key`, or plain without one (or when it couldn't be
/// sealed, which the log says: a chat isn't lost for it).
pub(in crate::session::ai) fn write<T: Serialize + ?Sized>(store: &Store, name: &str, value: &T, key: Option<&ChatKey>) -> Result<(), StoreError> {
    let plain = serde_json::to_vec(value).map_err(|source| StoreError::Json { path: name.to_string(), source })?;
    let bytes = match key.map(|k| chat_seal::seal_fresh(&plain, name, k)) {
        Some(Ok(sealed)) => sealed,
        Some(Err(e)) => {
            log::warn!("a chat with MailCraft's AI is kept unencrypted: {e}");
            plain
        }
        None => plain,
    };
    store.save_doc_bytes_later(name, bytes)
}

impl Session {
    /// Chats kept from now on sealed with a key in `keychain`, the system's: the app's, where
    /// `Credentials` is the keychain. Those kept plain before are sealed now, each replaced
    /// whole as every write here is, so closing halfway leaves each one plain or sealed, both
    /// read.
    pub fn lock_chats_with(&mut self, keychain: Arc<dyn ChatKeychain>) {
        self.ai.assistant.lock = Lock { keychain: Some(keychain), key: Key::NotAsked };
        self.seal_plain_chats();
    }

    /// How many chats are locked: sealed with a key this keychain hasn't (a data folder from
    /// another computer, a keychain reset).
    pub fn locked_chats(&mut self) -> usize {
        self.locked_ids().len()
    }

    /// The chats whose files are locked, read by their first bytes alone.
    pub(super) fn locked_ids(&mut self) -> Vec<String> {
        let Some(store) = self.store.clone() else { return Vec::new() };
        let sealed: Vec<(String, Vec<u8>)> = super::kept_ids(&store)
            .into_iter()
            .filter_map(|id| {
                let start = store.doc_start(&super::chat_doc(&id), chat_seal::HEADER_LEN).ok().flatten()?;
                chat_seal::is_sealed(&start).then_some((id, start))
            })
            .collect();
        if sealed.is_empty() {
            return Vec::new();
        }
        let key = self.chat_key_to_read();
        sealed.into_iter().filter(|(_, start)| chat_seal::locked(start, key.as_ref())).map(|(id, _)| id).collect()
    }

    /// Each chat file kept plain, sealed, if there's a key to seal it with.
    fn seal_plain_chats(&mut self) {
        let Some(store) = self.store.clone() else { return };
        for name in chat_files(&store) {
            match store.doc_start(&name, chat_seal::MAGIC.len()) {
                Ok(Some(start)) if !chat_seal::is_sealed(&start) => {}
                Ok(_) => continue,
                Err(e) => {
                    log::warn!("a chat with MailCraft's AI couldn't be read to encrypt it: {e}");
                    continue;
                }
            }
            let Some(key) = self.chat_key_to_write() else { return };
            let sealed = match store.load_doc_bytes(&name) {
                Ok(Some(plain)) => chat_seal::seal_fresh(&plain, &name, &key),
                Ok(None) => continue,
                Err(e) => Err(e.to_string()),
            };
            let kept = sealed.and_then(|bytes| store.save_doc_bytes_later(&name, bytes).map_err(|e| e.to_string()));
            if let Err(e) = kept {
                log::warn!("a chat with MailCraft's AI couldn't be encrypted: {e}");
            }
        }
    }

    /// File `name` (a chat's, or the list's) read and opened: empty when there's none, and when
    /// it's damaged (set aside as `.bad`, as damaged files are); locked when its key isn't here.
    pub(in crate::session::ai) fn chat_file<T: DeserializeOwned + Default>(&mut self, name: &str) -> Result<Kept<T>, StoreError> {
        let Some(store) = self.store.clone() else { return Ok(Kept::Read(T::default())) };
        let Some(bytes) = store.load_doc_bytes(name)? else { return Ok(Kept::Read(T::default())) };
        // The keychain is asked only for a sealed file: never where chats are plain.
        let key = if chat_seal::is_sealed(&bytes) { self.chat_key_to_read() } else { None };
        let damaged = match chat_seal::open(&bytes, name, key.as_ref()) {
            Ok(plain) => match serde_json::from_slice(&plain) {
                Ok(value) => return Ok(Kept::Read(value)),
                Err(e) => e.to_string(),
            },
            Err(chat_seal::Error::Locked | chat_seal::Error::Newer) => return Ok(Kept::Locked),
            Err(e) => e.to_string(),
        };
        log::warn!("{name}: unreadable, set aside: {damaged}");
        store.set_doc_aside(name)?;
        Ok(Kept::Read(T::default()))
    }

    /// Document `name`, sealed as the chats are (open loops', `crate::loops`), read: empty when
    /// there's none or it's damaged (set aside), `None` while it's locked.
    pub(crate) fn sealed_doc<T: DeserializeOwned + Default>(&mut self, name: &str) -> Result<Option<T>, StoreError> {
        Ok(match self.chat_file(name)? {
            Kept::Read(value) => Some(value),
            Kept::Locked => None,
        })
    }

    /// `value` kept as document `name`, sealed as the chats are where the session has the
    /// keychain, plain where it hasn't.
    pub(crate) fn keep_sealed_doc<T: Serialize + ?Sized>(&mut self, name: &str, value: &T) -> Result<(), StoreError> {
        let Some(store) = self.store.clone() else { return Ok(()) };
        let key = self.chat_key_to_write();
        write(&store, name, value, key.as_ref())
    }

    /// The key to read a sealed file with, asked of the keychain the first time.
    fn chat_key_to_read(&mut self) -> Option<ChatKey> {
        let lock = &mut self.ai.assistant.lock;
        if matches!(lock.key, Key::NotAsked) {
            let kept = lock.keychain.as_ref().and_then(|k| k.get()).map(zeroize::Zeroizing::new);
            lock.key = match kept.as_deref().map(|text| ChatKey::from_hex(text)) {
                Some(Some(key)) => Key::Have(key),
                Some(None) => {
                    log::warn!("the keychain's key for chats with MailCraft's AI isn't one: a new one is made when a chat is kept");
                    Key::Missing
                }
                None => Key::Missing,
            };
        }
        match &lock.key {
            Key::Have(key) => Some(key.clone()),
            _ => None,
        }
    }

    /// The key to seal a file with: the keychain's, or one made now and kept there. `None`
    /// where there's no keychain, or it wouldn't keep the one made: chats are written plain.
    pub(in crate::session::ai) fn chat_key_to_write(&mut self) -> Option<ChatKey> {
        self.ai.assistant.lock.keychain.as_ref()?;
        if let Some(key) = self.chat_key_to_read() {
            return Some(key);
        }
        let lock = &mut self.ai.assistant.lock;
        if !matches!(lock.key, Key::Missing) {
            return None;
        }
        let keychain = lock.keychain.clone()?;
        // Asked again first: a key made over one the keychain only failed to give a moment ago
        // would lock every chat sealed with it for good.
        let made = match keychain.get().map(zeroize::Zeroizing::new).as_deref().map(String::as_str).and_then(ChatKey::from_hex) {
            Some(kept) => Ok(kept),
            None => ChatKey::random().and_then(|key| keychain.set(&key.to_hex()).map(|()| key)),
        };
        match made {
            Ok(key) => {
                lock.key = Key::Have(key.clone());
                Some(key)
            }
            Err(e) => {
                log::warn!("chats with MailCraft's AI are kept unencrypted until MailCraft starts again: the keychain didn't keep their key: {e}");
                lock.key = Key::Unkept;
                None
            }
        }
    }
}
