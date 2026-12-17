//! Prompt caching: Anthropic's questions marked where the server keeps their start, the marks
//! and what they mark the same from a step to the next; and the tokens each format says it read
//! from its cache, or wrote to it, counted apart.

use super::*;
use mailcraft_model::{AiTool, AiToolCall, AiToolResult};

const MARK: &str = "cache_control";

fn tool() -> AiTool {
    AiTool { name: "search_mail".into(), description: "Search the mail".into(), schema: json!({"type": "object", "properties": {}}) }
}

/// An assistant's chat with a tool, `steps` calls in: each a call and what it gave back.
fn chat_at(steps: usize) -> AiChat {
    let mut turns = vec![AiTurn::user("Find the invoice")];
    for n in 0..steps {
        let mut call = AiTurn::assistant("");
        call.calls = vec![AiToolCall { id: format!("c{n}"), name: "search_mail".into(), input: json!({"query": "invoice"}) }];
        let mut back = AiTurn::user("");
        back.results = vec![AiToolResult { id: format!("c{n}"), content: format!("{n} found"), error: false }];
        turns.extend([call, back]);
    }
    AiChat { system: "Help with mail.".into(), turns, max_tokens: 512, tools: vec![tool()], ..AiChat::default() }
}

/// The paths of the blocks a request marks.
fn marks(body: &Value) -> Vec<String> {
    let mut at = Vec::new();
    for (k, list) in [("tools", &body["tools"]), ("system", &body["system"])] {
        for (n, b) in list.as_array().into_iter().flatten().enumerate() {
            if b.get(MARK).is_some() {
                at.push(format!("{k}/{n}"));
            }
        }
    }
    for (m, msg) in body["messages"].as_array().into_iter().flatten().enumerate() {
        for (n, b) in msg["content"].as_array().into_iter().flatten().enumerate() {
            if b.get(MARK).is_some() {
                at.push(format!("messages/{m}/{n}"));
            }
        }
    }
    at
}

#[test]
fn the_instructions_and_a_chat_that_goes_on_are_marked_a_single_question_is_not() {
    let b = sent(AiApi::Anthropic, &chat_at(1));
    assert_eq!(marks(&b), ["system/0", "messages/2/0"], "{b}");
    assert_eq!(b["system"][0][MARK], json!({"type": "ephemeral"}));
    // One question, no tools: what's asked once isn't written to the cache.
    let once = sent(AiApi::Anthropic, &AiChat::ask("Is it spam?", "A message", 16));
    assert_eq!(marks(&once), ["system/0"], "{once}");
    // No instructions: the tools are what every question shares.
    let toolsy = sent(AiApi::Anthropic, &AiChat { system: String::new(), ..chat_at(0) });
    assert_eq!(marks(&toolsy), ["tools/0", "messages/0/0"], "{toolsy}");
    // Never more than the four the API takes; OpenAI's format carries none.
    assert!(marks(&sent(AiApi::Anthropic, &chat_at(5))).len() <= 4);
    assert!(!sent(AiApi::OpenAi, &chat_at(1)).to_string().contains(MARK));
}

/// A step's question begins byte for byte as the last one did, its marks aside; the
/// instructions and tools, marks and all, are the same; so the server reads the last step's
/// start from its cache, and says so, counted apart.
#[test]
fn each_step_begins_as_the_last_and_reads_it_from_the_cache() {
    let server = ModelServer::start();
    server.caching();
    let e = endpoint(&server, AiApi::Anthropic);
    let answers: Vec<AiAnswer> = (0..3).map(|steps| ask(&e, Some(KEY), &chat_at(steps)).unwrap()).collect();
    let seen = server.seen();
    for pair in seen.windows(2) {
        let (before, after) = (&pair[0].body, &pair[1].body);
        assert_eq!(before["system"].to_string(), after["system"].to_string());
        assert_eq!(before["tools"].to_string(), after["tools"].to_string());
        let (was, now) = (before["messages"].as_array().unwrap(), after["messages"].as_array().unwrap());
        assert!(was.len() < now.len());
        for (a, b) in was.iter().zip(now) {
            assert_eq!(anthropic::unmarked(a).to_string(), anthropic::unmarked(b).to_string());
        }
    }
    assert_eq!(answers[0].cache_read_tokens, Some(0), "nothing kept yet");
    assert!(answers[0].cache_write_tokens.unwrap() > 0);
    for a in &answers[1..] {
        let (read, written, all) = (a.cache_read_tokens.unwrap(), a.cache_write_tokens.unwrap(), a.input_tokens.unwrap());
        assert!(read > 0 && written > 0, "{a:?}");
        assert!(all > read + written, "what it read in all counts the cached part too: {all} {read} {written}");
    }
    // Streamed, the same.
    let streamed = ask_streamed(&e, Some(KEY), &chat_at(3), &mut |_, _| {}).unwrap();
    assert!(streamed.cache_read_tokens.unwrap() > 0, "{streamed:?}");
}

