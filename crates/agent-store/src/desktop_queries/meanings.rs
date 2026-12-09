//! The `local.meaning…` methods: search by meaning's vectors, kept for the network layer's pass
//! and searched for its searches ([`crate::mail`]). Only the desktop's private connection
//! reaches them (the window's Bridge passes no outside `local.*` method on), and each names one
//! account's set: which accounts may be searched is the engine's to decide, never the store's.
//!
//! A vector travels as base64 of its parts' bytes (8192 parts in about 11 KB, where JSON numbers
//! would take some 40 KB), and no answer holds one. Every bound is checked here, before the
//! store is asked, so the largest request and answer stay well under the helper's line limit.
use crate::{PGlite, StoreError, mail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

/// The methods answered here.
pub const METHODS: [&str; 7] = [
    "local.meaningState",
    "local.meaningKnown",
    "local.meaningAdd",
    "local.meaningDrop",
    "local.meaningForget",
    "local.meaningNearest",
    "local.meaningSettle",
];

/// The most vectors one `local.meaningAdd` takes.
pub const ADD_MOST: usize = 64;
/// The most base64 one `local.meaningAdd` takes, all its vectors together.
pub const ADD_TEXT_MOST: usize = 2 * 1024 * 1024;
/// The longest base64 of one vector: [`mail::DIMS_MOST`] bytes.
const PARTS_TEXT_MOST: usize = mail::DIMS_MOST.div_ceil(3) * 4;

/// What a full store's refusal says (the disk it is on has no room left).
pub const FULL: &str = "There's no room left for search by meaning's vectors.";
/// What a store that can't answer now says (closed, or every connection in use).
pub const UNAVAILABLE: &str = "Search by meaning's vectors can't be reached now.";
const FAILED: &str = "Search by meaning's vectors couldn't be read or kept.";

/// Why a request wasn't answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The request was out of bounds or malformed, as this says.
    Refused(&'static str),
    /// No room is left.
    Full,
    /// Asked again later, it may be answered.
    Unavailable,
    /// The store failed.
    Failed,
}

impl Failure {
    /// What it says, as the desktop's private channel sends it.
    pub fn text(self) -> &'static str {
        match self {
            Failure::Refused(why) => why,
            Failure::Full => FULL,
            Failure::Unavailable => UNAVAILABLE,
            Failure::Failed => FAILED,
        }
    }
}

/// Answer one of [`METHODS`]; `None` for any other method.
pub async fn call(db: &PGlite, method: &str, p: &Value) -> Option<Result<Value, Failure>> {
    if !METHODS.contains(&method) {
        return None;
    }
    Some(answer(db, method, p).await)
}

async fn answer(db: &PGlite, method: &str, p: &Value) -> Result<Value, Failure> {
    let failed = |error: StoreError| failure(method, &error);
    if method == "local.meaningForget" && p.get("except").is_some() {
        return forget_except(db, p).await;
    }
    let account = account(p)?;
    match method {
        "local.meaningState" => {
            let set = mail::state(db, account).await.map_err(failed)?;
            Ok(json!({"model":set.model,"dims":set.dims,"count":set.count}))
        }
        "local.meaningKnown" => {
            let after = match p.get("after") {
                None | Some(Value::Null) => None,
                Some(after) => Some(after.as_u64().ok_or(Failure::Refused("Invalid identity to start after"))?),
            };
            let most = count(p, "most", mail::KNOWN_MOST)?;
            let ids = mail::known(db, account, after, most).await.map_err(failed)?;
            Ok(json!({"ids":ids}))
        }
        "local.meaningAdd" => {
            let model = model(p)?;
            let vectors = vectors(&p["vectors"])?;
            let added = mail::add(db, account, model, &vectors).await.map_err(failed)?;
            Ok(json!({"added":added}))
        }
        "local.meaningDrop" => {
            let ids = identities(&p["ids"], mail::DROP_MOST)?;
            let dropped = mail::drop_ids(db, account, &ids).await.map_err(failed)?;
            Ok(json!({"dropped":dropped}))
        }
        "local.meaningForget" => {
            mail::forget(db, account).await.map_err(failed)?;
            Ok(Value::Null)
        }
        "local.meaningNearest" => nearest(db, account, p).await,
        // A pass over the account ended: nothing is held for one here, each answer is read afresh.
        "local.meaningSettle" => Ok(Value::Null),
        _ => Err(Failure::Refused("Unknown search by meaning method")),
    }
}

