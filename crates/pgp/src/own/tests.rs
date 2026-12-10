use std::sync::OnceLock;

use proptest::prelude::*;

use super::*;
use crate::tests::{make, rng};
use crate::{encrypt, read_secret_key};

const NOW: i64 = 1_800_000_000;

fn testdata(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)).unwrap()
}

/// Three keys made here, each locked with `pw`, and their fingerprints: made once, as making
/// them is slow.
fn three() -> &'static [(Vec<u8>, String); 3] {
    static KEYS: OnceLock<[(Vec<u8>, String); 3]> = OnceLock::new();
    KEYS.get_or_init(|| {
        ["Ana <ana@posteo.example>", "Bo <bo@posteo.example>", "Cy <cy@posteo.example>"].map(|uid| {
            let file = make(uid, Some("pw"), true);
            let fp = read_secret_key(&file, "pw").unwrap().info.fingerprint;
            (file, fp)
        })
    })
}

#[test]
fn a_key_is_kept_locked_and_opens_with_its_passphrase_only() {
    let mut own = Own::default();
    let (ana, kept) = own.take(&testdata("ana-secret.asc"), "secret").unwrap();
    assert!(kept, "locked with a passphrase: kept");
    assert_eq!(own.keys.len(), 1);
    assert_eq!(own.fingerprints(), std::slice::from_ref(&ana.info.fingerprint));
    // The public part needs no passphrase.
    assert_eq!(own.publics(), std::slice::from_ref(&ana.public));
    // What's kept still needs the passphrase.
    assert_eq!(read_secret_key(&own.keys[0], "").unwrap_err(), Error::Passphrase);
    assert_eq!(own.unlock("secret"), std::slice::from_ref(&ana));
    assert!(own.unlock("Secret").is_empty());
    assert!(own.unlock("").is_empty());
    // A wrong passphrase keeps nothing.
    let mut other = Own::default();
    assert_eq!(other.take(&testdata("ana-secret.asc"), "wrong").unwrap_err(), Error::Passphrase);
    assert!(other.keys.is_empty());
    // The same key again replaces itself.
    own.take(&testdata("ana-secret.asc"), "secret").unwrap();
    assert_eq!(own.keys.len(), 1);
}

#[test]
fn a_key_without_a_passphrase_is_used_and_not_kept() {
    let mut own = Own::default();
    let (riley, kept) = own.take(&testdata("riley-secret.asc"), "").unwrap();
    assert!(!kept);
    assert!(own.keys.is_empty(), "its secret part would lie in the clear");
    assert!(riley.info.signs);
    // Nor with a passphrase typed for it.
    let (_, kept) = own.take(&testdata("riley-secret.asc"), "anything").unwrap();
    assert!(!kept && own.keys.is_empty());
    assert_eq!(own.take(&testdata("ana.asc"), "").unwrap_err(), Error::NoSecretKey);
}

#[test]
fn keys_are_used_and_forgotten_in_order() {
    let [(a, fa), (b, fb), (c, fc)] = three();
    let mut own = Own::default();
    for file in [a, b, c] {
        assert!(own.take(file, "pw").unwrap().1);
    }
    assert_eq!(own.fingerprints(), [fc.clone(), fb.clone(), fa.clone()], "the newest in use");
    assert!(own.use_key(&fa.to_lowercase()));
    assert_eq!(own.fingerprints(), [fa.clone(), fc.clone(), fb.clone()]);
    assert!(!own.use_key("ABCD"));
    assert!(!own.use_key(""));
    assert!(own.forget(fc));
    assert!(!own.forget(fc));
    assert!(!own.forget(" "));
    assert_eq!(own.fingerprints(), [fa.clone(), fb.clone()]);
    assert_eq!(own.unlock("pw").iter().map(|k| k.info.fingerprint.clone()).collect::<Vec<_>>(), [fa.clone(), fb.clone()]);
}

#[test]
fn one_more_key_than_are_kept_is_refused() {
    let [(a, _), (b, fb), (c, _)] = three();
    let mut own = Own::default();
    own.take_within(a, "pw", 2).unwrap();
    own.take_within(b, "pw", 2).unwrap();
    assert_eq!(own.take_within(c, "pw", 2).unwrap_err(), Error::TooMany(2));
    assert_eq!(own.keys.len(), 2);
    // One already kept is taken again (it's made the one in use).
    own.take_within(a, "pw", 2).unwrap();
    assert!(own.forget(fb));
    own.take_within(c, "pw", 2).unwrap();
    assert_eq!(own.keys.len(), 2);
    assert_eq!(OWN_MAX, 16);
}

#[test]
fn a_message_names_the_kept_key_it_was_encrypted_to() {
    let [(a, fa), (b, fb), _] = three();
    let mut own = Own::default();
    own.take(a, "pw").unwrap();
    own.take(b, "pw").unwrap();
    let to_a = read_secret_key(a, "pw").unwrap().public;
    let to_b = read_secret_key(b, "pw").unwrap().public;
    let msg = encrypt(b"hi", &[&to_a], None, NOW, &mut rng()).unwrap();
    assert_eq!(own.for_message(msg.as_bytes()).as_deref(), Some(fa.as_str()));
    let msg = encrypt(b"hi", &[&to_b], None, NOW, &mut rng()).unwrap();
    assert_eq!(own.for_message(msg.as_bytes()).as_deref(), Some(fb.as_str()));
    // GnuPG's mail to Riley names a key not kept; not a message at all names none.
    assert_eq!(own.for_message(&testdata("ana-to-riley.asc")), None);
    assert_eq!(own.for_message(b"hello"), None);
}

#[test]
fn what_storage_gives_back_damaged_is_left_out() {
    let [(a, fa), _, _] = three();
    let mut own = Own::default();
    own.take(a, "pw").unwrap();
    own.keys.push(b"not a key".to_vec());
    own.keys.push(Vec::new());
    assert_eq!(own.publics().len(), 1);
    assert_eq!(own.unlock("pw").len(), 1);
    assert_eq!(own.fingerprints(), [fa.clone(), String::new(), String::new()]);
    assert!(!own.use_key(""), "an empty fingerprint names no key, not one that can't be read");
    let json = serde_json::to_string(&own).unwrap();
    let back: Own = serde_json::from_str(&json).unwrap();
    assert_eq!(back, own);
    assert_eq!(serde_json::from_str::<Own>("{}").unwrap(), Own::default());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Whatever is done with three keys, each is kept once at most, no more than are kept, and
    /// the one last taken or chosen is the one in use.
    #[test]
    fn keys_stay_one_each_the_chosen_first(ops in proptest::collection::vec((0u8..3, 0usize..3), 0..10)) {
        let keys = three();
        let mut own = Own::default();
        for (op, n) in ops {
            let (file, fp) = &keys[n];
            match op {
                0 => {
                    prop_assert!(own.take(file, "pw").unwrap().1);
                    prop_assert_eq!(own.fingerprints().first().cloned(), Some(fp.clone()));
                }
                1 => {
                    let kept = own.fingerprints().contains(fp);
                    prop_assert_eq!(own.use_key(fp), kept);
                    if kept {
                        prop_assert_eq!(own.fingerprints().first().cloned(), Some(fp.clone()));
                    }
                }
                _ => {
                    own.forget(fp);
                    prop_assert!(!own.fingerprints().contains(fp));
                }
            }
            let mut fps = own.fingerprints();
            prop_assert!(fps.len() <= OWN_MAX);
            fps.sort();
            fps.dedup();
            prop_assert_eq!(fps.len(), own.keys.len());
        }
    }
}
