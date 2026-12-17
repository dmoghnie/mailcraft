//! Text embedded by a model, for search by meaning: OpenAI's `embeddings` (most servers, the ones
//! on the person's own computer included) and Ollama's own `api/embed`; Anthropic's API embeds
//! none. A key goes over https only, or to this computer, as a question's does. Each vector
//! comes back as [`mailcraft_model::search::meaning::quantized`] keeps it.

use mailcraft_model::search::meaning::{MEANING_DIMS_MOST, quantized};
use mailcraft_model::{AiApi, AiEndpoint};
use serde_json::{Value, json};

use super::{MAX_QUESTION, Stop, THINKING, address, again, keyless, ollama, post, refused};
use crate::http::{self, Url};
use crate::{NetError, Result};

/// The most texts embedded in one request.
pub const EMBED_TEXTS_MOST: usize = 64;

/// `texts` embedded by `endpoint`'s model, with `key` when the server takes one: a vector each,
/// in their order, all of one length.
pub fn embed_stoppable(endpoint: &AiEndpoint, key: Option<&str>, texts: &[String], stop: &Stop) -> Result<Vec<Vec<i8>>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    if texts.len() > EMBED_TEXTS_MOST {
        return Err(NetError::Protocol(format!("at most {EMBED_TEXTS_MOST} texts are embedded at once")));
    }
    let key = key.filter(|k| !k.trim().is_empty()).map(str::trim);
    let base = address(&endpoint.url)?;
    let body = json!({"model": endpoint.model, "input": texts});
    let bearer = key.map(|k| format!("Bearer {k}"));
    let headers: Vec<(&str, &str)> = bearer.iter().map(|b| ("Authorization", b.as_str())).collect();
    let req = match endpoint.api {
        AiApi::OpenAi => post(format!("{base}/embeddings"), &headers, &body),
        AiApi::Ollama => post(format!("{}/api/embed", ollama::root(&base)), &headers, &body),
        AiApi::Anthropic => return Err(NetError::No("Anthropic's API embeds no text: choose another model to search by meaning".into())),
    };
    if req.body.len() > MAX_QUESTION {
        return Err(NetError::Protocol(format!("the texts are too long to send ({} bytes, at most {MAX_QUESTION})", req.body.len())));
    }
    let url = Url::parse(&req.url)?;
    again::retried(stop, &|| false, super::seed(&req), |asked| {
        let mut s = stop.opened(http::open_waiting(&url, THINKING)?, THINKING)?;
        let resp = stop.said(http::exchange(&mut s, &req, &url)).map_err(|e| keyless(e, key))?;
        if !resp.ok() {
            asked.set(again::asked(&resp));
            return Err(refused(&resp, key));
        }
        let body: Value =
            serde_json::from_slice(&resp.body).map_err(|e| NetError::Protocol(format!("the model's server sent something other than JSON: {e}")))?;
        vectors(endpoint.api, &body, texts.len())
    })
}

/// The vectors in a server's answer to `texts` texts, its body read as JSON first (the fuzz
/// target's, `fuzz/fuzz_targets/http.rs`).
#[doc(hidden)]
pub fn read_embeddings(api: AiApi, body: &[u8], texts: usize) -> Result<Vec<Vec<i8>>> {
    let body: Value =
        serde_json::from_slice(body).map_err(|e| NetError::Protocol(format!("the model's server sent something other than JSON: {e}")))?;
    vectors(api, &body, texts)
}

/// The vectors in a server's answer, in the order of the texts: OpenAI's `data[].embedding`, put
/// in the order of their `index`, and Ollama's `embeddings`. One missing, of another length than
/// the rest, too long, or holding something other than numbers, and there are none.
pub(crate) fn vectors(api: AiApi, body: &Value, texts: usize) -> Result<Vec<Vec<i8>>> {
    let bad = |why: &str| NetError::Protocol(format!("the model's server sent embeddings that couldn't be read: {why}"));
    let rows: Vec<&Value> = match api {
        AiApi::Ollama => body.get("embeddings").and_then(Value::as_array).ok_or_else(|| bad("no embeddings"))?.iter().collect(),
        AiApi::OpenAi | AiApi::Anthropic => {
            let data = body.get("data").and_then(Value::as_array).ok_or_else(|| bad("no data"))?;
            let mut indexed: Vec<(Option<u64>, &Value)> = data.iter().map(|d| (d.get("index").and_then(Value::as_u64), &d["embedding"])).collect();
            if indexed.iter().all(|(i, _)| i.is_some()) {
                indexed.sort_by_key(|(i, _)| *i);
            }
            indexed.into_iter().map(|(_, v)| v).collect()
        }
    };
    if rows.len() != texts {
        return Err(bad(&format!("{} vectors for {texts} texts", rows.len())));
    }
    let vectors = rows
        .into_iter()
        .map(|row| {
            let parts = row.as_array().filter(|a| a.len() <= MEANING_DIMS_MOST).ok_or_else(|| bad("a vector isn't a list, or is too long"))?;
            let floats: Option<Vec<f32>> = parts.iter().map(|p| p.as_f64().map(|f| f as f32)).collect();
            floats.as_deref().and_then(quantized).ok_or_else(|| bad("a vector holds something other than numbers, or has no length"))
        })
        .collect::<Result<Vec<_>>>()?;
    if vectors.windows(2).any(|w| w.first().map(Vec::len) != w.get(1).map(Vec::len)) {
        return Err(bad("the vectors aren't all of one length"));
    }
    Ok(vectors)
}
