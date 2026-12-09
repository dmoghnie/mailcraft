//! Search by meaning's vectors, one set an account, made by one model: the net layer's pass
//! keeps them here (through the desktop methods) where the app has a store, instead of in files
//! beside the word index. A message is named by its identity (`mailcraft_store`'s
//! `meaning_identity`, a u64), its vector by its quantized parts (`model::search::meaning`).
//!
//! The tables are in the `mail` schema (`schema.sql`), which grants nothing to PUBLIC, and never
//! in the store's own backup (a copy of its database files holds them). Only integers read from the database are ever put into SQL text; everything else
//! is a bound parameter. What the database answers is checked as any answer from elsewhere is.
use pglite::{Error, PGlite, Transaction};

#[path = "nearest.rs"]
mod nearest;
pub use nearest::{AMONG_MOST, Found, NEAREST_MOST, Nearest, nearest};

/// The most parts a vector has.
pub const DIMS_MOST: usize = 8192;
/// The longest model name (its server and name), in bytes.
pub const MODEL_MOST: usize = 4096;
/// The longest account key, in characters.
pub const ACCOUNT_MOST: usize = 256;
/// The most vectors one [`add`] takes.
pub const ADD_MOST: usize = 512;
/// The longest page [`known`] answers.
pub const KNOWN_MOST: usize = 20_000;
/// The most identities one [`drop_ids`] takes.
pub const DROP_MOST: usize = 5_000;
/// The most accounts [`forget_except`] keeps.
pub const KEPT_MOST: usize = 1_024;

/// An account's set, in short: none, the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeaningSet {
    /// The model that made the vectors (its server and name): empty when there are none.
    pub model: String,
    /// How many parts each has: 0 when there are none.
    pub dims: usize,
    /// How many messages have one.
    pub count: u64,
}

const TOP_BIT: u64 = 1 << 63;

/// A message's identity as stored: the top bit flipped, so bigint order is u64 order.
pub(crate) fn key(identity: u64) -> i64 {
    i64::from_ne_bytes((identity ^ TOP_BIT).to_ne_bytes())
}

/// A stored key back to the message's identity.
pub(crate) fn identity(key: i64) -> u64 {
    u64::from_ne_bytes(key.to_ne_bytes()) ^ TOP_BIT
}

/// The parts as pgvector reads them: `[1,-2,3]`.
pub(crate) fn text(parts: &[i8]) -> String {
    let mut out = String::with_capacity(parts.len().saturating_mul(5).saturating_add(2));
    out.push('[');
    for (n, part) in parts.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        out.push_str(&part.to_string());
    }
    out.push(']');
    out
}

fn refused(why: &str) -> Error {
    Error::Protocol(why.into())
}

pub(crate) fn check_account(account: &str) -> Result<(), Error> {
    let chars = account.chars().count();
    if chars == 0 || chars > ACCOUNT_MOST {
        return Err(refused("an account key must have 1 to 256 characters"));
    }
    Ok(())
}

pub(crate) fn check_model(model: &str) -> Result<(), Error> {
    if model.is_empty() || model.len() > MODEL_MOST {
        return Err(refused("a model name must have 1 to 4096 bytes"));
    }
    Ok(())
}

/// A count from the database, which can't be negative.
pub(crate) fn count_of(value: i64) -> Result<u64, Error> {
    u64::try_from(value).map_err(|_| refused("the store answered a negative count"))
}

/// The account's set: its id, model and dims, locked for a change where `lock`.
pub(crate) async fn set_of(tx: &Transaction<'_>, account: &str, lock: bool) -> Result<Option<(i32, String, usize)>, Error> {
    let sql = if lock {
        "SELECT id, model, dims FROM mail.meaning_sets WHERE account=$1 FOR UPDATE"
    } else {
        "SELECT id, model, dims FROM mail.meaning_sets WHERE account=$1"
    };
    let rows = tx.query(sql, &[&account]).await?;
    let Some(row) = rows.first() else { return Ok(None) };
    let dims = usize::try_from(row.get::<i32>(2)?).ok().filter(|d| (1..=DIMS_MOST).contains(d));
    let dims = dims.ok_or_else(|| refused("the store answered a set of no length"))?;
    Ok(Some((row.get::<i32>(0)?, row.get::<String>(1)?, dims)))
}

/// How many vectors set `id` holds.
pub(crate) async fn count_in(tx: &Transaction<'_>, id: i32) -> Result<u64, Error> {
    let rows = tx.query("SELECT count(*) FROM mail.meanings WHERE set_id=$1", &[&id]).await?;
    count_of(rows.first().ok_or_else(|| refused("the store answered no count"))?.get::<i64>(0)?)
}

/// The account's set, in short.
pub async fn state(db: &PGlite, account: &str) -> Result<MeaningSet, Error> {
    check_account(account)?;
    let tx = db.transaction().await?;
    let state = match set_of(&tx, account, false).await? {
        Some((id, model, dims)) => MeaningSet { model, dims, count: count_in(&tx, id).await? },
        None => MeaningSet::default(),
    };
    tx.commit().await?;
    Ok(state)
}

