//! Vectors for the nearest tests, the same every run, and a way to store many at once.
use super::{Error, PGlite};

/// The few bits of randomness the tests need, without a dependency (xorshift64*).
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A number from -1 to 1.
    pub(super) fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n.max(1) as u64).unwrap_or(0)
    }
}

/// `n` vectors of `dims` parts around `groups` centres, `spread` from them: as mail on a few
/// topics falls in an embedding model's space, rather than evenly over it.
pub(super) fn clustered(seed: u64, n: usize, dims: usize, groups: usize, spread: f32) -> Vec<Vec<f32>> {
    let mut rng = Rng::new(seed);
    let centres: Vec<Vec<f32>> = (0..groups.max(1)).map(|_| (0..dims).map(|_| rng.unit()).collect()).collect();
    (0..n)
        .map(|_| {
            let centre = &centres[rng.below(centres.len())];
            centre.iter().map(|c| c + spread * rng.unit()).collect()
        })
        .collect()
}

/// `v` moved a little, `spread` at most a part: a question near a stored vector.
pub(super) fn near(rng: &mut Rng, v: &[f32], spread: f32) -> Vec<f32> {
    v.iter().map(|x| x + spread * rng.unit()).collect()
}

/// Cosine distance, as pgvector's `<=>` measures it.
pub(super) fn distance(a: &[f32], b: &[f32]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum();
    let norm = |v: &[f32]| v.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
    1.0 - dot / (norm(a) * norm(b))
}

/// Store `vectors` as one session's memories of `model`, the body of each its place in
/// `vectors`, in batches of statements a few MiB long. Returns their IDs in order.
pub(super) async fn store(db: &PGlite, session: i64, model: &str, vectors: &[Vec<f32>]) -> Result<Vec<i64>, Error> {
    let mut ids = Vec::with_capacity(vectors.len());
    let batch = (400_000 / vectors.first().map_or(1, Vec::len).max(1)).max(1);
    for (start, chunk) in vectors.chunks(batch).enumerate().map(|(n, c)| (n * batch, c)) {
        let rows: Vec<String> = chunk
            .iter()
            .enumerate()
            .map(|(n, v)| format!("($1,$2,'{}','{}'::vector)", start + n, super::super::vector(v).unwrap_or_default()))
            .collect();
        let sql = format!("INSERT INTO agent_memories(session_id,model,body,embedding) VALUES {} RETURNING id", rows.join(","));
        let tx = db.transaction().await?;
        let found = tx.query(&sql, &[&session, &model]).await?;
        tx.commit().await?;
        for row in found {
            ids.push(row.get::<i64>(0)?);
        }
    }
    Ok(ids)
}
