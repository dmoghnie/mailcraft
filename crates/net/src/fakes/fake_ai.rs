//! A model server of the tests' own, so MailCraft's AI is tested without a network: it speaks
//! OpenAI's Chat Completions (`/v1/chat/completions`), Anthropic's Messages (`/v1/messages`) and
//! Ollama's own (`/api/chat`), keeps every request it was sent, and gives the answers a test
//! scripted, in order: whole, or streamed as events or JSON lines. With none scripted, it
//! answers in the request's own format with "You said: " and the last turn, streamed when the
//! request asks.

use std::collections::VecDeque;
use std::io::BufReader;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

/// A request the server was sent.
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// An answer to give: a status line (`200 OK`) and a body, whole or as events in pieces (sent
/// a while apart).
enum Answer {
    Whole(String, String),
    /// Whole, with headers of its own (`Retry-After`).
    Headed(String, Vec<(String, String)>, String),
    Events(Vec<String>, Duration),
    Lines(Vec<String>),
}

#[derive(Default)]
struct Shared {
    seen: Vec<Seen>,
    /// The answers to give next.
    script: VecDeque<Answer>,
    /// Anthropic's prompt caching played ([`ModelServer::caching`]): the starts of questions kept
    /// at their marks, as [`Cache`] keeps them.
    cache: Option<Cache>,
}

pub(crate) struct ModelServer {
    /// The API address, up to its version: `http://127.0.0.1:<port>/v1`.
    pub base: String,
    shared: Arc<Mutex<Shared>>,
}

impl ModelServer {
    pub fn start() -> ModelServer {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}/v1", l.local_addr().unwrap().port());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let state = shared.clone();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut s) = conn else { continue };
                let Ok(reading) = s.try_clone() else { continue };
                let Some(r) = super::http::read_request(&mut BufReader::new(reading)) else { continue };
                let body: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
                let seen = Seen { target: r.target.clone(), headers: r.headers.clone(), body };
                let answer = {
                    let mut st = state.lock().unwrap();
                    st.seen.push(seen.clone());
                    let cached = st.cache.as_mut().map(|c| c.asked(&seen.body));
                    st.script.pop_front().unwrap_or_else(|| echo(&seen, cached))
                };
                match answer {
                    Answer::Whole(status, body) => {
                        let headers = [("Content-Type", "application/json".to_string()), ("Connection", "close".into())];
                        super::http::respond(&mut s, &status, &headers, body.as_bytes());
                    }
                    Answer::Headed(status, own, body) => {
                        let mut headers = vec![("Content-Type", "application/json".to_string()), ("Connection", "close".into())];
                        headers.extend(own.iter().map(|(k, v)| (k.as_str(), v.clone())));
                        super::http::respond(&mut s, &status, &headers, body.as_bytes());
                    }
                    Answer::Events(pieces, gap) => {
                        let headers = [("Content-Type", "text/event-stream".to_string()), ("Connection", "close".into())];
                        super::http::respond_chunked(&mut s, "200 OK", &headers, &pieces, gap);
                    }
                    Answer::Lines(pieces) => {
                        let headers = [("Content-Type", "application/x-ndjson".to_string()), ("Connection", "close".into())];
                        super::http::respond_chunked(&mut s, "200 OK", &headers, &pieces, Duration::ZERO);
                    }
                }
            }
        });
        ModelServer { base, shared }
    }

    /// Give `body` with `status` (`429 Too Many Requests`) to the next request.
    pub fn then(&self, status: &str, body: &str) {
        self.shared.lock().unwrap().script.push_back(Answer::Whole(status.into(), body.into()));
    }

    /// Give `body` with `status` and `headers` of its own (`retry-after`) to the next request.
    pub fn then_headed(&self, status: &str, headers: &[(&str, &str)], body: &str) {
        let headers = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        self.shared.lock().unwrap().script.push_back(Answer::Headed(status.into(), headers, body.into()));
    }

    /// Stream `pieces` to the next request, each a chunk of its own (events, split anywhere).
    pub fn then_events(&self, pieces: &[&str]) {
        self.then_events_every(pieces, Duration::ZERO);
    }

    /// Stream `pieces` as [`ModelServer::then_events`] does, `gap` apart: a model writing.
    pub fn then_events_every(&self, pieces: &[&str], gap: Duration) {
        self.shared.lock().unwrap().script.push_back(Answer::Events(pieces.iter().map(|p| p.to_string()).collect(), gap));
    }

    /// Stream `pieces` to the next request as JSON lines (Ollama's), each a chunk of its own.
    pub fn then_lines(&self, pieces: &[&str]) {
        self.shared.lock().unwrap().script.push_back(Answer::Lines(pieces.iter().map(|p| p.to_string()).collect()));
    }

    /// Play Anthropic's prompt caching from now on: an echoed answer to its format counts the
    /// tokens read from the cache and written to it, as [`Cache`] finds them.
    pub fn caching(&self) {
        self.shared.lock().unwrap().cache = Some(Cache::default());
    }

    /// Every request sent so far, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.shared.lock().unwrap().seen.clone()
    }
}