/// `local.meaningForget` with `except` in place of `account`: every set but those of the
/// accounts named let go (accounts removed while the store was closed); how many went.
async fn forget_except(db: &PGlite, p: &Value) -> Result<Value, Failure> {
    let names = p["except"].as_array().filter(|v| v.len() <= mail::KEPT_MOST).ok_or(Failure::Refused("Invalid accounts to keep"))?;
    let kept = names.iter().map(|v| v.as_str().filter(|a| fits_account(a)).map(str::to_owned)).collect::<Option<Vec<_>>>();
    let kept = kept.ok_or(Failure::Refused("Invalid account to keep"))?;
    let forgotten = mail::forget_except(db, &kept).await.map_err(|error| failure("local.meaningForget", &error))?;
    Ok(json!({"forgotten":forgotten}))
}

async fn nearest(db: &PGlite, account: &str, p: &Value) -> Result<Value, Failure> {
    let model = model(p)?;
    let query = parts(p["query"].as_str().ok_or(Failure::Refused("Invalid question vector"))?)?;
    let most = count(p, "most", mail::NEAREST_MOST)?;
    let least = p["least"].as_i64().and_then(|n| i32::try_from(n).ok()).ok_or(Failure::Refused("Invalid least likeness"))?;
    let among = match p.get("among") {
        None | Some(Value::Null) => None,
        Some(among) => Some(identities(among, mail::AMONG_MOST)?),
    };
    let ask = mail::Nearest { model, query: &query, most, least, among: among.as_deref() };
    let found = mail::nearest(db, account, &ask).await.map_err(|error| failure("local.meaningNearest", &error))?;
    Ok(json!({"count":found.count,"hits":found.hits}))
}

fn fits_account(account: &str) -> bool {
    (1..=mail::ACCOUNT_MOST).contains(&account.chars().count())
}

fn account(p: &Value) -> Result<&str, Failure> {
    p["account"].as_str().filter(|a| fits_account(a)).ok_or(Failure::Refused("Invalid account"))
}

fn model(p: &Value) -> Result<&str, Failure> {
    p["model"].as_str().filter(|m| (1..=mail::MODEL_MOST).contains(&m.len())).ok_or(Failure::Refused("Invalid model"))
}

/// A count asked for, at most `most`.
fn count(p: &Value, key: &str, most: usize) -> Result<usize, Failure> {
    p[key].as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n <= most).ok_or(Failure::Refused("Invalid count"))
}

/// Message identities, at most `most` of them.
fn identities(value: &Value, most: usize) -> Result<Vec<u64>, Failure> {
    let list = value.as_array().filter(|v| v.len() <= most).ok_or(Failure::Refused("Invalid identities"))?;
    list.iter().map(|v| v.as_u64().ok_or(Failure::Refused("Invalid identity"))).collect()
}

/// A vector's parts from their base64: 1 to [`mail::DIMS_MOST`] of them, each -127 to 127 (the
/// quantized parts' range, in which the store's likeness is exact).
fn parts(text: &str) -> Result<Vec<i8>, Failure> {
    if text.len() > PARTS_TEXT_MOST {
        return Err(Failure::Refused("A vector has at most 8192 parts"));
    }
    let bytes = STANDARD.decode(text).map_err(|_| Failure::Refused("Invalid vector encoding"))?;
    if bytes.is_empty() || bytes.len() > mail::DIMS_MOST {
        return Err(Failure::Refused("A vector has 1 to 8192 parts"));
    }
    let parts: Vec<i8> = bytes.into_iter().map(|b| i8::from_ne_bytes([b])).collect();
    if parts.contains(&i8::MIN) {
        return Err(Failure::Refused("A vector's parts are -127 to 127"));
    }
    if !unit_sized(&parts) {
        return Err(Failure::Refused("A vector is a unit vector's quantized parts"));
    }
    Ok(parts)
}

/// Whether `parts` can be a unit vector's quantized parts (`model::search::meaning::quantized`):
/// each part is 127 times the unit vector's, rounded, so the length is at most 127 and half a
/// unit for each part's rounding, `127 + √n / 2`. Guards the store's likeness being exact: two
/// such vectors' products, and every partial sum of them, stay under that length squared (some
/// 30,000 at 8192 parts), far below the 2^24 its floats hold exactly. Longer ones would be
/// compared, wrongly, without a word.
fn unit_sized(parts: &[i8]) -> bool {
    let squares: i64 = parts.iter().map(|p| i64::from(*p) * i64::from(*p)).sum();
    let most = 127.0 + (parts.len() as f64).sqrt() / 2.0;
    // Squares sum to at most 8192 × 127², exact in an f64.
    squares as f64 <= most * most
}