/// The identities of the messages with a vector, smallest first: at most `most` (and at most
/// [`KNOWN_MOST`]), each above `after` (from the start, none). An empty page is the end.
pub async fn known(db: &PGlite, account: &str, after: Option<u64>, most: usize) -> Result<Vec<u64>, Error> {
    check_account(account)?;
    let most = most.min(KNOWN_MOST);
    if most == 0 {
        return Ok(Vec::new());
    }
    let limit = i64::try_from(most).map_err(|_| refused("too many asked"))?;
    let after = after.map(key);
    let rows = crate::query(
        db,
        "SELECT m.identity FROM mail.meanings m JOIN mail.meaning_sets s ON s.id=m.set_id
         WHERE s.account=$1 AND ($2::bigint IS NULL OR m.identity>$2) ORDER BY m.identity LIMIT $3",
        &[&account, &after, &limit],
    )
    .await?;
    let mut page = rows.iter().map(|row| Ok(identity(row.get::<i64>(0)?))).collect::<Result<Vec<_>, Error>>()?;
    // A store's answer: never longer than asked, in order, past `after`.
    page.truncate(most);
    if page.windows(2).any(|w| w.first() >= w.get(1)) || page.first().is_some_and(|f| after.is_some_and(|a| key(*f) <= a)) {
        return Err(refused("the store answered identities out of order"));
    }
    Ok(page)
}

/// Vectors `model` made, kept, and how many were new. Another model's set, or one whose vectors
/// have another length than these (the first of them with 1 to [`DIMS_MOST`] parts), is
/// replaced; a vector of another length than that, or of a message that has one, is passed
/// over. All in one transaction: a failure keeps none of them.
pub async fn add(db: &PGlite, account: &str, model: &str, vectors: &[(u64, Vec<i8>)]) -> Result<u64, Error> {
    check_account(account)?;
    check_model(model)?;
    if vectors.len() > ADD_MOST {
        return Err(refused("at most 512 vectors are added at once"));
    }
    let Some(dims) = vectors.iter().map(|(_, v)| v.len()).find(|d| (1..=DIMS_MOST).contains(d)) else {
        return Ok(0);
    };
    let dims_sql = i32::try_from(dims).map_err(|_| refused("too many parts"))?;
    let (keys, texts): (Vec<i64>, Vec<String>) = vectors.iter().filter(|(_, v)| v.len() == dims).map(|(id, v)| (key(*id), text(v))).unzip();
    let tx = db.transaction().await?;
    let id = match set_of(&tx, account, true).await? {
        Some((id, was, was_dims)) if was == model && was_dims == dims => id,
        Some((id, _, _)) => {
            // Another model's, or of another length: none of them can be searched with these.
            tx.query("DELETE FROM mail.meanings WHERE set_id=$1", &[&id]).await?;
            tx.query("UPDATE mail.meaning_sets SET model=$2, dims=$3 WHERE id=$1", &[&id, &model, &dims_sql]).await?;
            id
        }
        None => {
            let rows = tx
                .query("INSERT INTO mail.meaning_sets(account, model, dims) VALUES ($1,$2,$3) RETURNING id", &[&account, &model, &dims_sql])
                .await?;
            rows.first().ok_or_else(|| refused("the store made no set"))?.get::<i32>(0)?
        }
    };
    let rows = tx
        .query(
            "WITH added AS (INSERT INTO mail.meanings(set_id, identity, embedding)
                SELECT $1, t.k, t.e::halfvec FROM unnest($2::bigint[], $3::text[]) AS t(k, e)
                ON CONFLICT DO NOTHING RETURNING 1)
             SELECT count(*) FROM added",
            &[&id, &keys, &texts],
        )
        .await?;
    let added = count_of(rows.first().ok_or_else(|| refused("the store answered no count"))?.get::<i64>(0)?)?;
    tx.commit().await?;
    Ok(added)
}

/// The vectors of messages gone let go, at most [`DROP_MOST`] at once; how many went.
pub async fn drop_ids(db: &PGlite, account: &str, ids: &[u64]) -> Result<u64, Error> {
    check_account(account)?;
    if ids.len() > DROP_MOST {
        return Err(refused("at most 5000 vectors are dropped at once"));
    }
    if ids.is_empty() {
        return Ok(0);
    }
    let keys: Vec<i64> = ids.iter().copied().map(key).collect();
    let rows = crate::query(
        db,
        "WITH gone AS (DELETE FROM mail.meanings WHERE set_id=(SELECT id FROM mail.meaning_sets WHERE account=$1)
            AND identity=ANY($2::bigint[]) RETURNING 1)
         SELECT count(*) FROM gone",
        &[&account, &keys],
    )
    .await?;
    count_of(rows.first().ok_or_else(|| refused("the store answered no count"))?.get::<i64>(0)?)
}

/// The account's vectors gone (the account removed, the person's ask).
pub async fn forget(db: &PGlite, account: &str) -> Result<(), Error> {
    check_account(account)?;
    crate::query(db, "DELETE FROM mail.meaning_sets WHERE account=$1", &[&account]).await?;
    Ok(())
}

/// Every set but those of `accounts` gone (accounts removed while the store was closed); how many
/// went. None given: all of them.
pub async fn forget_except(db: &PGlite, accounts: &[String]) -> Result<u64, Error> {
    if accounts.len() > KEPT_MOST {
        return Err(refused("too many accounts to keep"));
    }
    for account in accounts {
        check_account(account)?;
    }
    let rows = crate::query(
        db,
        "WITH gone AS (DELETE FROM mail.meaning_sets WHERE NOT (account=ANY($1::text[])) RETURNING 1) SELECT count(*) FROM gone",
        &[&accounts],
    )
    .await?;
    count_of(rows.first().ok_or_else(|| refused("the store answered no count"))?.get::<i64>(0)?)
}
