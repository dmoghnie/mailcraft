#![cfg(any(target_os = "linux", target_os = "macos"))]
//! Search by meaning's vectors in the store: kept, paged, let go and searched exactly as the
//! file index does (`mailcraft_store::search::Meanings`).
use mailcraft_agent_store::mail::{self, Found, MeaningSet, Nearest};
use mailcraft_agent_store::{PGlite, open};
use mailcraft_model::search::meaning::{likeness, quantized};

#[path = "mail_meanings/desktop.rs"]
mod desktop;

type Outcome = Result<(), Box<dyn std::error::Error>>;

const MODEL: &str = "http://localhost:11434 nomic-embed-text";
const TOP: u64 = 1 << 63;

fn ask<'a>(query: &'a [i8], most: usize) -> Nearest<'a> {
    Nearest { model: MODEL, query, most, least: i32::MIN, among: None }
}

async fn all_known(db: &PGlite, account: &str, page: usize) -> Result<Vec<u64>, Box<dyn std::error::Error>> {
    let mut all = Vec::new();
    loop {
        let next = mail::known(db, account, all.last().copied(), page).await?;
        if next.is_empty() {
            return Ok(all);
        }
        all.extend(next);
    }
}

/// A made-up embedding, quantized as the pass does: the same every run.
fn vector(seed: u64, dims: usize) -> Vec<i8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let parts: Vec<f32> = (0..dims)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % 2001) as f32 / 1000.0 - 1.0
        })
        .collect();
    quantized(&parts).unwrap_or_default()
}

#[test]
fn the_bundled_pgvector_has_half_vectors() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let rows = db.query("SELECT extversion FROM pg_extension WHERE extname='vector'", &[]).await?;
        let version = rows.first().ok_or("no vector extension")?.get::<String>(0)?;
        let mut parts = version.split('.').map(str::parse::<u32>);
        let major = parts.next().ok_or("no major version")??;
        let minor = parts.next().ok_or("no minor version")??;
        // `halfvec` came in 0.7.
        assert!((major, minor) >= (0, 7), "pgvector {version}");
        db.close().await?;
        Ok(())
    })
}

#[test]
fn vectors_are_added_paged_dropped_and_forgotten() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        assert_eq!(mail::state(&db, "a").await?, MeaningSet::default());
        assert!(mail::known(&db, "a", None, 10).await?.is_empty());

        // Identities on both sides of 2^63 page in u64 order.
        let ids = [3, TOP - 1, TOP, TOP + 5, u64::MAX, 0, 77];
        let vectors: Vec<(u64, Vec<i8>)> = ids.iter().map(|id| (*id, vector(*id, 8))).collect();
        assert_eq!(mail::add(&db, "a", MODEL, &vectors).await?, 7);
        // Again: none is new.
        assert_eq!(mail::add(&db, "a", MODEL, &vectors).await?, 0);
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        assert_eq!(all_known(&db, "a", 2).await?, sorted);
        assert_eq!(mail::known(&db, "a", Some(TOP - 1), 2).await?, [TOP, TOP + 5]);
        assert_eq!(mail::known(&db, "a", Some(u64::MAX), 2).await?, Vec::<u64>::new());
        assert_eq!(mail::known(&db, "a", None, 0).await?, Vec::<u64>::new());
        assert_eq!(mail::state(&db, "a").await?, MeaningSet { model: MODEL.into(), dims: 8, count: 7 });

        // One of another length, or of a message that has one, is passed over; the rest kept.
        let mixed = vec![(10, vector(10, 8)), (11, vector(11, 9)), (3, vector(99, 8)), (12, Vec::new())];
        assert_eq!(mail::add(&db, "a", MODEL, &mixed).await?, 1);
        assert_eq!(mail::state(&db, "a").await?.count, 8);

        assert_eq!(mail::drop_ids(&db, "a", &[TOP, u64::MAX, 424_242]).await?, 2);
        assert_eq!(mail::drop_ids(&db, "a", &[]).await?, 0);
        assert_eq!(all_known(&db, "a", 100).await?, [0, 3, 10, 77, TOP - 1, TOP + 5]);

        mail::add(&db, "b", MODEL, &[(1, vector(1, 8))]).await?;
        mail::add(&db, "c", MODEL, &[(1, vector(1, 8))]).await?;
        mail::forget(&db, "a").await?;
        assert_eq!(mail::state(&db, "a").await?, MeaningSet::default());
        assert_eq!(mail::forget_except(&db, &["b".to_string()]).await?, 1);
        assert_eq!(mail::state(&db, "b").await?.count, 1);
        assert_eq!(mail::state(&db, "c").await?, MeaningSet::default());
        assert_eq!(mail::forget_except(&db, &[]).await?, 1);
        assert_eq!(mail::state(&db, "b").await?, MeaningSet::default());
        db.close().await?;
        Ok(())
    })
}

