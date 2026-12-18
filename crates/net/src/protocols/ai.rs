//! Asking a language model over HTTP: OpenAI's Chat Completions (most servers, the ones on the
//! person's own computer included), Anthropic's Messages and Ollama's own, the tools it may call with them,
//! its answer whole or streamed as it's written; and text embedded, for search by meaning
//! (`embed.rs`). A key goes over https only, or to this computer.

use std::io::{Read, Write};
use std::time::Duration;

use mailcraft_model::{AiAnswer, AiApi, AiChat, AiEffort, AiEndpoint};
use serde_json::Value;

use crate::http::{self, Request, Response, Url};
use crate::stream::stop::STOPPED;
pub use crate::stream::stop::Stop;
use crate::{NetError, Result};

mod again;
mod anthropic;
mod embed;
mod fitting;
mod limits;
mod ollama;
mod openai;
mod pages;
mod streamed;
#[cfg(test)]
pub(crate) use anthropic::unmarked;
#[doc(hidden)]
pub use embed::read_embeddings;
pub use embed::{EMBED_TEXTS_MOST, embed_stoppable};
#[doc(hidden)]
pub use fitting::{Fitted, fit_picture};
#[doc(hidden)]
pub use limits::read_limits;
pub use limits::{LIMIT_MOST, limits};
pub use pages::PDF_PAGES_MOST;
#[doc(hidden)]
pub use pages::{pdf_pages, pdf_pages_from};
#[cfg(test)]
mod tests;

/// The longest answer read: far more than any reply a person reads.
pub(crate) const MAX_ANSWER: usize = 8 << 20;
/// The longest question sent (a long thread, with room to spare).
pub(crate) const MAX_QUESTION: usize = 4 << 20;
/// How long a model may think before its answer starts.
pub(crate) const THINKING: Duration = Duration::from_secs(300);
/// The most of a server's error message shown, in characters.
const MAX_ERROR: usize = 300;
/// The shortest start of a key taken for part of it, where words quoting it were cut.
const KEY_START: usize = 4;

/// Ask `endpoint`'s model `chat`, with `key` when the server takes one.
pub fn ask(endpoint: &AiEndpoint, key: Option<&str>, chat: &AiChat) -> Result<AiAnswer> {
    ask_stoppable(endpoint, key, chat, &Stop::default())
}

/// Ask as [`ask`] does; `stop` stops it.
pub fn ask_stoppable(endpoint: &AiEndpoint, key: Option<&str>, chat: &AiChat, stop: &Stop) -> Result<AiAnswer> {
    without_thoughts_if_refused(endpoint, chat, |chat| asked_whole(endpoint, key, chat, stop))
}

/// `ask` of `chat`, and once more of it without the model's thinking its turns kept when its
/// server refused that thinking (Anthropic's 400 for a block bound to a start sent otherwise
/// since: a turn rebuilt, the tools changed). The refusal comes before any answer, and the API
/// asks for just this: the thinking left out, the rest sent again.
fn without_thoughts_if_refused(endpoint: &AiEndpoint, chat: &AiChat, mut ask: impl FnMut(&AiChat) -> Result<AiAnswer>) -> Result<AiAnswer> {
    match ask(chat) {
        Err(e) if endpoint.api == AiApi::Anthropic && thoughts_refused(&e) && chat.turns.iter().any(|t| !t.thoughts.is_empty()) => {
            log::info!("a model's server refused the thinking sent back: asked again without it");
            let turns = chat.turns.iter().map(|t| mailcraft_model::AiTurn { thoughts: Vec::new(), ..t.clone() }).collect();
            ask(&AiChat { turns, ..chat.clone() })
        }
        r => r,
    }
}

/// Whether `e` is a server refusing the thinking sent back to it: a 400 naming a thinking
/// block in its words ("Invalid `signature` in `thinking` block", for one bound to another
/// conversation).
fn thoughts_refused(e: &NetError) -> bool {
    matches!(e, NetError::No(why) if why.contains("HTTP 400") && why.contains("thinking` block"))
}

