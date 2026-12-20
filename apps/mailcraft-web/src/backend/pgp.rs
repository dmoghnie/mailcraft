//! OpenPGP with the account's own keys in the browser. The page has no keychain, so each secret
//! key is kept as it came in its file, still locked with its passphrase, which is never kept
//! ([`pgp::own`]): in the browser's storage, beside the account's mail. As on the desktop, the
//! key in use is first and older ones stay to decrypt mail sent to them. Keys are opened with
//! their passphrase for this page only; after a reload they're locked until it's given again
//! (File › Info › Security › Unlock…), which opens every one it's the passphrase of. A key with
//! no passphrase is used for this page and never kept: on the next visit the session is told it's
//! gone ([`visit`]). Signing, encrypting and decrypting are the desktop's own code.

use mailcraft_engine::model::{Event, PgpSignature, PgpWork, Private};
use mailcraft_engine::{mime, pgp};

use super::{Rcs, Task, emit, enqueue, notice, now, store};

/// The account document with the keys ([`pgp::own::Own`]).
const OWN_DOC: &str = "pgp-own.json";

/// Why a key can't be used until its passphrase is given again.
const LOCKED: &str = "your OpenPGP key is locked in this browser: unlock it with its passphrase (File › Info › Security)";

/// The account's keys as kept here.
fn load(sh: &Rcs, id: &str) -> pgp::own::Own {
    store(sh).load_account_doc(id, OWN_DOC).unwrap_or_default()
}

/// Keep `own`; whether it was kept.
fn save(sh: &Rcs, id: &str, own: &pgp::own::Own) -> bool {
    match store(sh).save_account_doc(id, OWN_DOC, own) {
        Ok(()) => true,
        Err(e) => {
            notice(sh, id, format!("the OpenPGP keys couldn't be kept in this browser: {e}"));
            false
        }
    }
}

/// The keys opened in this page.
fn opened(sh: &Rcs, id: &str) -> Vec<pgp::Unlocked> {
    sh.borrow().pgp.get(id).cloned().unwrap_or_default()
}

/// Key `fingerprint`, when it's been opened in this page.
fn unlocked_for(sh: &Rcs, id: &str, fingerprint: &str) -> Option<pgp::Unlocked> {
    sh.borrow().pgp.get(id).and_then(|keys| keys.iter().find(|k| k.info.fingerprint.eq_ignore_ascii_case(fingerprint.trim())).cloned())
}

/// Keys opened in this page, each replacing an earlier copy of itself.
fn unlock(sh: &Rcs, id: &str, keys: Vec<pgp::Unlocked>) {
    let mut s = sh.borrow_mut();
    let mine = s.pgp.entry(id.to_string()).or_default();
    for k in keys {
        mine.retain(|m| m.info.fingerprint != k.info.fingerprint);
        mine.push(k);
    }
}

/// The keys only this page has (no passphrase, so not kept), the newest first.
fn page_only(sh: &Rcs, id: &str, own: &pgp::own::Own) -> Vec<pgp::Unlocked> {
    crate::pgp_told::page_only(own, &opened(sh, id)).into_iter().cloned().collect()
}

/// The key that signs: `signer` (its fingerprint; the one for the address the message is from),
/// else the one in use: the first kept, or with none kept, the one this page was last given.
fn signing_key(sh: &Rcs, id: &str, signer: Option<&str>) -> Result<pgp::Unlocked, String> {
    let own = load(sh, id);
    let fp = match signer {
        Some(named) => named.to_string(),
        None => match own.fingerprints().into_iter().next() {
            Some(fp) => fp,
            None => {
                return page_only(sh, id, &own)
                    .into_iter()
                    .next()
                    .ok_or_else(|| "there's no OpenPGP key for this account in this browser: import one in File › Info › Security".to_string());
            }
        },
    };
    if let Some(k) = unlocked_for(sh, id, &fp) {
        return Ok(k);
    }
    if own.fingerprints().iter().any(|f| f.eq_ignore_ascii_case(fp.trim())) {
        return Err(LOCKED.into());
    }
    Err("the key for the address it's from isn't in this browser: import it again (File › Info › Security)".into())
}

/// What the account has now, or why it couldn't be done: the kept keys, the one in use first,
/// then those this page alone has.
fn keys_now(sh: &Rcs, id: &str, own: &pgp::own::Own, imported: Option<String>, error: Option<String>) -> Event {
    let keys = crate::pgp_told::told(own, &opened(sh, id));
    Event::PgpKeys { account: id.to_string(), keys, imported: if error.is_none() { imported } else { None }, error }
}

