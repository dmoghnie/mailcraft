//! Version 6 keys and SEIPDv2 (RFC 9580): mail to keys that all read SEIPDv2 is sealed with it;
//! one recipient that doesn't keeps everyone on SEIPDv1, which a version 6 key reads too. The
//! keys are made here with rPGP; GnuPG 2.4 (Ana's key) makes neither version 6 keys nor SEIPDv2.

use std::sync::OnceLock;

use pgp::composed::{Edata, Esk, Message, SignedSecretKey};
use pgp::crypto::aead::AeadAlgorithm;
use pgp::packet::{ProtectedDataConfig, SignatureConfig, SignatureType, SubpacketData, SymEncryptedProtectedDataConfig};
use pgp::types::{KeyDetails as _, KeyVersion, PkeskVersion};
use proptest::prelude::*;

use super::gnupg::testdata;
use super::*;

/// A version 6 key: Ed25519 to sign, X25519 to encrypt. `features`: what its Features subpacket
/// says of SEIPDv2 (SEIPDv1 is always said), or `None` for a key without one.
fn make_v6(uid: &str, features: Option<bool>) -> Unlocked {
    let sub = SubkeyParamsBuilder::default().version(KeyVersion::V6).key_type(KeyType::X25519).can_encrypt(EncryptionCaps::All).build().unwrap();
    let params = SecretKeyParamsBuilder::default()
        .version(KeyVersion::V6)
        .key_type(KeyType::Ed25519)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(uid.into())
        .feature_seipd_v2(features.unwrap_or(true))
        .subkeys(vec![sub])
        .build()
        .unwrap();
    let mut key = params.generate(&mut rng()).unwrap();
    if features.is_none() {
        key = without_features(key);
    }
    read_secret_key(&key.to_armored_bytes(Default::default()).unwrap(), "").unwrap()
}

/// `key` with its direct-key signature made again without the Features subpacket (rPGP always
/// writes one; RFC 9580 lets a version 6 key go without).
fn without_features(key: SignedSecretKey) -> SignedSecretKey {
    let old = key.details.direct_signatures.first().and_then(|s| s.config()).unwrap().clone();
    let mut config = SignatureConfig::v6(&mut rng(), SignatureType::Key, key.primary_key.algorithm(), old.hash_alg).unwrap();
    config.hashed_subpackets = old.hashed_subpackets.into_iter().filter(|p| !matches!(p.data, SubpacketData::Features(_))).collect();
    let sig = config.sign_key(&key.primary_key, &pgp::types::Password::empty(), key.primary_key.public_key()).unwrap();
    let mut details = key.details.clone();
    details.direct_signatures = vec![sig];
    SignedSecretKey { details, ..key }
}

/// A version 4 key (Ed25519 and Curve25519, the older way), whose Features say SEIPDv2 or not.
fn make_v4(uid: &str, seipd_v2: bool) -> Unlocked {
    let sub = SubkeyParamsBuilder::default().key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy)).can_encrypt(EncryptionCaps::All).build().unwrap();
    let params = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(uid.into())
        .feature_seipd_v2(seipd_v2)
        .subkeys(vec![sub])
        .build()
        .unwrap();
    read_secret_key(&params.generate(&mut rng()).unwrap().to_armored_bytes(Default::default()).unwrap(), "").unwrap()
}

fn ana() -> Unlocked {
    read_secret_key(&testdata("ana-secret.asc"), "secret").unwrap()
}

/// An encrypted message's data packet (SEIPD version, and its AEAD mode for version 2) and its
/// session key packets' versions.
fn shape(armored: &str) -> (u8, Option<AeadAlgorithm>, Vec<PkeskVersion>) {
    let (Message::Encrypted { esk, edata, .. }, _) = Message::from_reader(armored.as_bytes()).unwrap() else { panic!("not encrypted") };
    let pkesks = esk
        .iter()
        .map(|e| match e {
            Esk::PublicKeyEncryptedSessionKey(p) => p.version(),
            Esk::SymKeyEncryptedSessionKey(_) => panic!("a password packet"),
        })
        .collect();
    let Edata::SymEncryptedProtectedData { reader } = edata else { panic!("not SEIPD") };
    match reader.config() {
        ProtectedDataConfig::Seipd(SymEncryptedProtectedDataConfig::V1) => (1, None, pkesks),
        ProtectedDataConfig::Seipd(SymEncryptedProtectedDataConfig::V2 { aead, .. }) => (2, Some(*aead), pkesks),
        other => panic!("{other:?}"),
    }
}

