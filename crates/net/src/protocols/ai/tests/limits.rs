//! How much a model takes in, as its server says (fork issue 146): Ollama's `api/show` read for
//! the model's trained length and its own `num_ctx`; llama.cpp's `props` and `models` for its
//! fixed `n_ctx` and the model's trained length; other servers not asked; numbers that aren't
//! ones left out; the key never shown in an error.

use super::*;
use mailcraft_model::ModelLimits;

#[test]
fn ollama_says_what_the_model_was_made_for_and_its_own_setting() {
    let server = ModelServer::start();
    let show = json!({
        "parameters": "top_k                          20\nnum_ctx                        131072\ntemperature                    1",
        "model_info": {"general.architecture": "qwen4_moe", "qwen4_moe.context_length": 1_048_576, "qwen4_moe.block_count": 40}
    });
    server.then("200 OK", &show.to_string());
    let got = limits(&endpoint(&server, AiApi::Ollama), Some(KEY)).unwrap();
    assert_eq!(got, ModelLimits { trained: Some(1_048_576), server: Some(131_072), fixed: false });
    let seen = server.seen();
    let r = seen.first().unwrap();
    assert!(r.target.ends_with("/api/show") && !r.target.contains("/v1/"), "{}", r.target);
    assert_eq!(r.body["model"], "small-model");
    assert_eq!(r.header("Authorization"), Some(format!("Bearer {KEY}").as_str()));
}

#[test]
fn ollama_without_a_setting_of_its_own_gives_the_servers() {
    let server = ModelServer::start();
    server.then(
        "200 OK",
        &json!({"parameters": "top_k 20", "model_info": {"gemma4.context_length": 262_144}, "serving_context_length": 65_536}).to_string(),
    );
    let got = limits(&endpoint(&server, AiApi::Ollama), None).unwrap();
    assert_eq!(got, ModelLimits { trained: Some(262_144), server: Some(65_536), fixed: false });
}

#[test]
fn llama_cpps_setting_is_fixed_and_its_model_made_for_more() {
    let server = ModelServer::start();
    server.then("200 OK", &json!({"default_generation_settings": {"n_ctx": 65_536}, "total_slots": 1}).to_string());
    server.then("200 OK", &json!({"data": [{"id": "anything.gguf", "meta": {"n_ctx_train": 262_144}}]}).to_string());
    let got = limits(&endpoint(&server, AiApi::OpenAi), Some(KEY)).unwrap();
    assert_eq!(got, ModelLimits { trained: Some(262_144), server: Some(65_536), fixed: true });
    let targets: Vec<String> = server.seen().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/props", "/v1/models"]);
}

/// Another OpenAI-compatible server (no `props`), Anthropic's, and any not on this computer say
/// nothing, and the last two aren't asked.
#[test]
fn other_servers_say_nothing() {
    let server = ModelServer::start();
    server.then("404 Not Found", "{}");
    assert_eq!(limits(&endpoint(&server, AiApi::OpenAi), None).unwrap(), ModelLimits::default());
    assert_eq!(server.seen().len(), 1, "models not asked after props");
    let quiet = ModelServer::start();
    assert_eq!(limits(&endpoint(&quiet, AiApi::Anthropic), Some(KEY)).unwrap(), ModelLimits::default());
    let cloud = AiEndpoint { api: AiApi::OpenAi, url: "https://api.example.com/v1".into(), model: "m".into() };
    assert_eq!(limits(&cloud, Some(KEY)).unwrap(), ModelLimits::default());
    assert!(quiet.seen().is_empty());
}

#[test]
fn a_server_that_refuses_says_why_without_the_key() {
    let server = ModelServer::start();
    server.then("401 Unauthorized", &json!({"error": format!("bad key {KEY}")}).to_string());
    let e = limits(&endpoint(&server, AiApi::Ollama), Some(KEY)).unwrap_err().to_string();
    assert!(e.contains("the key was refused") && !e.contains(KEY), "{e}");
    let unknown = ModelServer::start();
    unknown.then("404 Not Found", r#"{"error": "model 'small-model' not found"}"#);
    let e = limits(&endpoint(&unknown, AiApi::Ollama), None).unwrap_err().to_string();
    assert!(e.contains("doesn't know this model"), "{e}");
}

/// What isn't a number of tokens is left out: negative, a word, past the most, zero.
#[test]
fn numbers_that_arent_ones_are_left_out() {
    for junk in [json!(-1), json!("131072"), json!(1e20), json!(0), json!(LIMIT_MOST + 1), json!(null)] {
        let props = json!({"default_generation_settings": {"n_ctx": junk}}).to_string();
        assert_eq!(read_limits(AiApi::OpenAi, props.as_bytes()).unwrap(), ModelLimits::default(), "{junk}");
        let show = json!({"parameters": format!("num_ctx {junk}"), "model_info": {"x.context_length": junk}}).to_string();
        assert_eq!(read_limits(AiApi::Ollama, show.as_bytes()).unwrap(), ModelLimits::default(), "{junk}");
    }
    assert!(read_limits(AiApi::Ollama, b"not json").is_err());
    assert_eq!(read_limits(AiApi::Ollama, b"[]").unwrap(), ModelLimits::default());
}
