//! One's own keys where there's no keychain to hold their secret parts (the browser): each kept
//! as its secret key came in the file, still locked with its passphrase, which is never kept. As
//! on the desktop, the key in use is first and the older ones stay to decrypt mail sent to them.
//! A key with no passphrase isn't kept: its secret part would lie in the clear (the rule for a
//! `.p12` file without a password, `mailcraft-smime`'s `own`).
//!
//! Nothing here keeps anything: the caller stores [`Own`] and opens the keys with [`Own::unlock`].

use serde::{Deserialize, Serialize};

use crate::keys::{names, public_of, secret_in, unlock};
use crate::{Error, Unlocked, guard};

/// The most keys kept for an account (as the desktop keeps in its keychain).
pub const OWN_MAX: usize = 16;

/// An account's own keys: each a binary secret key still locked with its passphrase, the one in
/// use first.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub keys: Vec<Vec<u8>>,
}

impl std::fmt::Debug for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Own").field("keys", &self.keys.len()).finish()
    }
}

/// A kept key's fingerprint and its parts' key IDs; nothing for one that can't be read.
fn names_of(kept: &[u8]) -> Option<(String, Vec<String>)> {
    secret_in(kept).ok().and_then(|k| names(&k).ok())
}

fn fingerprint_of(kept: &[u8]) -> String {
    names_of(kept).map(|(fp, _)| fp).unwrap_or_default()
}

/// A fingerprint as given (spaces and case don't matter), as kept.
fn wanted(fingerprint: &str) -> String {
    fingerprint.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase()
}

impl Own {
    /// The secret key in `file`, opened with `passphrase`, and whether it's kept: a key locked
    /// with a passphrase is, as the one in use (in place of an earlier copy of itself); one that
    /// opens without any is used for the caller's page only. At most [`OWN_MAX`] are kept: one
    /// more is refused rather than one dropped unasked.
    pub fn take(&mut self, file: &[u8], passphrase: &str) -> Result<(Unlocked, bool), Error> {
        self.take_within(file, passphrase, OWN_MAX)
    }

    pub(crate) fn take_within(&mut self, file: &[u8], passphrase: &str, cap: usize) -> Result<(Unlocked, bool), Error> {
        let key = secret_in(file)?;
        let opened = unlock(key.clone(), passphrase, false)?;
        if unlock(key.clone(), "", false).is_ok() {
            return Ok((opened, false));
        }
        let locked = guard(Error::Malformed("the key can't be read"), || {
            use pgp::ser::Serialize as _;
            key.to_bytes().map_err(|_| Error::Malformed("the key can't be read"))
        })?;
        let fp = opened.info.fingerprint.clone();
        let mut keys: Vec<Vec<u8>> = self.keys.iter().filter(|k| fingerprint_of(k) != fp).cloned().collect();
        if keys.len() >= cap {
            return Err(Error::TooMany(cap));
        }
        keys.insert(0, locked);
        self.keys = keys;
        Ok((opened, true))
    }

    /// The kept keys' fingerprints, the one in use first (empty for one that can't be read).
    pub fn fingerprints(&self) -> Vec<String> {
        self.keys.iter().map(|k| fingerprint_of(k)).collect()
    }

    /// The kept keys' public parts (binary), the one in use first: no passphrase needed. One that
    /// can't be read is left out.
    pub fn publics(&self) -> Vec<Vec<u8>> {
        self.keys.iter().filter_map(|k| secret_in(k).ok().and_then(|s| public_of(&s).ok())).collect()
    }

    /// Every kept key `passphrase` opens, the one in use first. Those it doesn't stay locked.
    pub fn unlock(&self, passphrase: &str) -> Vec<Unlocked> {
        self.keys.iter().filter_map(|k| secret_in(k).ok().and_then(|s| unlock(s, passphrase, false).ok())).collect()
    }

    /// Key `fingerprint` signs and decrypts again, the one in use kept to decrypt; whether it's
    /// kept.
    pub fn use_key(&mut self, fingerprint: &str) -> bool {
        let fp = wanted(fingerprint);
        let Some(at) = self.keys.iter().position(|k| !fp.is_empty() && fingerprint_of(k) == fp) else { return false };
        let chosen = self.keys.remove(at);
        self.keys.insert(0, chosen);
        true
    }

    /// Forget key `fingerprint`; whether it was kept.
    pub fn forget(&mut self, fingerprint: &str) -> bool {
        let fp = wanted(fingerprint);
        let before = self.keys.len();
        self.keys.retain(|k| fp.is_empty() || fingerprint_of(k) != fp);
        self.keys.len() != before
    }

    /// The fingerprint of the kept key `data` (an encrypted message) was encrypted to, by the key
    /// IDs it names: the one in use first.
    pub fn for_message(&self, data: &[u8]) -> Option<String> {
        let to = crate::recipients(data);
        if to.is_empty() {
            return None;
        }
        self.keys.iter().filter_map(|k| names_of(k)).find(|(_, ids)| ids.iter().any(|id| to.contains(id))).map(|(fp, _)| fp)
    }
}

#[cfg(test)]
mod tests;
