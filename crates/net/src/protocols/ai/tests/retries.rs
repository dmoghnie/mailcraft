//! A question its server said no to for a while is asked again after as long as the server
//! asked (in the tests, a second is 20 ms), streamed or not; one whose account's credit is used
//! up isn't, however its server words it.

use super::*;
use std::time::{Duration, Instant};

const BUSY: &str = r#"{"type": "error", "error": {"type": "rate_limit_error", "message": "slow down"}}"#;
/// The tests' second.
const SECOND: Duration = Duration::from_millis(20);

#[test]
fn the_wait_the_server_asked_is_waited_then_it_answers() {
    let server = ModelServer::start();
    server.then_headed("429 Too Many Requests", &[("retry-after", "10")], BUSY);
    let start = Instant::now();
    let a = ask(&endpoint(&server, AiApi::Anthropic), Some(KEY), &chat()).unwrap();
    assert_eq!((a.text.as_str(), server.seen().len()), ("You said: hello", 2));
    // Ten of its seconds, never the first backoff's two or three.
    assert!(start.elapsed() >= SECOND * 10, "{:?}", start.elapsed());
    // Streamed, and overloaded (Anthropic's 529), the same.
    server.then_headed("529 Overloaded", &[("retry-after", "6")], r#"{"type": "error", "error": {"type": "overloaded_error", "message": "busy"}}"#);
    let start = Instant::now();
    let a = ask_streamed(&endpoint(&server, AiApi::Anthropic), Some(KEY), &chat(), &mut |_, _| {}).unwrap();
    assert_eq!(a.text, "You said: hello");
    assert!(start.elapsed() >= SECOND * 6, "{:?}", start.elapsed());
}

/// Asked to wait longer than a question waits in all, it isn't asked again: its fallback, or
/// the person, is.
#[test]
fn a_wait_too_long_isnt_waited() {
    let server = ModelServer::start();
    server.then_headed("429 Too Many Requests", &[("retry-after", "3600")], BUSY);
    let start = Instant::now();
    let e = ask(&endpoint(&server, AiApi::OpenAi), None, &chat()).unwrap_err().to_string();
    assert!(e.contains("too many requests"), "{e}");
    assert_eq!(server.seen().len(), 1);
    assert!(start.elapsed() < SECOND * 10, "{:?}", start.elapsed());
}

/// Credit or a spending limit used up comes as a 429 too, but waiting won't help: it's said
/// apart, and not asked again.
#[test]
fn credit_used_up_isnt_asked_again() {
    let server = ModelServer::start();
    let spend = json!({"type": "error", "error": {"type": "rate_limit_error", "message": "You have reached your API usage limits.",
                       "details": {"error_code": "enforced_spend_limit_reached"}}});
    let quota = json!({"error": {"message": "You exceeded your current quota.", "type": "insufficient_quota", "code": "insufficient_quota"}});
    for (api, body) in [(AiApi::Anthropic, spend), (AiApi::OpenAi, quota)] {
        let before = server.seen().len();
        server.then("429 Too Many Requests", &body.to_string());
        let e = ask(&endpoint(&server, api), None, &chat()).unwrap_err().to_string();
        assert!(e.contains("credit or spending limit is used up"), "{e}");
        assert_eq!(server.seen().len(), before + 1, "asked once");
    }
}

/// Anthropic may say it's overloaded in the stream itself, after its head said yes: before any
/// of the answer came, the question is asked again, as for a 529; once some came, it isn't.
#[test]
fn overloaded_in_the_stream_is_asked_again_before_any_answer_came() {
    let event = |name: &str, v: Value| format!("event: {name}\ndata: {v}\n\n");
    let overloaded = event("error", json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}));
    let start = event("message_start", json!({"type": "message_start", "message": {"usage": {"input_tokens": 9}}}));
    let server = ModelServer::start();
    server.then_events(&[&start, &overloaded]);
    let a = ask_streamed(&endpoint(&server, AiApi::Anthropic), Some(KEY), &chat(), &mut |_, _| {}).unwrap();
    assert_eq!((a.text.as_str(), server.seen().len()), ("You said: hello", 2));
    let text = event("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Partly"}}));
    server.then_events(&[&start, &text, &overloaded]);
    let e = ask_streamed(&endpoint(&server, AiApi::Anthropic), Some(KEY), &chat(), &mut |_, _| {}).unwrap_err().to_string();
    assert!(e.contains("Overloaded"), "{e}");
    assert_eq!(server.seen().len(), 3, "not asked again once some came");
}