#[test]
fn another_model_or_length_replaces_the_set() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        mail::add(&db, "a", MODEL, &[(1, vector(1, 8)), (2, vector(2, 8))]).await?;
        let query = vector(1, 8);
        // Asked with another model, nothing is found or counted.
        let other = Nearest { model: "other", ..ask(&query, 5) };
        assert_eq!(mail::nearest(&db, "a", &other).await?, Found::default());

        assert_eq!(mail::add(&db, "a", "other", &[(3, vector(3, 8))]).await?, 1);
        assert_eq!(mail::state(&db, "a").await?, MeaningSet { model: "other".into(), dims: 8, count: 1 });
        assert_eq!(mail::nearest(&db, "a", &ask(&query, 5)).await?, Found::default());

        assert_eq!(mail::add(&db, "a", "other", &[(4, vector(4, 16))]).await?, 1);
        assert_eq!(mail::state(&db, "a").await?, MeaningSet { model: "other".into(), dims: 16, count: 1 });
        assert_eq!(mail::known(&db, "a", None, 10).await?, [4]);
        // A question of another length finds none, and says how many there are.
        let short = Nearest { model: "other", ..ask(&query, 5) };
        assert_eq!(mail::nearest(&db, "a", &short).await?, Found { count: 1, hits: Vec::new() });
        db.close().await?;
        Ok(())
    })
}

#[test]
fn vectors_survive_reopening_and_never_come_back_for_another_set() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("agents");
        let db = open(&path).await?;
        mail::add(&db, "a", MODEL, &[(1, vector(1, 8)), (2, vector(2, 8))]).await?;
        mail::add(&db, "b", MODEL, &[(5, vector(5, 8))]).await?;
        db.close().await?;

        let db = open(&path).await?;
        assert_eq!(all_known(&db, "a", 10).await?, [1, 2]);
        let query = vector(5, 8);
        let found = mail::nearest(&db, "a", &ask(&query, 10)).await?;
        assert_eq!(found.count, 2);
        assert!(found.hits.iter().all(|(id, _)| [1, 2].contains(id)), "{found:?}");

        // Forgotten and made again, the account's set has none of what it had.
        mail::forget(&db, "a").await?;
        mail::add(&db, "a", MODEL, &[(9, vector(9, 8))]).await?;
        assert_eq!(all_known(&db, "a", 10).await?, [9]);
        assert_eq!(mail::nearest(&db, "a", &ask(&query, 10)).await?.hits.len(), 1);
        assert_eq!(all_known(&db, "b", 10).await?, [5]);
        db.close().await?;
        Ok(())
    })
}

/// The file index's answer: likest first, ties by identity.
fn expected(vectors: &[(u64, Vec<i8>)], query: &[i8], least: i32) -> Vec<(u64, i32)> {
    let mut all: Vec<(u64, i32)> = vectors.iter().filter_map(|(id, v)| likeness(query, v).map(|l| (*id, l))).filter(|(_, l)| *l >= least).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    all
}