/// Anthropic's prompt caching, played: each request's blocks (tools, system, then each
/// message's, a block with its message's role), their marks taken off; the start up to each
/// marked block is kept, and a later request whose start up to some block (at or before its last
/// mark) is one kept reads it from the cache, writing the rest up to its last mark. A token is
/// four bytes of the blocks' JSON.
#[derive(Default)]
pub(crate) struct Cache {
    kept: std::collections::HashSet<String>,
}

/// What a request read from the cache and wrote to it, and the rest it read, in tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cached {
    pub read: u64,
    pub written: u64,
    pub rest: u64,
}

impl Cache {
    fn asked(&mut self, body: &Value) -> Cached {
        let tokens = |s: &str| u64::try_from(s.len().div_ceil(4)).unwrap_or(u64::MAX);
        let mut starts = Vec::new();
        let mut start = String::new();
        let mut last_mark = None;
        let blocks = body["tools"].as_array().into_iter().flatten().map(|b| ("tools", b));
        let system = body["system"].as_array().into_iter().flatten().map(|b| ("system", b));
        let messages = body["messages"].as_array().into_iter().flatten();
        let messages = messages.flat_map(|m| {
            let role = m["role"].as_str().unwrap_or_default();
            m["content"].as_array().into_iter().flatten().map(move |b| (role, b))
        });
        for (n, (role, block)) in blocks.chain(system).chain(messages).enumerate() {
            if block.get("cache_control").is_some() {
                last_mark = Some(n);
            }
            start.push_str(role);
            start.push_str(&crate::protocols::ai::unmarked(block).to_string());
            starts.push((start.clone(), block.get("cache_control").is_some()));
        }
        let Some(last) = last_mark else { return Cached { rest: tokens(&start), ..Cached::default() } };
        let read = starts.iter().take(last + 1).rev().find(|(s, _)| self.kept.contains(s)).map_or(0, |(s, _)| tokens(s));
        let written = starts.get(last).map_or(0, |(s, _)| tokens(s)).saturating_sub(read);
        for (s, marked) in starts.iter().take(last + 1) {
            if *marked {
                self.kept.insert(s.clone());
            }
        }
        Cached { read, written, rest: tokens(&start).saturating_sub(read).saturating_sub(written).max(1) }
    }
}

