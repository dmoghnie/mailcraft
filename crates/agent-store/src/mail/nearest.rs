//! The messages likest a question, exact: every vector of the set (or of those asked about) is
//! compared. The parts are stored as they are, so pgvector's inner product of two vectors is the
//! sum of the parts' products, integers of at most 16,129 whose partial sums stay far below
//! 2^24, which its floats hold exactly: `-(embedding <#> q)` is `model::search::meaning::likeness`
//! to the unit, and the hits are the file index's.
use super::{DIMS_MOST, check_account, check_model, count_in, identity, key, refused, set_of, text};
use pglite::{Error, PGlite};

/// The most hits one search answers.
pub const NEAREST_MOST: usize = 1_000;
/// The most messages one search may be limited to.
pub const AMONG_MOST: usize = 20_000;

/// A search of an account's vectors for the messages likest a question's.
#[derive(Clone, Copy, Debug)]
pub struct Nearest<'a> {
    /// The model that made the question's vector (its server and name).
    pub model: &'a str,
    pub query: &'a [i8],
    /// How many are wanted at most, up to [`NEAREST_MOST`]: none, the count alone.
    pub most: usize,
    /// The least alike one is kept.
    pub least: i32,
    /// The messages searched, by identity, at most [`AMONG_MOST`]: none, all the account's.
    pub among: Option<&'a [u64]>,
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// How many vectors the asked model made the account has: none where its are another model's.
    pub count: u64,
    /// The likest messages, by identity with how alike, likest first, ties smallest identity first.
    pub hits: Vec<(u64, i32)>,
}

/// Likest first, then by identity (stored so its bigint order is u64 order). Only `$`-bound
/// values: the set's id, the question, those searched among, the least likeness and the count.
const LIKEST: &str = "SELECT identity, -(embedding <#> $2::text::halfvec) FROM mail.meanings
    WHERE set_id=$1 AND ($3::bigint[] IS NULL OR identity=ANY($3::bigint[])) AND (embedding <#> $2::text::halfvec) <= $4
    ORDER BY embedding <#> $2::text::halfvec, identity LIMIT $5";

/// The messages likest `ask`'s question in the account's vectors, and how many it has: none found
/// where they're another model's or of another length.
pub async fn nearest(db: &PGlite, account: &str, ask: &Nearest<'_>) -> Result<Found, Error> {
    check_account(account)?;
    check_model(ask.model)?;
    if ask.query.is_empty() || ask.query.len() > DIMS_MOST {
        return Err(refused("a question has 1 to 8192 parts"));
    }
    if ask.most > NEAREST_MOST {
        return Err(refused("at most 1000 hits are asked for"));
    }
    if ask.among.is_some_and(|among| among.len() > AMONG_MOST) {
        return Err(refused("a search is limited to at most 20000 messages"));
    }
    let tx = db.transaction().await?;
    let Some((id, model, dims)) = set_of(&tx, account, false).await? else {
        tx.commit().await?;
        return Ok(Found::default());
    };
    if model != ask.model {
        tx.commit().await?;
        return Ok(Found::default());
    }
    let count = count_in(&tx, id).await?;
    if dims != ask.query.len() || ask.most == 0 || ask.among.is_some_and(<[u64]>::is_empty) {
        tx.commit().await?;
        return Ok(Found { count, hits: Vec::new() });
    }
    let question = text(ask.query);
    let among: Option<Vec<i64>> = ask.among.map(|among| among.iter().copied().map(key).collect());
    let farthest = -f64::from(ask.least);
    let most = i64::try_from(ask.most).map_err(|_| refused("too many asked"))?;
    let rows = tx.query(LIKEST, &[&id, &question, &among, &farthest, &most]).await?;
    tx.commit().await?;
    let mut hits = Vec::with_capacity(rows.len().min(ask.most));
    for row in rows.iter().take(ask.most) {
        let found = identity(row.get::<i64>(0)?);
        let likeness = whole(row.get::<f64>(1)?).ok_or_else(|| refused("the store answered a likeness that isn't whole"))?;
        hits.push((found, likeness));
    }
    Ok(Found { count, hits })
}

/// A likeness the store answered, which is a whole number in range.
fn whole(value: f64) -> Option<i32> {
    if !value.is_finite() || value.fract() != 0.0 || value < f64::from(i32::MIN) || value > f64::from(i32::MAX) {
        return None;
    }
    // In range and whole, so exact.
    Some(value as i32)
}

#[cfg(test)]
mod tests {
    use super::whole;

    #[test]
    fn only_a_whole_likeness_in_range_is_taken() {
        assert_eq!(whole(16_129.0), Some(16_129));
        assert_eq!(whole(-3.0), Some(-3));
        assert_eq!(whole(0.5), None);
        assert_eq!(whole(f64::NAN), None);
        assert_eq!(whole(f64::INFINITY), None);
        assert_eq!(whole(1e12), None);
    }
}