/// `[[identity, "base64"], …]`: at most [`ADD_MOST`], with at most [`ADD_TEXT_MOST`] of base64.
fn vectors(value: &Value) -> Result<Vec<(u64, Vec<i8>)>, Failure> {
    let list = value.as_array().filter(|v| v.len() <= ADD_MOST).ok_or(Failure::Refused("At most 64 vectors are added at once"))?;
    let mut text = 0usize;
    let mut out = Vec::with_capacity(list.len());
    for entry in list {
        let pair = entry.as_array().filter(|pair| pair.len() == 2).ok_or(Failure::Refused("Invalid vector"))?;
        let (Some(id), Some(encoded)) = (pair.first().and_then(Value::as_u64), pair.get(1).and_then(Value::as_str)) else {
            return Err(Failure::Refused("Invalid vector"));
        };
        text = text.saturating_add(encoded.len());
        if text > ADD_TEXT_MOST {
            return Err(Failure::Refused("At most 2 MiB of vectors are added at once"));
        }
        out.push((id, parts(encoded)?));
    }
    Ok(out)
}

/// What a store error comes to. Logged by its kind and the method, never its text, which can
/// hold a value.
fn failure(method: &str, error: &StoreError) -> Failure {
    match error {
        StoreError::Database { sqlstate, .. } if sqlstate == "53100" => Failure::Full,
        StoreError::Io(io) if io.kind() == std::io::ErrorKind::StorageFull => Failure::Full,
        StoreError::Closed | StoreError::PoolExhausted => Failure::Unavailable,
        StoreError::Database { .. } => {
            eprintln!("agent store: {method} failed in the database");
            Failure::Failed
        }
        _ => {
            eprintln!("agent store: {method} failed");
            Failure::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_come_back_from_their_base64_within_bounds() {
        let parts = [1i8, -89, 89, 0];
        let bytes: Vec<u8> = parts.iter().map(|p| p.to_ne_bytes()[0]).collect();
        assert_eq!(super::parts(&STANDARD.encode(&bytes)), Ok(parts.to_vec()));
        assert_eq!(super::parts(&STANDARD.encode([0x80u8])), Err(Failure::Refused("A vector's parts are -127 to 127")));
        assert!(super::parts("").is_err());
        assert!(super::parts("not base64!").is_err());
        assert!(super::parts(&STANDARD.encode(vec![1u8; mail::DIMS_MOST])).is_ok());
        assert!(super::parts(&STANDARD.encode(vec![1u8; mail::DIMS_MOST + 1])).is_err());
        // Longer than a unit vector's quantized parts can be: refused.
        assert_eq!(super::parts(&STANDARD.encode([127u8, 127])), Err(Failure::Refused("A vector is a unit vector's quantized parts")));
        assert!(super::parts(&STANDARD.encode([127u8, 0])).is_ok());
        assert!(super::parts(&"A".repeat(64 * 1024 * 1024)).is_err());
    }

    #[test]
    fn every_unit_vectors_quantized_parts_are_taken() {
        for dims in [1, 2, 3, 384, 768, 1536, 3072, mail::DIMS_MOST] {
            // Every part alike rounds up the most there is to round: the longest quantized vectors.
            let even = vec![1.0f32; dims];
            let longest = mailcraft_model::search::meaning::quantized(&even).unwrap_or_default();
            assert!(unit_sized(&longest), "{dims}");
            let skewed: Vec<f32> = (0..dims).map(|n| if n == 0 { 50.0 } else { 0.4 }).collect();
            assert!(unit_sized(&mailcraft_model::search::meaning::quantized(&skewed).unwrap_or_default()), "{dims}");
        }
        assert!(!unit_sized(&[127; 100]));
    }

    #[test]
    fn a_full_disk_and_a_closed_store_are_told_apart_from_a_failure() {
        let database = |code: &str| StoreError::Database { sqlstate: code.into(), message: String::new(), detail: None, hint: None };
        assert_eq!(failure("m", &database("53100")), Failure::Full);
        assert_eq!(failure("m", &StoreError::Io(std::io::ErrorKind::StorageFull.into())), Failure::Full);
        assert_eq!(failure("m", &StoreError::Closed), Failure::Unavailable);
        assert_eq!(failure("m", &StoreError::PoolExhausted), Failure::Unavailable);
        assert_eq!(failure("m", &database("42P01")), Failure::Failed);
        assert_eq!(failure("m", &StoreError::Protocol("x".into())), Failure::Failed);
    }
}
