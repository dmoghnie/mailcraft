//! Keep small collections exact. Large collections can use pgvector's cosine HNSW indexes.
use super::{Error, PGlite};
use pglite::ToSql;

// A tiny scoped collection is cheaper to sort. Remembering more dimensions is always supported.
const INDEXED_MIN_ROWS: i64 = 512;
const EXACT: &str = "SELECT m.id, m.body FROM agent_memories m JOIN agent_sessions s ON s.id=m.session_id
    WHERE s.owner=$1 AND s.id=$2 AND m.model=$3 AND vector_dims(m.embedding)=vector_dims($4::text::vector)
    ORDER BY m.embedding <=> $4::text::vector, m.id LIMIT $5";

pub(super) async fn search(db: &PGlite, owner: &str, session: i64, model: &str, values: &[f32], limit: u8) -> Result<Vec<(i64, String)>, Error> {
    let embedding = super::vector(values)?;
    let count = i64::from(limit);
    let params: &[&(dyn ToSql + Sync)] = &[&owner, &session, &model, &embedding, &count];
    let dims = values.len();
    let tx = db.transaction().await?;
    let mut result = None;
    if matches!(dims, 32 | 384 | 768 | 1024 | 1536) && (1..=16).contains(&limit) {
        // Inspect at most 1,024 rows from this session and model. A model that changed
        // dimensions may have too few matching rows in the sample; exact search remains available.
        let size = tx
            .query(
                "SELECT EXISTS(SELECT 1 FROM (
                SELECT vector_dims(m.embedding) AS dims FROM agent_memories m
                WHERE m.session_id=$2 AND m.model=$3 AND EXISTS(SELECT 1 FROM agent_sessions WHERE id=$2 AND owner=$1)
                LIMIT 1024) sample WHERE dims=$4 OFFSET $5 LIMIT 1)",
                &[&owner, &session, &model, &(dims as i32), &(INDEXED_MIN_ROWS - 1)],
            )
            .await?;
        if size.first().map(|row| row.get::<bool>(0)).transpose()? == Some(true) && ensure_index(&tx, dims).await? {
            let sql = indexed_sql(dims);
            let rows = tx.query(&sql, params).await?;
            // A sparse session/model filter may exhaust the graph search. A distance tie
            // at the candidate boundary also needs all tied IDs for the established tie-break.
            if rows.len() == usize::from(limit) && rows.last().map(|r| r.get::<bool>(2)).transpose()? == Some(false) {
                result = Some(rows);
            }
        }
    }
    let rows = match result {
        Some(rows) => rows,
        None => tx.query(EXACT, params).await?,
    };
    tx.commit().await?;
    rows.iter().map(|r| Ok((r.get(0)?, r.get(1)?))).collect()
}

// Build the optional graph on its first large authorized search. A failed build, including a
// full disk, must leave exact reads and unrelated mailbox operations available. Active writers
// take priority. New writers can wait until a successful build of this dimension finishes.
async fn ensure_index(tx: &pglite::Transaction<'_>, dims: usize) -> Result<bool, Error> {
    let name = format!("agent_memories_cosine_{dims}");
    let check = tx.query("SELECT to_regclass($1::text) IS NOT NULL", &[&name]).await?;
    if check.first().map(|r| r.get::<bool>(0)).transpose()? == Some(true) {
        return Ok(true);
    }
    tx.exec("SAVEPOINT memory_index").await?;
    let create = format!(
        "CREATE INDEX IF NOT EXISTS {name} ON agent_memories USING hnsw ((embedding::vector({dims})) vector_cosine_ops) WHERE vector_dims(embedding)={dims}"
    );
    let attempt = async {
        tx.exec("LOCK TABLE agent_memories IN SHARE ROW EXCLUSIVE MODE NOWAIT").await?;
        tx.exec(&create).await
    }
    .await;
    if attempt.is_err() {
        tx.exec("ROLLBACK TO SAVEPOINT memory_index").await?;
    }
    tx.exec("RELEASE SAVEPOINT memory_index").await?;
    Ok(attempt.is_ok())
}

fn indexed_sql(dims: usize) -> String {
    // The expression and predicate must match the dimension-specific partial index exactly.
    // Only an allowlisted numeric dimension is interpolated. Owner, session, model and vector are bound.
    format!(
        "WITH candidates AS MATERIALIZED (
        SELECT m.id,m.embedding::vector({dims}) <=> $4::text::vector({dims}) AS distance
        FROM agent_memories m
        WHERE m.session_id=$2 AND m.model=$3 AND vector_dims(m.embedding)={dims}
            AND EXISTS(SELECT 1 FROM agent_sessions WHERE id=$2 AND owner=$1)
        ORDER BY m.embedding::vector({dims}) <=> $4::text::vector({dims}) LIMIT 32
    ), best AS (SELECT id,distance FROM candidates ORDER BY distance,id LIMIT $5)
    SELECT m.id,m.body,b.distance=(SELECT max(distance) FROM candidates)
    FROM best b JOIN agent_memories m ON m.id=b.id ORDER BY b.distance,b.id"
    )
}