/// Ask as [`ask_stoppable`] does, without asking again for thinking refused.
fn asked_whole(endpoint: &AiEndpoint, key: Option<&str>, chat: &AiChat, stop: &Stop) -> Result<AiAnswer> {
    let key = key.filter(|k| !k.trim().is_empty()).map(str::trim);
    let req = request(endpoint, key, chat, false)?;
    let url = Url::parse(&req.url)?;
    again::retried(stop, &|| false, seed(&req), |asked| {
        let mut s = stop.opened(http::open_waiting(&url, THINKING)?, THINKING)?;
        let resp = stop.said(http::exchange(&mut s, &req, &url)).map_err(|e| keyless(e, key))?;
        if !resp.ok() {
            asked.set(again::asked(&resp));
        }
        let answer = read_reply(endpoint.api, &resp, key)?;
        Ok(AiAnswer { sent: bytes(req.body.len()), received: bytes(resp.body.len()), ..answer })
    })
}

/// Ask as [`ask`] does, the answer streamed: its text and its thinking go to `on` as they're
/// written (what more came of each), then the whole answer comes back.
pub fn ask_streamed(endpoint: &AiEndpoint, key: Option<&str>, chat: &AiChat, on: &mut dyn FnMut(&str, &str)) -> Result<AiAnswer> {
    ask_streamed_stoppable(endpoint, key, chat, &Stop::default(), on)
}

/// Ask as [`ask_streamed`] does; `stop` stops it.
pub fn ask_streamed_stoppable(
    endpoint: &AiEndpoint,
    key: Option<&str>,
    chat: &AiChat,
    stop: &Stop,
    on: &mut dyn FnMut(&str, &str),
) -> Result<AiAnswer> {
    without_thoughts_if_refused(endpoint, chat, |chat| asked_streamed(endpoint, key, chat, stop, on))
}

/// Ask as [`ask_streamed_stoppable`] does, without asking again for thinking refused.
fn asked_streamed(endpoint: &AiEndpoint, key: Option<&str>, chat: &AiChat, stop: &Stop, on: &mut dyn FnMut(&str, &str)) -> Result<AiAnswer> {
    let key = key.filter(|k| !k.trim().is_empty()).map(str::trim);
    let req = request(endpoint, key, chat, true)?;
    let url = Url::parse(&req.url)?;
    // Once some of the answer came (and was shown), it isn't asked again: it would come twice.
    let came = std::cell::Cell::new(false);
    let mut heard = |text: &str, thinking: &str| {
        if !text.is_empty() || !thinking.is_empty() {
            came.set(true);
        }
        on(text, thinking);
    };
    again::retried(stop, &|| came.get(), seed(&req), |asked| {
        let mut s = stop.opened(http::open_waiting(&url, THINKING)?, THINKING)?;
        let answer = stop.said(stream_asked(endpoint.api, &mut s, &req, &url, key, &mut heard, asked))?;
        Ok(AiAnswer { sent: bytes(req.body.len()), ..answer })
    })
}

/// What a question's waits are varied by: a hash of what it sends, so they vary without a clock.
fn seed(req: &Request) -> u64 {
    mailcraft_model::hash::fnv1a(&req.body)
}

/// Send `req` on `s` and read the streamed answer, in `api`'s format: its text and thinking to
/// `on` as they come, then the answer, or why there's none (a server's words [`quoted`]). A
/// server that answers whole, or with an error, is read as [`read_reply`] reads it.
pub fn read_stream<S: Read + Write>(
    api: AiApi,
    s: &mut S,
    req: &Request,
    url: &Url,
    key: Option<&str>,
    on: &mut dyn FnMut(&str, &str),
) -> Result<AiAnswer> {
    stream_asked(api, s, req, url, key, on, &std::cell::Cell::default())
}