#[test]
fn likeness_and_order_are_the_file_index_s() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        for dims in [384, 768, 1536, 3072] {
            let account = format!("dims{dims}");
            let vectors: Vec<(u64, Vec<i8>)> = (0..120u64).map(|n| (if n % 2 == 0 { n } else { TOP + n }, vector(n + dims as u64, dims))).collect();
            for batch in vectors.chunks(50) {
                mail::add(&db, &account, MODEL, batch).await?;
            }
            for q in 0..3u64 {
                let query = vector(1_000 + q, dims);
                let all = expected(&vectors, &query, i32::MIN);
                // Every likeness, exactly.
                let found = mail::nearest(&db, &account, &ask(&query, 1_000)).await?;
                assert_eq!(found.count, 120);
                assert_eq!(found.hits, all, "{dims} dims");
                // The top ones, where no tie sits at the cut-off (the file index keeps whichever
                // tied one it met first there).
                let most = (5..60).find(|m| all.get(m - 1).map(|h| h.1) != all.get(*m).map(|h| h.1)).ok_or("ties everywhere")?;
                assert_eq!(mail::nearest(&db, &account, &ask(&query, most)).await?.hits, all[..most], "{dims} dims");
                // The least likeness kept is applied.
                let least = all.get(30).ok_or("too few")?.1;
                let kept = Nearest { least, ..ask(&query, 1_000) };
                assert_eq!(mail::nearest(&db, &account, &kept).await?.hits, expected(&vectors, &query, least));
                // Searched among some, the likest of those: not those of the likest it holds.
                let among: Vec<u64> = all.iter().rev().take(10).map(|h| h.0).collect();
                let scoped = Nearest { among: Some(&among), ..ask(&query, 3) };
                let within: Vec<(u64, Vec<i8>)> = vectors.iter().filter(|(id, _)| among.contains(id)).cloned().collect();
                let best = expected(&within, &query, i32::MIN);
                assert_eq!(mail::nearest(&db, &account, &scoped).await?.hits, best[..3]);
                let none = Nearest { among: Some(&[]), ..ask(&query, 3) };
                assert_eq!(mail::nearest(&db, &account, &none).await?, Found { count: 120, hits: Vec::new() });
            }
        }
        db.close().await?;
        Ok(())
    })
}

#[test]
fn tied_hits_come_in_u64_order() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let same = vector(7, 32);
        let ids = [u64::MAX, 5, TOP, 1, TOP - 1, TOP + 1];
        let vectors: Vec<(u64, Vec<i8>)> = ids.iter().map(|id| (*id, same.clone())).collect();
        mail::add(&db, "a", MODEL, &vectors).await?;
        let hits = mail::nearest(&db, "a", &ask(&same, 10)).await?.hits;
        assert_eq!(hits.iter().map(|h| h.0).collect::<Vec<_>>(), [1, 5, TOP - 1, TOP, TOP + 1, u64::MAX]);
        assert!(hits.iter().all(|h| Some(h.1) == likeness(&same, &same)));
        db.close().await?;
        Ok(())
    })
}

#[test]
fn what_is_out_of_bounds_is_refused() -> Outcome {
    pollster::block_on(async {
        let folder = tempfile::tempdir()?;
        let db = open(&folder.path().join("agents")).await?;
        let one = vec![(1, vector(1, 8))];
        assert!(mail::add(&db, "", MODEL, &one).await.is_err());
        assert!(mail::add(&db, &"x".repeat(257), MODEL, &one).await.is_err());
        assert!(mail::add(&db, "a", "", &one).await.is_err());
        assert!(mail::add(&db, "a", &"m".repeat(4097), &one).await.is_err());
        let many: Vec<(u64, Vec<i8>)> = (0..513).map(|n| (n, vec![1i8; 8])).collect();
        assert!(mail::add(&db, "a", MODEL, &many).await.is_err());
        // Nothing of a usable length: nothing kept, and no set made.
        assert_eq!(mail::add(&db, "a", MODEL, &[(1, Vec::new()), (2, vec![1; 8193])]).await?, 0);
        assert_eq!(mail::state(&db, "a").await?, MeaningSet::default());
        assert_eq!(mail::add(&db, "a", MODEL, &[(1, vec![1; 8192])]).await?, 1);
        let ids: Vec<u64> = (0..5_001).collect();
        assert!(mail::drop_ids(&db, "a", &ids).await.is_err());
        let query = vec![1i8; 8192];
        assert!(mail::nearest(&db, "a", &ask(&query, 1_001)).await.is_err());
        assert!(mail::nearest(&db, "a", &ask(&[], 1)).await.is_err());
        assert!(mail::nearest(&db, "a", &ask(&vec![1; 8193], 1)).await.is_err());
        let among: Vec<u64> = (0..20_001).collect();
        assert!(mail::nearest(&db, "a", &Nearest { among: Some(&among), ..ask(&query, 1) }).await.is_err());
        let found = mail::nearest(&db, "a", &ask(&query, 1)).await?;
        assert_eq!(found.hits, [(1, 8192)]);
        let kept: Vec<String> = (0..1_025).map(|n| n.to_string()).collect();
        assert!(mail::forget_except(&db, &kept).await.is_err());
        assert_eq!(mail::state(&db, "a").await?.count, 1);
        db.close().await?;
        Ok(())
    })
}
