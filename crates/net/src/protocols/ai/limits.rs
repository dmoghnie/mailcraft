//! How much a model takes in at once, as its server says (fork issue 146): Ollama's own
//! `api/show` (the model's `<arch>.context_length`, and its own `num_ctx` setting, or the
//! server's `serving_context_length`), and llama.cpp's `props` (`n_ctx`, set when it started)
//! with its `models` (`n_ctx_train`). Anthropic's API and other servers say nothing here; an
//! OpenAI-compatible server is asked only on this computer, where llama.cpp's runs.

use std::time::Duration;

use mailcraft_model::{AiApi, AiEndpoint, ModelLimits};
use serde_json::{Value, json};

use super::{address, keyless, ollama, post};
use crate::http::{self, Request, Url};
use crate::{NetError, Result};

/// How long a server has to answer: these read what it knows, without loading a model.
const WAIT: Duration = Duration::from_secs(15);
/// The largest answer read: Ollama's `api/show` lists a model's whole set of settings.
const ANSWER_MOST: usize = 4 << 20;
/// The most tokens taken for a context: more is a number that isn't one.
pub const LIMIT_MOST: u64 = 16_000_000;

/// What `endpoint`'s server says of how much its model takes in, with `key` when it takes one.
pub fn limits(endpoint: &AiEndpoint, key: Option<&str>) -> Result<ModelLimits> {
    let key = key.filter(|k| !k.trim().is_empty()).map(str::trim);
    let base = address(&endpoint.url)?;
    let bearer = key.map(|k| format!("Bearer {k}"));
    let headers: Vec<(&str, &str)> = bearer.iter().map(|b| ("Authorization", b.as_str())).collect();
    match endpoint.api {
        AiApi::Anthropic => Ok(ModelLimits::default()),
        AiApi::Ollama => {
            let req = post(format!("{}/api/show", ollama::root(&base)), &headers, &json!({"model": endpoint.model}));
            let body = fetch(&req, key)?.ok_or_else(|| NetError::Protocol("the server doesn't know this model".into()))?;
            read_limits(AiApi::Ollama, &body)
        }
        AiApi::OpenAi => {
            let local = Url::parse(&base).is_ok_and(|u| http::is_loopback(&u.host));
            if !local {
                return Ok(ModelLimits::default());
            }
            // Not llama.cpp's (no `props`): nothing said.
            let get = |url: String| headers.iter().fold(Request::get(&url, ANSWER_MOST), |r, (n, v)| r.header(n, v));
            let Some(props) = fetch(&get(format!("{}/props", ollama::root(&base))), key)? else { return Ok(ModelLimits::default()) };
            let set = read_limits(AiApi::OpenAi, &props)?;
            let trained = fetch(&get(format!("{base}/models")), key).ok().flatten().and_then(|b| trained_of(&b, &endpoint.model));
            Ok(ModelLimits { trained, ..set })
        }
    }
}

/// `req`'s answer's body: none when the server says it hasn't that (404, 405).
fn fetch(req: &Request, key: Option<&str>) -> Result<Option<Vec<u8>>> {
    let url = Url::parse(&req.url)?;
    let mut s = http::open_waiting(&url, WAIT)?;
    let resp = http::exchange(&mut s, req, &url).map_err(|e| keyless(e, key))?;
    if matches!(resp.status, 404 | 405) {
        return Ok(None);
    }
    if !resp.ok() {
        return Err(super::refused(&resp, key));
    }
    Ok(Some(resp.body))
}

/// What a server's answer says of the context: Ollama's `api/show`, or (any other `api`)
/// llama.cpp's `props`. A number that isn't one is left out (the fuzz target's,
/// `fuzz/fuzz_targets/http.rs`).
#[doc(hidden)]
pub fn read_limits(api: AiApi, body: &[u8]) -> Result<ModelLimits> {
    let v: Value = serde_json::from_slice(body).map_err(|e| NetError::Protocol(format!("the model's server sent something other than JSON: {e}")))?;
    Ok(match api {
        AiApi::Ollama => {
            let info = v.get("model_info");
            let arch = info.and_then(|i| i.get("general.architecture")).and_then(Value::as_str);
            let trained = arch
                .and_then(|a| info.and_then(|i| i.get(format!("{a}.context_length"))))
                .or_else(|| info.and_then(Value::as_object).and_then(|o| o.iter().find(|(k, _)| k.ends_with(".context_length")).map(|(_, n)| n)))
                .and_then(tokens);
            let own = v.get("parameters").and_then(Value::as_str).and_then(num_ctx);
            let serving = v.get("serving_context_length").and_then(tokens);
            ModelLimits { trained, server: own.or(serving), fixed: false }
        }
        AiApi::OpenAi | AiApi::Anthropic => {
            let set = v.get("default_generation_settings").and_then(|d| d.get("n_ctx")).and_then(tokens);
            ModelLimits { trained: None, server: set, fixed: set.is_some() }
        }
    })
}

/// What llama.cpp's `models` says model `model` was made to take in: the one it lists, or the
/// one of that name.
fn trained_of(body: &[u8], model: &str) -> Option<u32> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let data = v.get("data")?.as_array()?;
    let one = match data.as_slice() {
        [only] => Some(only),
        many => many.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(model)),
    };
    one?.get("meta")?.get("n_ctx_train").and_then(tokens)
}

/// The `num_ctx` line of Ollama's parameters (`num_ctx    131072`).
fn num_ctx(parameters: &str) -> Option<u32> {
    parameters.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some("num_ctx")).then(|| words.next()?.parse::<u64>().ok()).flatten().and_then(|n| tokens(&json!(n)))
    })
}

/// A number of tokens: from 1 to [`LIMIT_MOST`].
fn tokens(v: &Value) -> Option<u32> {
    v.as_u64().filter(|n| (1..=LIMIT_MOST).contains(n)).and_then(|n| u32::try_from(n).ok())
}