/// Read as [`read_stream`] does, what a server that said no asked of the question put in
/// `asked` ([`again::asked`]).
fn stream_asked<S: Read + Write>(
    api: AiApi,
    s: &mut S,
    req: &Request,
    url: &Url,
    key: Option<&str>,
    on: &mut dyn FnMut(&str, &str),
    asked: &std::cell::Cell<again::Asked>,
) -> Result<AiAnswer> {
    let mut events = streamed::Events::new(api, key, on);
    let reading = &mut events;
    let got = http::exchange_into_as(s, req, url, "model's answer", move |head| {
        if !head.ok() {
            asked.set(again::asked(head));
        }
        reading.opened(head);
        Ok(Some(reading))
    });
    events.finish(got).map_err(|e| keyless(e, key))
}

/// The request asking `chat`, streamed or not, its pictures as they're sent (a PDF in it as
/// pictures of its pages); one whose text is past [`MAX_QUESTION`] isn't sent (its pictures
/// are held to their own limits, `pages.rs`).
fn request(endpoint: &AiEndpoint, key: Option<&str>, chat: &AiChat, stream: bool) -> Result<Request> {
    let base = address(&endpoint.url)?;
    let chat = pages::drawn(chat)?;
    let chat = chat.as_ref();
    let pictures: usize = chat.turns.iter().flat_map(|t| &t.images).map(|i| i.base64.len()).sum();
    let req = match endpoint.api {
        AiApi::OpenAi => openai::request(&base, endpoint, key, chat, stream),
        AiApi::Anthropic => anthropic::request(&base, endpoint, key, chat, stream),
        AiApi::Ollama => ollama::request(&base, endpoint, key, chat, stream),
    };
    let text = req.body.len().saturating_sub(pictures);
    if text > MAX_QUESTION {
        return Err(NetError::Protocol(format!("the question is too long to send ({text} bytes, at most {MAX_QUESTION})")));
    }
    Ok(req)
}

