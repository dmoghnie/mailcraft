//! A Claude model's thinking, signed (and redacted), kept from its answer, whole or streamed,
//! and sent back unchanged with its turn, where it came among what it said: the API asks for
//! that when a model thinks between its tool calls.

use super::*;
use mailcraft_model::{AiThought, AiToolResult};

/// An answer that thought, said a word, thought again (redacted), then called a tool.
fn blocks() -> Value {
    json!([
        {"type": "thinking", "thinking": "Find it first.", "signature": "sig-one"},
        {"type": "text", "text": "Looking."},
        {"type": "redacted_thinking", "data": "opaque-data"},
        {"type": "tool_use", "id": "toolu_1", "name": "search_mail", "input": {"query": "invoice"}}
    ])
}

/// The next question after `answer`: its turn, with its calls and thinking, then the call's
/// result.
fn after(answer: &AiAnswer) -> AiChat {
    let mut said = AiTurn::assistant(&answer.text);
    (said.calls, said.thoughts) = (answer.calls.clone(), answer.thoughts.clone());
    let mut back = AiTurn::user("");
    back.results = vec![AiToolResult { id: "toolu_1".into(), content: "1 found".into(), error: false }];
    AiChat { turns: vec![AiTurn::user("Find the invoice"), said, back], ..chat() }
}

/// The assistant's message of `chat` as Anthropic's format sends it.
fn sent_back(chat: &AiChat) -> Value {
    anthropic::unmarked(&sent(AiApi::Anthropic, chat)["messages"][1]["content"])
}

#[test]
fn thinking_from_a_whole_answer_goes_back_unchanged_in_its_place() {
    let server = ModelServer::start();
    server.then("200 OK", &json!({"content": blocks(), "stop_reason": "tool_use", "usage": {"input_tokens": 9, "output_tokens": 9}}).to_string());
    let a = ask(&endpoint(&server, AiApi::Anthropic), None, &chat()).unwrap();
    assert_eq!(a.thinking, "Find it first.", "the redacted one has nothing to show");
    assert_eq!(a.thoughts.len(), 2);
    assert_eq!((a.thoughts[0].at, a.thoughts[0].signature.as_str()), (0, "sig-one"));
    assert_eq!((a.thoughts[1].at, a.thoughts[1].redacted.as_str()), (2, "opaque-data"));
    assert_eq!(sent_back(&after(&a)), blocks());
}

#[test]
fn thinking_streamed_is_built_with_its_signature_and_goes_back_the_same() {
    let server = ModelServer::start();
    let event = |name: &str, v: Value| format!("event: {name}\ndata: {v}\n\n");
    let start = |i: u64, block: Value| event("content_block_start", json!({"type": "content_block_start", "index": i, "content_block": block}));
    let delta = |i: u64, d: Value| event("content_block_delta", json!({"type": "content_block_delta", "index": i, "delta": d}));
    let stop = |i: u64| event("content_block_stop", json!({"type": "content_block_stop", "index": i}));
    server.then_events(&[
        &event("message_start", json!({"type": "message_start", "message": {"usage": {"input_tokens": 9}}})),
        &start(0, json!({"type": "thinking", "thinking": "", "signature": ""})),
        &delta(0, json!({"type": "thinking_delta", "thinking": "Find "})),
        &delta(0, json!({"type": "thinking_delta", "thinking": "it first."})),
        &delta(0, json!({"type": "signature_delta", "signature": "sig-one"})),
        &stop(0),
        &start(1, json!({"type": "text", "text": ""})),
        &delta(1, json!({"type": "text_delta", "text": "Looking."})),
        &stop(1),
        &start(2, json!({"type": "redacted_thinking", "data": "opaque-data"})),
        &stop(2),
        &start(3, json!({"type": "tool_use", "id": "toolu_1", "name": "search_mail", "input": {}})),
        &delta(3, json!({"type": "input_json_delta", "partial_json": "{\"query\": \"invoice\"}"})),
        &stop(3),
        &event("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 9}})),
        &event("message_stop", json!({"type": "message_stop"})),
    ]);
    let mut thought = String::new();
    let a = ask_streamed(&endpoint(&server, AiApi::Anthropic), None, &chat(), &mut |_, t| thought.push_str(t)).unwrap();
    assert_eq!((thought.as_str(), a.thinking.as_str()), ("Find it first.", "Find it first."), "shown as it came");
    assert_eq!(sent_back(&after(&a)), blocks());
}

/// Thinking cut short has no signature, and the API refuses one without: it isn't sent back.
/// Thinking kept with an answer of no calls goes back too; OpenAI's format sends none.
#[test]
fn unsigned_thinking_isnt_sent_back_and_other_formats_send_none() {
    let mut said = AiTurn::assistant("Done.");
    said.thoughts = vec![
        AiThought { at: 0, thinking: "cut sh".into(), ..AiThought::default() },
        AiThought { at: 0, thinking: "whole".into(), signature: "sig".into(), ..AiThought::default() },
    ];
    let c = AiChat { turns: vec![AiTurn::user("Hi"), said, AiTurn::user("Thanks")], ..chat() };
    assert_eq!(sent_back(&c), json!([{"type": "thinking", "thinking": "whole", "signature": "sig"}, {"type": "text", "text": "Done."}]));
    let openai = sent(AiApi::OpenAi, &c).to_string();
    assert!(!openai.contains("sig") && !openai.contains("whole"), "{openai}");
}

/// Thinking its server refuses (bound to a start since sent otherwise) costs the question
/// nothing: asked once more without the thinking, whole or streamed. Another 400 isn't asked
/// again, nor one in a question that sent no thinking.
#[test]
fn thinking_refused_is_left_out_and_the_question_asked_again() {
    const REFUSED: &str = r#"{"type": "error", "error": {"type": "invalid_request_error", "message": "messages.1.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation."}}"#;
    let mut said = AiTurn::assistant("Done.");
    said.thoughts = vec![AiThought { at: 0, thinking: "whole".into(), signature: "sig".into(), ..AiThought::default() }];
    let c = AiChat { turns: vec![AiTurn::user("Hi"), said, AiTurn::user("Thanks")], ..chat() };
    let server = ModelServer::start();
    let thought = |n: usize| server.seen()[n].body["messages"][1]["content"].to_string().contains("\"thinking\"");
    server.then("400 Bad Request", REFUSED);
    let a = ask(&endpoint(&server, AiApi::Anthropic), None, &c).unwrap();
    assert_eq!(a.text, "You said: Thanks");
    assert_eq!(server.seen().len(), 2);
    assert!(thought(0) && !thought(1), "the second without it");
    server.then("400 Bad Request", REFUSED);
    let a = ask_streamed(&endpoint(&server, AiApi::Anthropic), None, &c, &mut |_, _| {}).unwrap();
    assert_eq!((a.text.as_str(), server.seen().len()), ("You said: Thanks", 4));
    assert!(thought(2) && !thought(3));
    // Refused for another reason, or with no thinking sent: said, not asked again.
    server.then("400 Bad Request", r#"{"type": "error", "error": {"type": "invalid_request_error", "message": "max_tokens: too large"}}"#);
    assert!(ask(&endpoint(&server, AiApi::Anthropic), None, &c).is_err());
    server.then("400 Bad Request", REFUSED);
    assert!(ask(&endpoint(&server, AiApi::Anthropic), None, &chat()).is_err());
    assert_eq!(server.seen().len(), 6);
}