/// "You said: " and the request's last turn, in its own format: streamed, a word an event.
/// Asked in Anthropic's format with caching played, its usage says what was cached.
fn echo(r: &Seen, cached: Option<Cached>) -> Answer {
    // Text embedded: each a vector of its words, as [`fake_vector`] makes it.
    if r.target.ends_with("/embeddings") || r.target.ends_with("/api/embed") {
        let texts: Vec<&str> = r.body["input"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let vectors: Vec<Vec<f32>> = texts.iter().map(|t| fake_vector(t)).collect();
        let body = if r.target.ends_with("/api/embed") {
            json!({"model": r.body["model"], "embeddings": vectors})
        } else {
            let data: Vec<Value> = vectors.iter().enumerate().map(|(i, v)| json!({"index": i, "embedding": v})).collect();
            json!({"data": data})
        };
        return Answer::Whole("200 OK".into(), body.to_string());
    }
    let last = r.body.get("messages").and_then(Value::as_array).and_then(|m| m.last());
    let said = match last.and_then(|m| m.get("content")) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect(),
        _ => String::new(),
    };
    let text = format!("You said: {said}");
    if r.target.ends_with("/api/chat") {
        return ollama(r.body.get("stream") != Some(&Value::Bool(false)), &text);
    }
    let anthropic = r.target.ends_with("/messages");
    let usage = match cached.filter(|_| anthropic) {
        Some(c) => json!({"input_tokens": c.rest, "cache_read_input_tokens": c.read, "cache_creation_input_tokens": c.written}),
        None => json!({"input_tokens": 12}),
    };
    if r.body.get("stream") == Some(&Value::Bool(true)) {
        return Answer::Events(stream(anthropic, &text, &usage), Duration::ZERO);
    }
    Answer::Whole("200 OK".into(), whole(anthropic, &text, &usage))
}

/// `text` streamed as Anthropic's events (`usage` what it read, as its `message_start` counts
/// it), or OpenAI's chunks, a word each.
fn stream(anthropic: bool, text: &str, usage: &Value) -> Vec<String> {
    let words = text.split_inclusive(' ');
    let event = |name: &str, v: Value| format!("event: {name}\ndata: {v}\n\n");
    if anthropic {
        let start = event("message_start", json!({"type": "message_start", "message": {"usage": usage}}));
        let block = event("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
        let deltas = words
            .map(|w| event("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": w}})));
        let end = [
            event("content_block_stop", json!({"type": "content_block_stop", "index": 0})),
            event("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 5}})),
            event("message_stop", json!({"type": "message_stop"})),
        ];
        return [start, block].into_iter().chain(deltas).chain(end).collect();
    }
    let chunk = |delta: Value, finish: Value| format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}));
    let deltas = words.map(|w| chunk(json!({"content": w}), Value::Null));
    let end = [
        chunk(json!({}), json!("stop")),
        format!("data: {}\n\n", json!({"choices": [], "usage": {"prompt_tokens": 12, "completion_tokens": 5}})),
        "data: [DONE]\n\n".to_string(),
    ];
    deltas.chain(end).collect()
}

/// `text` as a whole answer in Anthropic's format (`usage` what it read), or OpenAI's.
fn whole(anthropic: bool, text: &str, usage: &Value) -> String {
    if anthropic {
        let mut usage = usage.clone();
        usage["output_tokens"] = json!(5);
        json!({"type": "message", "role": "assistant", "content": [{"type": "text", "text": text}],
               "stop_reason": "end_turn", "usage": usage})
    } else {
        json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
               "usage": {"prompt_tokens": 12, "completion_tokens": 5}})
    }
    .to_string()
}

/// `text` as Ollama's own answer: JSON lines, a word each, then its end with the tokens counted;
/// or whole.
fn ollama(stream: bool, text: &str) -> Answer {
    let end = json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 12, "eval_count": 5});
    if !stream {
        let whole =
            json!({"message": {"role": "assistant", "content": text}, "done": true, "done_reason": "stop", "prompt_eval_count": 12, "eval_count": 5});
        return Answer::Whole("200 OK".into(), whole.to_string());
    }
    let words = text.split_inclusive(' ').map(|w| format!("{}\n", json!({"message": {"role": "assistant", "content": w}, "done": false})));
    Answer::Lines(words.chain([format!("{end}\n")]).collect())
}

/// The fake model's vector for `text`: its words, each counted in one of 32 parts chosen by the
/// word, so texts that share words are alike.
pub(crate) fn fake_vector(text: &str) -> Vec<f32> {
    let mut v = vec![0.0_f32; 32];
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let at = mailcraft_model::hash::fnv1a(word.to_lowercase().as_bytes()) % 32;
        if let Some(part) = v.get_mut(at as usize) {
            *part += 1.0;
        }
    }
    v
}
