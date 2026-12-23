//! The records of the documents MailCraft indexed in the folders the person granted its AI
//! (fork issue 213): each one's folder, its path inside it, its source and the item's id there,
//! its dates, size, hash and kind. Never what a document says: its text stays in MailCraft's own
//! index, which is the one searched; this is a copy the window keeps whole, one batch at a time
//! (`local.documents`), letting go of everything at its first batch after a start.
//!
//! The table is in the `documents` schema (`schema.sql`), which grants nothing to PUBLIC, so a
//! scratch role reads none of it, and is never in the store's own backup: the window makes it
//! again from its index. Every value is a bound parameter, checked here before the store is
//! asked.
use pglite::{Error, PGlite, Transaction};

/// The most writes one [`apply`] takes.
pub const WRITES_MOST: usize = 64;
/// The most records kept: the index they're copied from holds no more.
pub const RECORDS_MOST: i64 = 5_000;
/// The longest path inside a folder, source and item id, in characters.
pub const PATH_MOST: usize = 512;
pub const SOURCE_MOST: usize = 80;
pub const ITEM_MOST: usize = 120;
/// The kinds a document is, as the index names them.
pub const KINDS: [&str; 7] = ["text", "pdf", "office", "picture", "scan", "unread", "other"];

/// A document's record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// What MailCraft's tools call it: `s` and ten hex digits.
    pub id: String,
    /// The id of the folder granted it's in.
    pub folder: String,
    /// Its path inside the folder, `/` between names.
    pub path: String,
    /// The source's slug (`postscan-mail`; `folder` for a file found there), its name as given,
    /// and the item's id there (empty: none).
    pub source: String,
    pub source_name: String,
    pub source_id: String,
    /// The item's own day, the file's size and last change, and when it was indexed.
    pub date: i64,
    pub size: i64,
    pub modified: i64,
    pub indexed: i64,
    pub hash: String,
    pub kind: String,
    pub pages: Option<i32>,
    pub cut: bool,
}

/// One change to the records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// Every record let go: what follows is all there is.
    Reset,
    /// A record kept, in place of the one with its id (or at its folder and path).
    Put(Box<Record>),
    /// The record with this id let go.
    Drop(String),
}

fn refused(why: &str) -> Error {
    Error::Protocol(why.into())
}

