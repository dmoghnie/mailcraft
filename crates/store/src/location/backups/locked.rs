//! A backup locked with a password the person chose (gap 20): nothing in it can be read without
//! the password, not even the names of the files it holds.
//!
//! Its `backup.json` says only what keeping the newest few needs (`retention.rs`: the set it's
//! of, when it was made, whether on a schedule), the format, MailCraft's version, and how its key
//! is made from the password: Argon2id ([RFC 9106]) with the costs and the salt it names, and a
//! check that tells a wrong password from a damaged backup. Every file goes under `locked/`,
//! named by its place in the list of files (`locked/0`, `locked/1`, …), sealed in chunks
//! ([`Sealer`], `locked/stream.rs`); the list itself, with each file's path and size, is
//! `locked/list`, sealed the same way. Every chunk is bound to `backup.json` as it was written,
//! byte for byte, and to the file it's in (the list, or its place): a changed `backup.json`, a
//! file put in another's place, a chunk changed, moved, cut off or added, and the restore is
//! refused.
//!
//! The key is new for each backup (a new salt), wiped from memory as it's dropped, and never
//! written anywhere; so is the password ([`Password`]). Restoring one asks for its password
//! (`check_backup`): a wrong one is said to be wrong, before anything is written.
//!
//! [RFC 9106]: https://www.rfc-editor.org/rfc/rfc9106

use aes_gcm::aead::KeyInit;
use aes_gcm::aead::consts::U12;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::manifest::Marks;
use super::*;

mod stream;

pub(super) use stream::{CHUNK, Opener, Sealer, sealed_len};

/// What a locked backup's `backup.json` says it is.
pub(super) const LOCKED_FORMAT: &str = "mailcraft-folder-backup-locked-v1";
/// Where a locked backup keeps its files, and what its sealed list of them is called there.
pub(super) const LOCKED: &str = "locked";
pub(super) const LIST: &str = "list";
/// The key's length (AES-256), the salt's, and the check's (a GCM tag).
const KEY: usize = 32;
const SALT: usize = 16;
const CHECK: usize = 16;
/// What the check is made of: nothing, bound to this, under a nonce no chunk ever has (a chunk's
/// last byte is 0 or 1).
const CHECK_AAD: &[u8] = b"mailcraft backup key check";
const CHECK_NONCE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];

/// A backup's password: wiped from memory as it's dropped, and never shown (its `Debug` says
/// only whether there's one).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Password(Zeroizing<String>);

impl Password {
    pub fn new(text: impl Into<String>) -> Password {
        Password(Zeroizing::new(text.into()))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The password itself, to hand on to the keychain.
    pub fn text(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.is_empty() { "Password(<empty>)" } else { "Password(<redacted>)" })
    }
}

/// What Argon2id spends making a key: memory (KiB), passes over it, and lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cost {
    pub(super) memory: u32,
    pub(super) passes: u32,
    pub(super) lanes: u32,
}

/// A new backup's: RFC 9106's second choice for memory and passes (64 MiB, 3), in one lane, as
/// the argon2 crate works through lanes one after another; a fraction of a second on a desktop.
/// The tests' are light.
const COST: Cost = if cfg!(test) { Cost { memory: 64, passes: 1, lanes: 1 } } else { Cost { memory: 64 << 10, passes: 3, lanes: 1 } };
/// The most a backup's `backup.json` may ask for: one asking for more memory than a computer
/// has would stop MailCraft, and one asking for many passes would hold a restore for hours.
const COST_MAX: Cost = Cost { memory: 256 << 10, passes: 16, lanes: 8 };

/// How a locked backup's key is made, and the check that tells it's the right one, as its
/// `backup.json` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LockParams {
    pub(super) cost: Cost,
    pub(super) salt: Vec<u8>,
    pub(super) check: [u8; CHECK],
}

impl LockParams {
    /// The `lock` of a locked backup's `backup.json`, checked: none when it isn't one MailCraft
    /// writes, or asks for more than [`COST_MAX`].
    pub(super) fn parse(lock: &Value) -> Option<LockParams> {
        if lock["kdf"] != "argon2id" {
            return None;
        }
        let number = |field: &str, max: u32| lock[field].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| (1..=max).contains(n));
        let cost =
            Cost { memory: number("memory", COST_MAX.memory)?, passes: number("passes", COST_MAX.passes)?, lanes: number("lanes", COST_MAX.lanes)? };
        argon2::Params::new(cost.memory, cost.passes, cost.lanes, Some(KEY)).ok()?;
        let salt = unhex(lock["salt"].as_str()?).filter(|s| (SALT..=64).contains(&s.len()))?;
        let check = unhex(lock["check"].as_str()?)?.try_into().ok()?;
        Some(LockParams { cost, salt, check })
    }

    fn json(&self) -> Value {
        json!({
            "kdf": "argon2id",
            "memory": self.cost.memory,
            "passes": self.cost.passes,
            "lanes": self.cost.lanes,
            "salt": hex(&self.salt),
            "check": hex(&self.check),
        })
    }
}

/// What a sealed file of a locked backup is: its list of files, or the file at a place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sealed {
    List,
    File(u64),
}

/// A locked backup's key, and its `backup.json` as written, which every chunk is bound to.
pub(super) struct Lock {
    cipher: Aes256Gcm,
    header: Vec<u8>,
}