#[test]
fn anthropics_cached_tokens_are_read_whole_or_streamed() {
    let server = ModelServer::start();
    let usage = json!({"input_tokens": 50, "cache_read_input_tokens": 2000, "cache_creation_input_tokens": 300, "output_tokens": 7});
    server.then("200 OK", &json!({"content": [{"type": "text", "text": "Hi"}], "stop_reason": "end_turn", "usage": usage}).to_string());
    let a = ask(&endpoint(&server, AiApi::Anthropic), None, &chat()).unwrap();
    assert_eq!((a.input_tokens, a.cache_read_tokens, a.cache_write_tokens, a.output_tokens), (Some(2350), Some(2000), Some(300), Some(7)));
    let event = |name: &str, v: Value| format!("event: {name}\ndata: {v}\n\n");
    let start = json!({"input_tokens": 50, "cache_read_input_tokens": 2000, "cache_creation_input_tokens": 0, "output_tokens": 1});
    server.then_events(&[
        &event("message_start", json!({"type": "message_start", "message": {"usage": start}})),
        &event("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
        &event("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Hi"}})),
        // The end's count, the whole as it ended: a part left out stays as it was.
        &event(
            "message_delta",
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"cache_creation_input_tokens": 120, "output_tokens": 9}}),
        ),
        &event("message_stop", json!({"type": "message_stop"})),
    ]);
    let a = ask_streamed(&endpoint(&server, AiApi::Anthropic), None, &chat(), &mut |_, _| {}).unwrap();
    assert_eq!((a.input_tokens, a.cache_read_tokens, a.cache_write_tokens, a.output_tokens), (Some(2170), Some(2000), Some(120), Some(9)));
}

#[test]
fn openais_cached_tokens_are_read_whole_or_streamed_and_its_cache_key_sent() {
    let server = ModelServer::start();
    let usage = json!({"prompt_tokens": 2000, "completion_tokens": 7, "prompt_tokens_details": {"cached_tokens": 1536}});
    server.then("200 OK", &json!({"choices": [{"message": {"content": "Hi"}, "finish_reason": "stop"}], "usage": usage}).to_string());
    let a = ask(&endpoint(&server, AiApi::OpenAi), None, &chat()).unwrap();
    assert_eq!((a.input_tokens, a.cache_read_tokens, a.cache_write_tokens), (Some(2000), Some(1536), None), "its prompt_tokens count them already");
    // DeepSeek's own name for them, streamed.
    let chunk = |v: Value| format!("data: {v}\n\n");
    server.then_events(&[
        &chunk(json!({"choices": [{"index": 0, "delta": {"content": "Hi"}, "finish_reason": "stop"}]})),
        &chunk(json!({"choices": [], "usage": {"prompt_tokens": 900, "completion_tokens": 3, "prompt_cache_hit_tokens": 640}})),
        "data: [DONE]\n\n",
    ]);
    let a = ask_streamed(&endpoint(&server, AiApi::OpenAi), None, &chat(), &mut |_, _| {}).unwrap();
    assert_eq!((a.input_tokens, a.cache_read_tokens), (Some(900), Some(640)));
    // OpenAI's own server is given a cache key, the same for questions that begin the same;
    // another server, which may refuse a field it doesn't know, none.
    assert!(sent(AiApi::OpenAi, &chat()).get("prompt_cache_key").is_none());
    let openai = |c: &AiChat| {
        let e = AiEndpoint { api: AiApi::OpenAi, url: "https://api.openai.com/v1".into(), model: "m".into() };
        let body: Value = serde_json::from_slice(&openai::request("https://api.openai.com/v1", &e, None, c, false).body).unwrap();
        body["prompt_cache_key"].as_str().unwrap().to_string()
    };
    assert_eq!(openai(&chat_at(0)), openai(&chat_at(2)));
    assert_ne!(openai(&chat_at(0)), openai(&chat()));
    assert!(openai(&chat()).starts_with("mailcraft-"));
}
