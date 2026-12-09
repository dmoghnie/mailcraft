//! A collection past [`INDEXED_MIN_ROWS`] is answered by its HNSW graph, and the graph finds
//! what the exact search finds.
use super::fixture::{self, Rng};
use super::{EXACT, INDEXED_MIN_ROWS, Path, indexed_sql, traced};

const DIMS: usize = 384;
const LIMIT: usize = 8;
/// Distances this close at the cutoff count as a tie: pgvector sums in `f32`, the check in `f64`.
const TIE: f64 = 1e-4;

#[test]
fn a_large_collection_is_answered_by_its_graph_as_the_exact_search_answers_it() -> Result<(), Box<dyn std::error::Error>> {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = crate::open(&folder.path().join("db")).await?;
        let session = crate::start_session(&db, "owner").await?;
        // Distinct vectors, four times the threshold, in topics of about 32.
        let vectors = fixture::clustered(79, usize::try_from(INDEXED_MIN_ROWS)? * 4, DIMS, 64, 0.3);
        let ids = fixture::store(&db, session, "main", &vectors).await?;
        // Until the table is analyzed (autovacuum's job, on its next round after many rows come)
        // the planner takes it for one row and sorts the session's rows instead of walking the graph.
        db.exec("ANALYZE agent_memories").await?;
        let mut rng = Rng::new(7);
        let mut asked = 0;
        for _ in 0..200 {
            if asked == 20 {
                break;
            }
            let at = rng.below(vectors.len());
            let query = fixture::near(&mut rng, &vectors[at], 0.05);
            let mut by_distance: Vec<(f64, i64)> = vectors.iter().zip(&ids).map(|(v, id)| (fixture::distance(&query, v), *id)).collect();
            by_distance.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            // No tie at the cutoff: the closest eight are the same whichever order ties take.
            if by_distance[LIMIT].0 - by_distance[LIMIT - 1].0 < TIE {
                continue;
            }
            asked += 1;
            let expected: Vec<i64> = by_distance.iter().take(LIMIT).map(|d| d.1).collect();
            let (found, path) = traced(&db, "owner", session, "main", &query, LIMIT as u8).await?;
            assert_eq!(path, Path::Indexed, "the graph answered question {asked}");
            assert_eq!(found.iter().map(|f| f.0).collect::<Vec<_>>(), expected, "question {asked}");
            let literal = crate::memory::vector(&query)?;
            let params: &[&(dyn pglite::ToSql + Sync)] = &[&"owner", &session, &"main", &literal, &(LIMIT as i64)];
            let tx = db.transaction().await?;
            let exact = tx.query(EXACT, params).await?;
            // The graph's query scans the graph: an exact scan under its name would pass the rest.
            let plan = tx.query(&format!("EXPLAIN {}", indexed_sql(DIMS)), params).await?;
            tx.commit().await?;
            assert_eq!(exact.iter().map(|r| r.get::<i64>(0)).collect::<Result<Vec<_>, _>>()?, expected);
            let plan = plan.iter().map(|r| r.get::<String>(0)).collect::<Result<Vec<_>, _>>()?.join("\n");
            assert!(plan.contains("Index Scan using agent_memories_cosine_384"), "{plan}");
        }
        assert_eq!(asked, 20, "enough questions without a tie at the cutoff");
        db.close().await?;
        Ok(())
    })
}