/// `raw` signed with `secret` (a binary secret key, unlocked) and/or encrypted to `encrypt_to`,
/// as PGP/MIME (the desktop's `protect`, with the browser's random numbers).
fn protect(raw: &[u8], secret: &[u8], sign: bool, encrypt_to: &[Vec<u8>], hide_subject: bool) -> Result<Vec<u8>, String> {
    use rand_core::Rng as _;
    let boundary = format!("=_mcp{:016x}", rand_core::UnwrapErr(getrandom::SysRng).next_u64());
    let at = now();
    let keys: Vec<&[u8]> = encrypt_to.iter().map(Vec::as_slice).collect();
    let mut sign_with = |entity: &[u8]| {
        pgp::sign(entity, secret, at, &mut rand_core::UnwrapErr(getrandom::SysRng)).map(String::into_bytes).map_err(|e| e.to_string())
    };
    let mut encrypt_with = |entity: &[u8]| {
        pgp::encrypt(entity, &keys, None, at, &mut rand_core::UnwrapErr(getrandom::SysRng)).map(String::into_bytes).map_err(|e| e.to_string())
    };
    let signer: Option<mime::smime::Crypto<'_>> = if sign { Some(&mut sign_with) } else { None };
    let encrypter: Option<mime::smime::Crypto<'_>> = if keys.is_empty() { None } else { Some(&mut encrypt_with) };
    mime::pgp::protect(raw, signer, encrypter, hide_subject, &boundary)
}

/// `data` decrypted with the keys opened in this page: the MIME entity inside (a text made one,
/// for inline PGP), and what a signature in it says. One sent to a kept key that's still locked
/// says so.
fn decrypt(sh: &Rcs, id: &str, data: &[u8], inline: bool, charset: &str, verify_with: &[Vec<u8>]) -> Result<(Vec<u8>, Option<PgpSignature>), String> {
    let own = load(sh, id);
    let locked_for_it = || own.for_message(data).is_some_and(|fp| unlocked_for(sh, id, &fp).is_none());
    let mine = opened(sh, id);
    if mine.is_empty() {
        return Err(if !own.keys.is_empty() {
            LOCKED.into()
        } else {
            "there's no OpenPGP key in this browser to decrypt it with: import yours in File › Info › Security (one without a passphrase is used only until the page is closed)".into()
        });
    }
    let secrets: Vec<&[u8]> = mine.iter().map(|k| k.secret.as_slice()).collect();
    let keys: Vec<&[u8]> = verify_with.iter().map(Vec::as_slice).collect();
    let d = pgp::decrypt(data, &secrets, &keys).map_err(|e| match e {
        pgp::Error::Decrypt if locked_for_it() => LOCKED.to_string(),
        pgp::Error::Decrypt => {
            let to = pgp::recipients(data);
            if to.is_empty() {
                e.to_string()
            } else {
                format!("it was encrypted to a key this browser doesn't have ({}): import that key too (File › Info › Security)", to.join(", "))
            }
        }
        other => other.to_string(),
    })?;
    let signature = d.check.map(|c| match c {
        pgp::Check::Good { key, at, weak } => PgpSignature::Good { key, at, weak },
        pgp::Check::Bad => PgpSignature::Bad,
        pgp::Check::Unknown(key_id) => PgpSignature::Unknown { key_id },
    });
    let entity = if inline { mime::pgp::text_entity(&d.data, charset) } else { d.data };
    Ok((entity, signature))
}

/// The keys kept here, opened with the passphrase (every one it opens).
fn unlock_kept(sh: &Rcs, id: &str, passphrase: &str) -> Event {
    let own = load(sh, id);
    if own.keys.is_empty() {
        return keys_now(sh, id, &own, None, Some("there's no OpenPGP key kept in this browser: import your key's file".into()));
    }
    let keys = own.unlock(passphrase);
    if keys.is_empty() {
        return keys_now(sh, id, &own, None, Some("the passphrase is wrong for every OpenPGP key kept in this browser".into()));
    }
    let locked = own.keys.len().saturating_sub(keys.len());
    unlock(sh, id, keys);
    if locked > 0 {
        notice(
            sh,
            id,
            format!("{locked} of your OpenPGP keys have another passphrase and stay locked: give it with Unlock… to read mail sent to them"),
        );
    }
    keys_now(sh, id, &own, None, None)
}