fn bytes(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// A model's server's reply read, in `api`'s format: its answer, or why there's none. What the
/// server says in an error is [`quoted`].
pub fn read_reply(api: AiApi, resp: &Response, key: Option<&str>) -> Result<AiAnswer> {
    if !resp.ok() {
        return Err(refused(resp, key));
    }
    let body: Value =
        serde_json::from_slice(&resp.body).map_err(|e| NetError::Protocol(format!("the model's server sent something other than JSON: {e}")))?;
    match api {
        AiApi::OpenAi => openai::answer(&body, key),
        AiApi::Anthropic => anthropic::answer(&body),
        AiApi::Ollama => ollama::answer(&body, key),
    }
}

/// A server's own words, as an error shows them: without control characters, with `key` blanked
/// out (what an error says is shown, and may be logged), and cut short, in that order: no
/// character taken out can join a key back together, and no cut leaves part of one.
pub(crate) fn quoted(said: &str, key: Option<&str>) -> String {
    blanked(said, key).chars().take(MAX_ERROR).collect::<String>().trim().to_string()
}

/// `said` without control characters, then `key` blanked out of it, and the start of one where
/// it ends (words quoting it that were cut short before they came here).
fn blanked(said: &str, key: Option<&str>) -> String {
    let clean: String = said.chars().filter(|c| !c.is_control()).collect();
    let Some(k) = key.filter(|k| !k.is_empty()) else { return clean };
    let mut clean = clean.replace(k, "…");
    let start = (KEY_START..k.len()).rev().filter(|n| k.is_char_boundary(*n)).find(|n| clean.ends_with(k.get(..*n).unwrap_or(k)));
    if let Some(n) = start {
        clean.truncate(clean.len().saturating_sub(n));
        clean.push('…');
    }
    clean
}

/// An error from asking a model, `key` kept out of it: the network layer's own errors quote what
/// a server sent (a status line it couldn't read, cut short), which could hold the key, whole
/// or in part. One that does says less.
fn keyless(e: NetError, key: Option<&str>) -> NetError {
    let said = e.to_string();
    let clean: String = said.chars().filter(|c| !c.is_control()).collect();
    if blanked(&said, key) == clean {
        return e;
    }
    NetError::Protocol("the model's server sent an answer that couldn't be read".into())
}

/// The server's API address without its trailing `/`: https, or plain http to this computer
/// alone, as Graph, EWS and DAV are. A key or mail sent in clear to another computer could be
/// read on the way.
fn address(url: &str) -> Result<String> {
    let parsed = Url::parse(url)?;
    if !parsed.https && !http::is_loopback(&parsed.host) {
        return Err(NetError::Protocol("a model's server is reached over https, unless it's on this computer".into()));
    }
    Ok(url.trim().trim_end_matches('/').to_string())
}

/// A request posting `body` to `url` with `headers`, its answer at most [`MAX_ANSWER`].
/// A chat's temperature, as the servers take it (0.7 for 70 hundredths), if it has one.
fn temperature(chat: &AiChat) -> Option<Value> {
    chat.temperature.map(|t| serde_json::json!(f64::from(t) / 100.0))
}

fn post(url: String, headers: &[(&str, &str)], body: &Value) -> Request {
    let req = Request::post(&url, "application/json", body.to_string().into_bytes(), MAX_ANSWER);
    headers.iter().fold(req, |r, (name, value)| r.header(name, value))
}

fn context_rejection(error: &Value) -> bool {
    ["code", "type"].iter().any(|key| matches!(error.get(key).and_then(Value::as_str), Some("context_length_exceeded" | "context_window_exceeded")))
        || (error.get("type").and_then(Value::as_str) == Some("invalid_request_error")
            && error.get("message").and_then(Value::as_str).is_some_and(|m| m.starts_with("prompt is too long:")))
}

/// Why the server said no: its status, and its own words when it gave them (OpenAI's and
/// Anthropic's `error.message`, Ollama's `error`), [`quoted`].
fn refused(resp: &Response, key: Option<&str>) -> NetError {
    let parsed = serde_json::from_slice::<Value>(&resp.body).ok();
    if matches!(resp.status, 400 | 413 | 422) && parsed.as_ref().and_then(|v| v.get("error")).is_some_and(context_rejection) {
        return NetError::ModelContextFull;
    }
    let said = parsed.and_then(|v| {
        let e = v.get("error")?;
        e.get("message").and_then(Value::as_str).or_else(|| e.as_str()).map(str::to_string)
    });
    let said = quoted(&said.unwrap_or_default(), key);
    let used_up = resp.status == 402 || (resp.status == 429 && parsed_error(&resp.body).is_some_and(|e| credit_used_up(&e)));
    let what = match resp.status {
        _ if used_up => "the account's credit or spending limit is used up".to_string(),
        401 | 403 => "the key was refused".to_string(),
        404 => "no such model or address".to_string(),
        429 => "too many requests: the server is busy".to_string(),
        s => format!("HTTP {s}"),
    };
    let why = if said.is_empty() { format!("the model's server: {what}") } else { format!("the model's server: {what}: {said}") };
    // Busy, or failing on its side: that may pass, and the question is asked again. Credit used
    // up doesn't pass by waiting.
    if !used_up && (resp.status == 429 || (500..600).contains(&resp.status)) { NetError::Later(why) } else { NetError::No(why) }
}

fn parsed_error(body: &[u8]) -> Option<Value> {
    serde_json::from_slice::<Value>(body).ok()?.get("error").cloned()
}

/// A 429's error that says the account's credit or spending limit is used up, not that the
/// server is busy: Anthropic's `details.error_code`, OpenAI's `code` (or `type`).
fn credit_used_up(error: &Value) -> bool {
    const USED_UP: [&str; 5] = [
        "enforced_spend_limit_reached",
        "insufficient_quota",
        "credit_balance_exhausted",
        "project_spend_limit_exceeded",
        "organization_spend_limit_exceeded",
    ];
    let code = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|c| USED_UP.contains(&c));
    code(error.get("details").and_then(|d| d.get("error_code"))) || code(error.get("code")) || code(error.get("type"))
}

/// Why a stream stopped, in the server's words when it gave them ([`quoted`]).
fn stopped(said: &str, key: Option<&str>) -> String {
    let said = quoted(said, key);
    if said.is_empty() { "the model's server stopped".into() } else { format!("the model's server stopped: {said}") }
}

/// A number the server counted, when it gave one.
fn count(v: &Value, name: &str) -> Option<u64> {
    v.get(name).and_then(Value::as_u64)
}