impl Lock {
    /// A new lock for a backup made at `made` (seconds since 1970), of the dated set `marks`
    /// says when it's one: a new salt, the key made from `password`, and the `backup.json` that
    /// says how.
    pub(super) fn new(password: &Password, made: u64, marks: Option<Marks<'_>>) -> Result<Lock, BackupFailure> {
        if password.is_empty() {
            return Err(BackupFailure::NoPassword);
        }
        let mut salt = vec![0u8; SALT];
        getrandom::fill(&mut salt).map_err(|e| BackupFailure::Io { path: PathBuf::from("random"), error: std::io::Error::other(e.to_string()) })?;
        let cipher = derive(password, &salt, COST)?;
        let check = check_of(&cipher)?;
        let params = LockParams { cost: COST, salt, check };
        let mut header = json!({"format": LOCKED_FORMAT, "made": made, "version": env!("CARGO_PKG_VERSION"), "lock": params.json()});
        if let (Some(fields), Some(marks)) = (header.as_object_mut(), marks) {
            fields.insert("set".into(), marks.set.into());
            fields.insert("scheduled".into(), marks.scheduled.into());
        }
        Ok(Lock { cipher, header: header.to_string().into_bytes() })
    }

    /// The lock of the backup whose `backup.json` is `header`, saying `params`, opened with
    /// `password`: [`BackupFailure::WrongPassword`] when it isn't the one it was locked with.
    pub(super) fn open(header: &[u8], params: &LockParams, password: &Password) -> Result<Lock, BackupFailure> {
        if password.is_empty() {
            return Err(BackupFailure::Locked);
        }
        let cipher = derive(password, &params.salt, params.cost)?;
        let nonce = Nonce::<U12>::from(CHECK_NONCE);
        cipher.decrypt(&nonce, Payload { msg: &params.check, aad: CHECK_AAD }).map_err(|_| BackupFailure::WrongPassword)?;
        Ok(Lock { cipher, header: header.to_vec() })
    }

    /// A lock with `key`, bound to `header`, for the fuzz target and the tests: no password.
    pub(super) fn with_key(key: &[u8; KEY], header: &[u8]) -> Result<Lock, BackupFailure> {
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| BackupFailure::NoPassword)?;
        Ok(Lock { cipher, header: header.to_vec() })
    }

    /// The `backup.json` it's bound to, to write as the backup's own.
    pub(super) fn header(&self) -> &[u8] {
        &self.header
    }

    /// What every chunk of `what` is bound to: `backup.json`, then which file it is.
    fn bound(&self, what: Sealed) -> Vec<u8> {
        let (kind, place) = match what {
            Sealed::List => (0u8, 0u64),
            Sealed::File(place) => (1u8, place),
        };
        let mut aad = self.header.clone();
        aad.push(kind);
        aad.extend(place.to_be_bytes());
        aad
    }
}

/// The key made from `password` and `salt` at `cost`, ready to seal with.
fn derive(password: &Password, salt: &[u8], cost: Cost) -> Result<Aes256Gcm, BackupFailure> {
    let failed = |e: argon2::Error| BackupFailure::Io { path: PathBuf::from("password"), error: std::io::Error::other(e.to_string()) };
    let params = argon2::Params::new(cost.memory, cost.passes, cost.lanes, Some(KEY)).map_err(failed)?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY]);
    argon.hash_password_into(password.text().as_bytes(), salt, key.as_mut()).map_err(failed)?;
    Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| BackupFailure::NoPassword)
}

/// The check a lock's key makes: a tag over nothing, which only that key makes again.
fn check_of(cipher: &Aes256Gcm) -> Result<[u8; CHECK], BackupFailure> {
    let nonce = Nonce::<U12>::from(CHECK_NONCE);
    let tag = cipher.encrypt(&nonce, Payload { msg: &[], aad: CHECK_AAD }).map_err(|_| BackupFailure::NoPassword)?;
    tag.try_into().map_err(|_| BackupFailure::NoPassword)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// For the fuzz target (`fuzz/fuzz_targets/store/backup_locked.rs`): `input` read as a locked
/// backup's sealed file, then sealed and read back, with chunks of a few bytes so that any input
/// has many. Whatever it is, reading it ends in an error or in what was sealed under that key
/// (never a panic); sealed, it reads back the same, and cut short by a byte, with a byte
/// changed or with one added, it's refused.
#[doc(hidden)]
pub fn fuzz_locked(input: &[u8]) -> bool {
    let Ok(lock) = Lock::with_key(&[7; KEY], b"{\"format\":\"fuzz\"}") else { return false };
    let chunk = 1 + usize::from(input.first().copied().unwrap_or(0) % 64);
    let mut read = Vec::new();
    let _ = stream::open_all(&lock, Sealed::File(3), chunk, input, &mut read);
    let Ok(sealed) = stream::seal_all(&lock, Sealed::File(3), chunk, input) else { return false };
    let mut back = Vec::new();
    let round_trip = stream::open_all(&lock, Sealed::File(3), chunk, &sealed, &mut back).is_ok() && back == input;
    let refused = |bytes: &[u8]| stream::open_all(&lock, Sealed::File(3), chunk, bytes, &mut Vec::new()).is_err();
    let cut = sealed.get(..sealed.len().saturating_sub(1)).is_some_and(refused);
    let mut changed = sealed.clone();
    let at = input.len() % changed.len().max(1);
    if let Some(b) = changed.get_mut(at) {
        *b ^= 0x20;
    }
    let mut longer = sealed.clone();
    longer.push(0);
    let elsewhere = stream::open_all(&lock, Sealed::File(4), chunk, &sealed, &mut Vec::new()).is_err();
    round_trip && cut && refused(&changed) && refused(&longer) && elsewhere
}

#[cfg(test)]
mod tests;
