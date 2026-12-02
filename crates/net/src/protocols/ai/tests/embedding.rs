//! Text embedded: OpenAI's format and Ollama's asked with the model and the texts, the key with
//! them; the vectors put in the texts' order and kept as bytes; Anthropic's refused unasked;
//! too many texts refused unsent; an answer that can't be read refused.

use super::*;
use crate::fakes::fake_ai::fake_vector;

fn texts(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn both_formats_embed_the_texts_in_order_with_the_key() {
    for (api, path) in [(AiApi::OpenAi, "/v1/embeddings"), (AiApi::Ollama, "/api/embed")] {
        let server = ModelServer::start();
        let asked = texts(&["storyboard review", "invoice for March"]);
        let got = embed_stoppable(&endpoint(&server, api), Some(KEY), &asked, &Stop::default()).unwrap();
        let want: Vec<Vec<i8>> = asked.iter().map(|t| mailcraft_model::search::meaning::quantized(&fake_vector(t)).unwrap()).collect();
        assert_eq!(got, want, "{api:?}");
        let seen = server.seen();
        let r = seen.first().unwrap();
        assert!(r.target.ends_with(path), "{api:?}: {}", r.target);
        assert_eq!(r.body["model"], "small-model");
        assert_eq!(r.body["input"], json!(asked));
        assert_eq!(r.header("Authorization"), Some(format!("Bearer {KEY}").as_str()));
    }
}

#[test]
fn openais_vectors_are_put_in_the_order_of_their_index() {
    let server = ModelServer::start();
    server.then("200 OK", r#"{"data": [{"index": 1, "embedding": [0.0, 1.0]}, {"index": 0, "embedding": [1.0, 0.0]}]}"#);
    let got = embed_stoppable(&endpoint(&server, AiApi::OpenAi), None, &texts(&["a", "b"]), &Stop::default()).unwrap();
    assert_eq!(got, [vec![127, 0], vec![0, 127]]);
}

#[test]
fn what_cant_be_embedded_is_refused() {
    let server = ModelServer::start();
    let anthropic = embed_stoppable(&endpoint(&server, AiApi::Anthropic), None, &texts(&["a"]), &Stop::default());
    assert!(anthropic.is_err_and(|e| e.to_string().contains("Anthropic")));
    let many = vec!["word".to_string(); EMBED_TEXTS_MOST + 1];
    assert!(embed_stoppable(&endpoint(&server, AiApi::OpenAi), None, &many, &Stop::default()).is_err());
    assert!(server.seen().is_empty(), "nothing sent");
    assert_eq!(embed_stoppable(&endpoint(&server, AiApi::OpenAi), None, &[], &Stop::default()).ok(), Some(Vec::new()));
    let long = format!("{{\"embeddings\": [[{}]]}}", vec!["1"; mailcraft_model::search::meaning::MEANING_DIMS_MOST + 1].join(","));
    for (body, api) in [
        (r#"{"embeddings": [[1.0, 0.0]]}"#, AiApi::Ollama),
        (r#"{"embeddings": [[1.0, "x"], [1.0, 0.0]]}"#, AiApi::Ollama),
        (r#"{"embeddings": [[1.0, 0.0], [1.0]]}"#, AiApi::Ollama),
        (r#"{"embeddings": [[0.0, 0.0], [1.0, 0.0]]}"#, AiApi::Ollama),
        (r#"{"data": "none"}"#, AiApi::OpenAi),
        (r#"{"answer": 1}"#, AiApi::Ollama),
        (long.as_str(), AiApi::Ollama),
    ] {
        let server = ModelServer::start();
        server.then("200 OK", body);
        let got = embed_stoppable(&endpoint(&server, api), None, &texts(&["a", "b"]), &Stop::default());
        assert!(got.is_err_and(|e| e.to_string().contains("couldn't be read")), "{body}");
    }
    let server = ModelServer::start();
    server.then("404 Not Found", r#"{"error": "model 'nomic' not found"}"#);
    let got = embed_stoppable(&endpoint(&server, AiApi::Ollama), None, &texts(&["a"]), &Stop::default());
    assert!(got.is_err_and(|e| e.to_string().contains("not found")));
}
