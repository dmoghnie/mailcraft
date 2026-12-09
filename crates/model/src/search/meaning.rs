//! Meaning, as a model embeds text: a vector for each text, made a unit vector and kept as whole
//! numbers from -127 to 127 (each part times 127), a byte a part, as the index keeps them and
//! compares them. Two texts are as alike as their vectors' dot product is high.

/// The longest vector kept, in parts (the largest models' are 4,096).
pub const MEANING_DIMS_MOST: usize = 8192;
/// The most messages asked for an account at once, likest first (`AiWork::MeaningNearest`).
pub const NEAREST_ASKED_MOST: u32 = 1_000;
/// The most messages a search for the likest is limited to in an account (`NearestIn::among`):
/// past it, the account's likest are asked for and what's outside the search set aside.
pub const AMONG_MOST: usize = 20_000;
/// The most accounts searched for the likest at once.
pub const NEAREST_ACCOUNTS_MOST: usize = 32;

/// `v` made a unit vector and kept as whole numbers from -127 to 127; none when it's empty, too
/// long, of no length, or holds a part that isn't a number.
pub fn quantized(v: &[f32]) -> Option<Vec<i8>> {
    if v.is_empty() || v.len() > MEANING_DIMS_MOST || v.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let length = v.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>().sqrt();
    if !length.is_normal() {
        return None;
    }
    Some(v.iter().map(|x| (f64::from(*x) / length * 127.0).round().clamp(-127.0, 127.0) as i8).collect())
}

/// Whether `parts` can be a vector [`quantized`] made: 1 to [`MEANING_DIMS_MOST`] parts, each
/// -127 to 127, and no longer than a unit vector's parts are once rounded, `127 + √n / 2` (each
/// part is 127 times the unit vector's, rounded by at most half). What's read from elsewhere (an
/// older MailCraft's files) is checked with this before it's kept where the vectors are kept
/// now, which takes no other (the agents' store's own check, `desktop_queries/meanings.rs`).
pub fn could_be_quantized(parts: &[i8]) -> bool {
    if parts.is_empty() || parts.len() > MEANING_DIMS_MOST || parts.contains(&i8::MIN) {
        return false;
    }
    let squares: i64 = parts.iter().map(|p| i64::from(*p) * i64::from(*p)).sum();
    let most = 127.0 + (parts.len() as f64).sqrt() / 2.0;
    // Squares sum to at most 8192 × 127², exact in an f64.
    squares as f64 <= most * most
}

/// What goes before a question, and before a message, for `model` (its name) to embed them as
/// it was taught to: models taught to tell a search from what it finds read each with its own
/// words before it, as their makers say (nomic-embed-text, the E5 models, mxbai-embed-large,
/// Qwen3's and EmbeddingGemma's). Others: nothing.
pub fn prefixes(model: &str) -> (&'static str, &'static str) {
    let m = model.to_ascii_lowercase();
    if m.contains("nomic-embed") {
        ("search_query: ", "search_document: ")
    } else if m.contains("e5-") || m.contains("/e5") || m.starts_with("e5") {
        ("query: ", "passage: ")
    } else if m.contains("mxbai-embed") {
        ("Represent this sentence for searching relevant passages: ", "")
    } else if m.contains("qwen3-embedding") {
        ("Instruct: Given a search of a person's email, find the messages it asks for\nQuery: ", "")
    } else if m.contains("embeddinggemma") {
        ("task: search result | query: ", "title: none | text: ")
    } else {
        ("", "")
    }
}

/// How alike two vectors kept by [`quantized`] are: their dot product, at most 127² times their
/// length; none for vectors of other lengths (from another model).
pub fn likeness(a: &[i8], b: &[i8]) -> Option<i32> {
    (a.len() == b.len()).then(|| a.iter().zip(b).map(|(x, y)| i32::from(*x) * i32::from(*y)).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_taught_with_words_before_are_given_them() {
        assert_eq!(prefixes("nomic-embed-text:latest"), ("search_query: ", "search_document: "));
        assert_eq!(prefixes("intfloat/multilingual-e5-large").0, "query: ");
        assert!(prefixes("Qwen3-Embedding-0.6B").0.ends_with("Query: "));
        assert_eq!(prefixes("text-embedding-3-small"), ("", ""));
        assert_eq!(prefixes("gemma3"), ("", ""), "a chat model's name isn't an embedding model's");
    }

    #[test]
    fn a_vector_is_kept_as_a_unit_one_in_bytes_and_alike_ones_score_highest() {
        let a = quantized(&[3.0, 4.0]).unwrap();
        assert_eq!(a, [76, 102], "a unit vector, times 127");
        let near = quantized(&[3.0, 4.5]).unwrap();
        let far = quantized(&[-4.0, 3.0]).unwrap();
        assert!(likeness(&a, &near) > likeness(&a, &far));
        assert!(likeness(&a, &a).is_some_and(|l| l <= 127 * 127 + 127));
        assert_eq!(likeness(&a, &[1, 2, 3]), None, "another model's");
        let long = vec![1.0; MEANING_DIMS_MOST];
        assert!(quantized(&long).is_some_and(|v| v.len() == MEANING_DIMS_MOST));
        for bad in [vec![], vec![0.0, 0.0], vec![1.0, f32::NAN], vec![f32::INFINITY], vec![1.0; MEANING_DIMS_MOST + 1]] {
            assert_eq!(quantized(&bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_what_quantized_can_make_could_be_quantized() {
        for dims in [1, 2, 3, 384, 768, 3072, MEANING_DIMS_MOST] {
            // Every part alike rounds up the most there is to round: the longest it makes.
            let longest = quantized(&vec![1.0; dims]).unwrap();
            assert!(could_be_quantized(&longest), "{dims}");
            let skewed: Vec<f32> = (0..dims).map(|n| if n == 0 { 50.0 } else { 0.4 }).collect();
            assert!(could_be_quantized(&quantized(&skewed).unwrap()), "{dims}");
        }
        assert!(could_be_quantized(&[1, 2, 3]), "shorter than a unit vector's: still kept");
        assert!(could_be_quantized(&[127, 0]));
        // Empty, too long, a part out of range, longer than a unit vector's.
        for bad in [vec![], vec![1; MEANING_DIMS_MOST + 1], vec![-128, 0], vec![127, 127], vec![127; 100]] {
            assert!(!could_be_quantized(&bad), "{:?}", &bad[..bad.len().min(4)]);
        }
    }
}
