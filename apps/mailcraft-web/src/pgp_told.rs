//! What the session is told an account's own OpenPGP keys are, in the browser: the kept ones
//! (locked with their passphrase in the browser's storage), and those only this page has (no
//! passphrase, so never kept). Kept apart from the backend (which runs only in a browser) so it's
//! tested here.

use mailcraft_engine::pgp::{Unlocked, own::Own};

/// The keys only this page has, the newest first.
pub(crate) fn page_only<'a>(own: &Own, opened: &'a [Unlocked]) -> Vec<&'a Unlocked> {
    let kept = own.fingerprints();
    opened.iter().rev().filter(|k| !kept.contains(&k.info.fingerprint)).collect()
}

/// Their public parts as the session is told them: the kept keys, the one in use first, then
/// those this page alone has.
pub(crate) fn told(own: &Own, opened: &[Unlocked]) -> Vec<Vec<u8>> {
    let mut keys = own.publics();
    keys.extend(page_only(own, opened).into_iter().map(|k| k.public.clone()));
    keys
}

/// On a visit, while no key is open in this page: what the session is told, so a key only an
/// earlier page had is no longer taken for the account's (the session keeps what it's told, and
/// would sign with it, send it along and encrypt to it). Nothing once keys are open here: the
/// session was told of them as they were opened.
pub(crate) fn on_visit(own: &Own, opened: &[Unlocked]) -> Option<Vec<Vec<u8>>> {
    opened.is_empty().then(|| told(own, opened))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testdata(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/pgp/testdata").join(name)).unwrap()
    }

    /// A key with no passphrase is told while its page is open; after a reload, with nothing
    /// kept, the session is told there's no key. A kept key is told locked or not.
    #[test]
    fn a_key_only_an_earlier_page_had_is_told_gone() {
        let mut own = Own::default();
        let (riley, kept) = own.take(&testdata("riley-secret.asc"), "").unwrap();
        assert!(!kept);
        let opened = vec![riley.clone()];
        assert_eq!(told(&own, &opened), std::slice::from_ref(&riley.public));
        assert_eq!(on_visit(&own, &opened), None, "open in this page: told already");
        assert_eq!(on_visit(&own, &[]), Some(Vec::new()), "the next page has no key");

        let (ana, kept) = own.take(&testdata("ana-secret.asc"), "secret").unwrap();
        assert!(kept);
        assert_eq!(told(&own, &[riley.clone(), ana.clone()]), [ana.public.clone(), riley.public]);
        assert_eq!(on_visit(&own, &[]), Some(vec![ana.public]), "kept, still locked");
    }
}