/// Import from a file: kept locked when it has a passphrase, and opened for this page.
fn import(sh: &Rcs, id: &str, file: &[u8], passphrase: &str) -> Event {
    let mut own = load(sh, id);
    match own.take(file, passphrase) {
        Ok((key, kept)) => {
            if !kept {
                notice(sh, id, "the OpenPGP key has no passphrase, so the browser uses it until the page is closed and doesn't keep it".into());
            }
            let fp = key.info.fingerprint.clone();
            if kept && !save(sh, id, &own) {
                own = load(sh, id);
            }
            unlock(sh, id, vec![key]);
            keys_now(sh, id, &own, Some(fp), None)
        }
        Err(e) => keys_now(sh, id, &own, None, Some(e.to_string())),
    }
}

/// On a visit: the session is told the keys kept here, so one with no passphrase that an earlier
/// page used (and never kept) isn't taken for the account's any more.
pub(super) fn visit(sh: &Rcs, id: &str) {
    if let Some(keys) = crate::pgp_told::on_visit(&load(sh, id), &opened(sh, id)) {
        emit(sh, Event::PgpKeys { account: id.to_string(), keys, imported: None, error: None });
    }
}

/// OpenPGP work with the account `id`'s own keys.
pub(super) fn work(sh: &Rcs, id: &str, work: PgpWork) {
    let event = match work {
        PgpWork::Unlock { passphrase } => unlock_kept(sh, id, &passphrase.0),
        PgpWork::Import { file, passphrase } => import(sh, id, &file.0, &passphrase.0),
        PgpWork::Use { fingerprint } => {
            let mut own = load(sh, id);
            if own.use_key(&fingerprint) {
                save(sh, id, &own);
                keys_now(sh, id, &own, None, None)
            } else {
                keys_now(sh, id, &own, None, Some("that key isn't kept in this browser".into()))
            }
        }
        PgpWork::Forget { fingerprint } => {
            let mut own = load(sh, id);
            if own.forget(&fingerprint) {
                save(sh, id, &own);
            }
            if let Some(keys) = sh.borrow_mut().pgp.get_mut(id) {
                keys.retain(|k| !k.info.fingerprint.eq_ignore_ascii_case(fingerprint.trim()));
            }
            keys_now(sh, id, &own, None, None)
        }
        PgpWork::Decrypt { key, data, inline, charset, verify_with } => match decrypt(sh, id, &data, inline, &charset, &verify_with) {
            Ok((entity, signature)) => Event::PgpDecrypted { key, content: Some(Private(entity)), signature, error: None },
            Err(e) => Event::PgpDecrypted { key, content: None, signature: None, error: Some(e) },
        },
        PgpWork::Protect { id: msg, raw, sign, encrypt_to, hide_subject, signer } => {
            let done = signing_key(sh, id, signer.as_deref()).and_then(|k| protect(&raw.0, &k.secret, sign, &encrypt_to, hide_subject));
            let (raw, error) = match done {
                Ok(r) => (Some(Private(r)), None),
                Err(e) => (None, Some(e)),
            };
            Event::Protected { account: id.to_string(), id: msg, raw, error }
        }
        // Encrypted to the account's own key first, as on the desktop; never saved as it is when
        // it can't be.
        PgpWork::SealDraft { raw, folder, replaces, keep } => {
            let sealed = signing_key(sh, id, None).and_then(|k| protect(&raw.0, &k.secret, false, &[k.public], false));
            match sealed {
                Ok(s) => enqueue(sh, id, Task::Job(Box::new(crate::drafts::sealed(id, s, folder, replaces, keep)))),
                Err(e) => emit(sh, crate::drafts::unsealed(id, &raw.0, &e, keep)),
            }
            return;
        }
        // Someone's keys the user imported, every withdrawal checked: here, as the page has no
        // other thread to do it on (the desktop app does it away from the window).
        PgpWork::CheckKeys { keys, keys_for } => {
            let keys = keys.iter().filter_map(|k| mailcraft_engine::pgp::own_only_in_full(k).ok()).collect();
            Event::PgpChecked { account: id.to_string(), keys, keys_for, error: None }
        }
    };
    emit(sh, event);
}