const TEXT: &[u8] = b"Content-Type: text/plain\r\n\r\nThe plan.\r\n";

#[test]
fn a_version_6_key_gets_seipd_v2() {
    for features in [Some(true), None] {
        let bo = make_v6("Bo <bo@studio.example>", features);
        let sealed = encrypt(TEXT, &[&bo.public], None, NOW, &mut rng()).unwrap();
        assert_eq!(shape(&sealed), (2, Some(AeadAlgorithm::Ocb), vec![PkeskVersion::V6]), "{features:?}");
        assert!(is_encrypted(sealed.as_bytes()));
        assert_eq!(decrypt(sealed.as_bytes(), &[&bo.secret], &[]).unwrap().data, TEXT);
        // Someone else's version 6 key opens nothing.
        let zoe = make_v6("Zoe <zoe@posteo.example>", features);
        assert_eq!(decrypt(sealed.as_bytes(), &[&zoe.secret], &[]).unwrap_err(), Error::Decrypt);
    }
}

#[test]
fn a_recipient_without_v2_keeps_everyone_on_v1() {
    let bo = make_v6("Bo <bo@studio.example>", Some(true));
    let ana = ana();
    // GnuPG's key says SEIPDv1 (and LibrePGP's OCB, which isn't SEIPDv2): SEIPDv1 for both.
    let sealed = encrypt(TEXT, &[&bo.public, &ana.public], None, NOW, &mut rng()).unwrap();
    assert_eq!(shape(&sealed), (1, None, vec![PkeskVersion::V3, PkeskVersion::V3]));
    assert_eq!(decrypt(sealed.as_bytes(), &[&bo.secret], &[]).unwrap().data, TEXT);
    assert_eq!(decrypt(sealed.as_bytes(), &[&ana.secret], &[]).unwrap().data, TEXT);
    // A version 6 key whose Features say SEIPDv1 alone.
    let old_ways = make_v6("Cy <cy@studio.example>", Some(false));
    let sealed = encrypt(TEXT, &[&old_ways.public], None, NOW, &mut rng()).unwrap();
    assert_eq!(shape(&sealed).0, 1);
    assert_eq!(decrypt(sealed.as_bytes(), &[&old_ways.secret], &[]).unwrap().data, TEXT);
    // A version 4 key that says SEIPDv2, with a version 6 key: SEIPDv2, both read it.
    let dee = make_v4("Dee <dee@posteo.example>", true);
    let sealed = encrypt(TEXT, &[&dee.public, &bo.public], None, NOW, &mut rng()).unwrap();
    assert_eq!(shape(&sealed), (2, Some(AeadAlgorithm::Ocb), vec![PkeskVersion::V6, PkeskVersion::V6]));
    assert_eq!(decrypt(sealed.as_bytes(), &[&dee.secret], &[]).unwrap().data, TEXT);
    assert_eq!(decrypt(sealed.as_bytes(), &[&bo.secret], &[]).unwrap().data, TEXT);
}

#[test]
fn a_v6_key_id_is_the_start_of_its_fingerprint() {
    let bo = make_v6("Bo <bo@studio.example>", Some(true));
    assert_eq!(bo.info.fingerprint.len(), 64);
    assert_eq!(bo.info.key_id, bo.info.fingerprint[..16]);
    // A version 4 key's is the end of its fingerprint, as before.
    let ana = ana();
    assert_eq!(ana.info.key_id, ana.info.fingerprint[ana.info.fingerprint.len() - 16..]);
    // A SEIPDv2 message names the encryption subkey it went to by its fingerprint: its key ID is
    // what's said to someone without that key.
    let sealed = encrypt(TEXT, &[&bo.public], None, NOW, &mut rng()).unwrap();
    let p: pgp::composed::SignedPublicKey = pgp::composed::Deserializable::from_bytes(&bo.public[..]).unwrap();
    let sub = format!("{:X}", p.public_subkeys[0].key.fingerprint());
    assert_eq!(recipients(sealed.as_bytes()), [sub[..16].to_string()]);
    // Signed by a version 6 key no one has: named by its key ID.
    let signed = encrypt(TEXT, &[&ana.public], Some(&bo.secret), NOW, &mut rng()).unwrap();
    assert_eq!(decrypt(signed.as_bytes(), &[&ana.secret], &[]).unwrap().check, Some(Check::Unknown(bo.info.key_id.clone())));
    assert_eq!(decrypt(signed.as_bytes(), &[&ana.secret], &[&bo.public]).unwrap().check, Some(Check::Good { key: 0, at: Some(NOW), weak: false }));
}