/// Whether `id` is a document's: `s` and ten hex digits.
pub fn id_ok(id: &str) -> bool {
    id.len() == 11 && id.starts_with('s') && id.chars().skip(1).all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn check(r: &Record) -> Result<(), Error> {
    let chars = |s: &str| s.chars().count();
    let path_ok = !r.path.is_empty()
        && chars(&r.path) <= PATH_MOST
        && !r.path.split('/').any(|part| part.is_empty() || part == "." || part == "..")
        && !r.path.chars().any(|c| c.is_control() || c == '\\');
    let whole = id_ok(&r.id)
        && (1..=64).contains(&chars(&r.folder))
        && path_ok
        && chars(&r.source) <= SOURCE_MOST
        && chars(&r.source_name) <= SOURCE_MOST
        && chars(&r.source_id) <= ITEM_MOST
        && r.size >= 0
        && r.hash.len() <= 64
        && KINDS.contains(&r.kind.as_str())
        && r.pages.is_none_or(|n| n >= 0);
    if whole { Ok(()) } else { Err(refused("a document's record is out of bounds")) }
}

async fn put(tx: &Transaction<'_>, r: &Record) -> Result<(), Error> {
    check(r)?;
    // The same file under another id (never, as ids are made; a record from a build that made
    // them otherwise) gives way to this one.
    tx.query("DELETE FROM documents.records WHERE folder=$1 AND path=$2 AND id<>$3", &[&r.folder, &r.path, &r.id]).await?;
    tx.query(
        "INSERT INTO documents.records(id, folder, path, source, source_name, source_id, item_date, size, modified, indexed, hash, kind, pages, cut)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
         ON CONFLICT (id) DO UPDATE SET folder=EXCLUDED.folder, path=EXCLUDED.path, source=EXCLUDED.source, source_name=EXCLUDED.source_name,
             source_id=EXCLUDED.source_id, item_date=EXCLUDED.item_date, size=EXCLUDED.size, modified=EXCLUDED.modified, indexed=EXCLUDED.indexed,
             hash=EXCLUDED.hash, kind=EXCLUDED.kind, pages=EXCLUDED.pages, cut=EXCLUDED.cut",
        &[
            &r.id,
            &r.folder,
            &r.path,
            &r.source,
            &r.source_name,
            &r.source_id,
            &r.date,
            &r.size,
            &r.modified,
            &r.indexed,
            &r.hash,
            &r.kind,
            &r.pages,
            &r.cut,
        ],
    )
    .await?;
    Ok(())
}

/// How many records are kept.
async fn count_in(tx: &Transaction<'_>) -> Result<i64, Error> {
    let rows = tx.query("SELECT count(*) FROM documents.records", &[]).await?;
    rows.first().ok_or_else(|| refused("the store answered no count"))?.get::<i64>(0)
}

/// `writes` made, all or none: how many records are kept after. Refused past [`WRITES_MOST`]
/// writes, a record out of bounds, or more than [`RECORDS_MOST`] kept.
pub async fn apply(db: &PGlite, writes: &[Write]) -> Result<u64, Error> {
    if writes.len() > WRITES_MOST {
        return Err(refused("too many changes to the documents' records at once"));
    }
    let tx = db.transaction().await?;
    for write in writes {
        match write {
            Write::Reset => {
                tx.exec("DELETE FROM documents.records").await?;
            }
            Write::Put(record) => put(&tx, record).await?,
            Write::Drop(id) => {
                if !id_ok(id) {
                    return Err(refused("not a document's id"));
                }
                tx.query("DELETE FROM documents.records WHERE id=$1", &[id]).await?;
            }
        }
    }
    let kept = count_in(&tx).await?;
    if kept > RECORDS_MOST {
        return Err(refused("more documents' records than are kept"));
    }
    tx.commit().await?;
    u64::try_from(kept).map_err(|_| refused("the store answered a negative count"))
}

const COLUMNS: &str = "id, folder, path, source, source_name, source_id, item_date, size, modified, indexed, hash, kind, pages, cut";

fn record_of(row: &pglite::Row) -> Result<Record, Error> {
    Ok(Record {
        id: row.get::<String>(0)?,
        folder: row.get::<String>(1)?,
        path: row.get::<String>(2)?,
        source: row.get::<String>(3)?,
        source_name: row.get::<String>(4)?,
        source_id: row.get::<String>(5)?,
        date: row.get::<i64>(6)?,
        size: row.get::<i64>(7)?,
        modified: row.get::<i64>(8)?,
        indexed: row.get::<i64>(9)?,
        hash: row.get::<String>(10)?,
        kind: row.get::<String>(11)?,
        pages: row.get::<Option<i32>>(12)?,
        cut: row.get::<bool>(13)?,
    })
}

/// The records from source `source` (its slug), of the item with id `item` there when given:
/// the newest first, at most `most` (and at most [`RECORDS_MOST`]).
pub async fn by_source(db: &PGlite, source: &str, item: Option<&str>, most: usize) -> Result<Vec<Record>, Error> {
    let most = i64::try_from(most).unwrap_or(RECORDS_MOST).clamp(0, RECORDS_MOST);
    let rows = match item {
        Some(item) => {
            let sql = format!("SELECT {COLUMNS} FROM documents.records WHERE source=$1 AND source_id=$2 ORDER BY item_date DESC, id LIMIT $3");
            crate::query(db, &sql, &[&source, &item, &most]).await?
        }
        None => {
            let sql = format!("SELECT {COLUMNS} FROM documents.records WHERE source=$1 ORDER BY item_date DESC, id LIMIT $2");
            crate::query(db, &sql, &[&source, &most]).await?
        }
    };
    rows.iter().map(record_of).collect()
}

/// How many records are kept.
pub async fn count(db: &PGlite) -> Result<u64, Error> {
    let rows = crate::query(db, "SELECT count(*) FROM documents.records", &[]).await?;
    let n = rows.first().ok_or_else(|| refused("the store answered no count"))?.get::<i64>(0)?;
    u64::try_from(n).map_err(|_| refused("the store answered a negative count"))
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "tests.rs"]
mod tests;
