//! How long the graph, the exact search and the mail's file meaning index (`mailcraft-store`'s
//! `Meanings`) take on the same vectors, and how much of the exact answer each finds. A
//! measurement, run by hand in release:
//! `cargo test --release -p mailcraft-agent-store -- --ignored nearest_against_the_meaning_files --nocapture`
use std::time::{Duration, Instant};

use mailcraft_model::search::meaning::quantized;
use mailcraft_store::Store;
use mailcraft_store::search::Meanings;

use super::fixture::{self, Rng};
use super::{EXACT, Path, traced};

/// What a search asks for. The file index is asked for as many.
const LIMIT: u8 = 10;
const QUERIES: usize = 50;
/// Rows and dimensions: about the threshold, then a mailbox's worth and a large one's.
const SETS: &[(usize, usize)] = &[(512, 384), (2_048, 384), (10_000, 384), (10_000, 768), (50_000, 384), (50_000, 768)];

#[test]
#[ignore = "a measurement, run by hand in release"]
fn nearest_against_the_meaning_files() -> Result<(), Box<dyn std::error::Error>> {
    println!("sample mailbox: no vectors to measure (its messages have none until an embedding model makes them)");
    println!("rows dims | stored s graph built s | median ms exact graph file | recall@{LIMIT} graph file | exact answers | graph planned");
    for &(rows, dims) in SETS {
        pollster::block_on(measure(rows, dims))?;
    }
    Ok(())
}

async fn measure(rows: usize, dims: usize) -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let db = crate::open(&folder.path().join("db")).await?;
    let session = crate::start_session(&db, "owner").await?;
    // Topics of about 50 messages, loosely: closer to mail than vectors spread evenly.
    let vectors = fixture::clustered(rows as u64, rows, dims, rows / 50, 0.6);
    let began = Instant::now();
    let ids = fixture::store(&db, session, "main", &vectors).await?;
    let stored = began.elapsed();
    let mut files = Meanings::default();
    let store = Store::memory();
    let quantized_all = vectors.iter().enumerate().filter_map(|(n, v)| Some((n as u64, quantized(v)?))).collect();
    files.add(&store, "a1", "main", quantized_all)?;
    // The first large search builds the graph.
    let mut rng = Rng::new(dims as u64);
    let began = Instant::now();
    traced(&db, "owner", session, "main", &vectors[0], LIMIT).await?;
    let built = began.elapsed();
    // As autovacuum leaves it: without statistics the planner sorts the session's rows instead.
    db.exec("ANALYZE agent_memories").await?;
    let literal = crate::memory::vector(&vectors[0])?;
    let params: &[&(dyn pglite::ToSql + Sync)] = &[&"owner", &session, &"main", &literal, &i64::from(LIMIT)];
    let tx = db.transaction().await?;
    let plan = tx.query(&format!("EXPLAIN {}", super::indexed_sql(dims)), params).await?;
    tx.commit().await?;
    let walks =
        plan.iter().filter_map(|r| r.get::<String>(0).ok()).any(|line| line.contains(&format!("Index Scan using agent_memories_cosine_{dims}")));
    let (mut exact_t, mut graph_t, mut file_t) = (Vec::new(), Vec::new(), Vec::new());
    let (mut graph_hits, mut file_hits, mut exact_answers) = (0, 0, 0);
    for _ in 0..QUERIES {
        let at = rng.below(vectors.len());
        let query = fixture::near(&mut rng, &vectors[at], 0.3);
        let literal = crate::memory::vector(&query)?;
        let params: &[&(dyn pglite::ToSql + Sync)] = &[&"owner", &session, &"main", &literal, &i64::from(LIMIT)];
        let began = Instant::now();
        let tx = db.transaction().await?;
        let exact = tx.query(EXACT, params).await?;
        tx.commit().await?;
        exact_t.push(began.elapsed());
        let exact: Vec<i64> = exact.iter().map(|r| r.get::<i64>(0)).collect::<Result<_, _>>()?;
        let began = Instant::now();
        let (graph, path) = traced(&db, "owner", session, "main", &query, LIMIT).await?;
        graph_t.push(began.elapsed());
        exact_answers += usize::from(path == Path::Exact);
        graph_hits += graph.iter().filter(|g| exact.contains(&g.0)).count();
        let q = quantized(&query).ok_or("a query vector")?;
        let began = Instant::now();
        let file = files.nearest(&q, usize::from(LIMIT), i32::MIN);
        file_t.push(began.elapsed());
        file_hits += file.iter().filter(|f| ids.get(f.0 as usize).is_some_and(|id| exact.contains(id))).count();
    }
    let recall = |hits: usize| hits as f64 / (QUERIES * usize::from(LIMIT)) as f64;
    println!(
        "{rows} {dims} | {:.1} {:.1} | {:.2} {:.2} {:.2} | {:.3} {:.3} | {exact_answers}/{QUERIES} | {walks}",
        stored.as_secs_f64(),
        built.as_secs_f64(),
        median(&mut exact_t),
        median(&mut graph_t),
        median(&mut file_t),
        recall(graph_hits),
        recall(file_hits),
    );
    db.close().await?;
    Ok(())
}

/// In milliseconds.
fn median(times: &mut [Duration]) -> f64 {
    times.sort();
    times.get(times.len() / 2).map_or(0.0, |t| t.as_secs_f64() * 1000.0)
}