/// The issuer subpackets of an armored detached signature: its Issuer Key IDs and Issuer
/// Fingerprints.
fn issuers(armored: &str) -> (usize, usize) {
    let (sig, _) = <pgp::composed::DetachedSignature as pgp::composed::Deserializable>::from_armor_single(armored.as_bytes()).unwrap();
    (sig.signature.issuer_key_id().len(), sig.signature.issuer_fingerprint().len())
}

#[test]
fn a_v6_signature_names_its_key_by_fingerprint_alone() {
    // RFC 9580 §5.2.3.12: a version 6 key's signature carries no Issuer Key ID subpacket.
    let bo = make_v6("Bo <bo@studio.example>", Some(true));
    let sig = sign(TEXT, &bo.secret, NOW, &mut rng()).unwrap();
    assert_eq!(issuers(&sig), (0, 1));
    assert_eq!(verify(TEXT, sig.as_bytes(), &[&bo.public]).unwrap(), Check::Good { key: 0, at: Some(NOW), weak: false });
    // Someone without Bo's key is still told which key it was.
    let ana = ana();
    assert_eq!(verify(TEXT, sig.as_bytes(), &[&ana.public]).unwrap(), Check::Unknown(bo.info.key_id.clone()));
    // A version 4 key's keeps both, for programs that look for the Issuer Key ID.
    for v4 in [ana, make_v4("Dee <dee@posteo.example>", true)] {
        let sig = sign(TEXT, &v4.secret, NOW, &mut rng()).unwrap();
        assert_eq!(issuers(&sig), (1, 1));
        assert_eq!(verify(TEXT, sig.as_bytes(), &[&v4.public]).unwrap(), Check::Good { key: 0, at: Some(NOW), weak: false });
    }
}

#[test]
fn seipd_v2_signed_inside_by_a_v4_key_verifies() {
    let bo = make_v6("Bo <bo@studio.example>", None);
    let ana = ana();
    let sealed = encrypt(TEXT, &[&bo.public], Some(&ana.secret), NOW, &mut rng()).unwrap();
    assert_eq!(shape(&sealed).0, 2);
    let d = decrypt(sealed.as_bytes(), &[&bo.secret], &[&ana.public]).unwrap();
    assert_eq!(d.data, TEXT);
    assert_eq!(d.check, Some(Check::Good { key: 0, at: Some(NOW), weak: false }));
}

/// Keys of each kind, made once (each case of the property below picks some), and whether each
/// reads SEIPDv2.
fn pool() -> &'static [(Unlocked, bool)] {
    static POOL: OnceLock<Vec<(Unlocked, bool)>> = OnceLock::new();
    POOL.get_or_init(|| {
        vec![
            (make_v4("Ana <ana@posteo.example>", false), false),
            (make_v4("Bo <bo@studio.example>", true), true),
            (make_v6("Cy <cy@studio.example>", Some(true)), true),
            (make_v6("Dee <dee@posteo.example>", None), true),
            (make_v6("Eli <eli@posteo.example>", Some(false)), false),
        ]
    })
}

proptest! {
    // Each case encrypts and decrypts with every key it picked: few cases.
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    /// Whatever keys, in whatever order: SEIPDv2 exactly when all of them read it, and each
    /// one's secret key opens it.
    #[test]
    fn seipd_v2_exactly_when_every_recipient_reads_it(
        picked in proptest::sample::subsequence((0..5usize).collect::<Vec<_>>(), 1..=5).prop_shuffle()
    ) {
        let pool = pool();
        let keys: Vec<&[u8]> = picked.iter().map(|i| pool[*i].0.public.as_slice()).collect();
        let sealed = encrypt(TEXT, &keys, None, NOW, &mut rng()).unwrap();
        let all = picked.iter().all(|i| pool[*i].1);
        let (seipd, _, pkesks) = shape(&sealed);
        prop_assert_eq!(seipd, if all { 2 } else { 1 });
        prop_assert_eq!(pkesks.len(), picked.len());
        let pkesk = if all { PkeskVersion::V6 } else { PkeskVersion::V3 };
        prop_assert!(pkesks.iter().all(|v| *v == pkesk), "{:?}", pkesks);
        for i in &picked {
            prop_assert_eq!(decrypt(sealed.as_bytes(), &[&pool[*i].0.secret], &[]).unwrap().data, TEXT);
        }
    }
}
