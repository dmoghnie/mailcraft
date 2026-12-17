//! A profile's temperature and how much its model thinks, told each server in its own words;
//! neither set, nothing is said and the model does as it does.

use super::*;
use mailcraft_model::AiEffort;

fn tuned(effort: AiEffort) -> AiChat {
    AiChat { temperature: Some(70), effort: Some(effort), ..chat() }
}

#[test]
fn openais_format_takes_the_temperature_and_reasoning_effort() {
    let b = sent(AiApi::OpenAi, &tuned(AiEffort::High));
    assert_eq!((&b["temperature"], &b["reasoning_effort"]), (&json!(0.7), &json!("high")), "{b}");
    assert_eq!(sent(AiApi::OpenAi, &tuned(AiEffort::Off))["reasoning_effort"], "none");
    let plain = sent(AiApi::OpenAi, &chat());
    assert!(plain.get("temperature").is_none() && plain.get("reasoning_effort").is_none(), "{plain}");
}

/// A model on a server elsewhere that speaks Anthropic's format, not named as Claude's: the
/// effort as asked, off as thinking turned off. No temperature, which no model takes since API
/// version 2026-10-21.
#[test]
fn anthropics_format_takes_the_effort_or_thinking_off() {
    let b = sent(AiApi::Anthropic, &tuned(AiEffort::Medium));
    assert_eq!(b["output_config"], json!({"effort": "medium"}), "{b}");
    assert!(b.get("thinking").is_none() && b.get("temperature").is_none(), "{b}");
    let off = sent(AiApi::Anthropic, &tuned(AiEffort::Off));
    assert_eq!(off["thinking"], json!({"type": "disabled"}), "{off}");
    assert!(off.get("output_config").is_none(), "{off}");
    assert_eq!(sent(AiApi::Anthropic, &tuned(AiEffort::Max))["output_config"], json!({"effort": "max"}));
    let plain = sent(AiApi::Anthropic, &chat());
    assert!(["temperature", "thinking", "output_config"].iter().all(|k| plain.get(k).is_none()), "{plain}");
}

/// The request for `model` in Anthropic's format, asked with `effort` (a temperature set too).
fn claude(model: &str, effort: Option<AiEffort>) -> Value {
    let e = AiEndpoint { api: AiApi::Anthropic, url: "https://models.example/v1".into(), model: model.into() };
    let chat = AiChat { temperature: Some(70), effort, ..chat() };
    serde_json::from_slice(&anthropic::request("https://models.example/v1", &e, None, &chat, false).body).unwrap()
}

/// Each Claude is told as its generation takes it: those that think unasked are asked for a
/// summary of it (they'd send it empty), and never told not to think where that's refused;
/// a level past what a model has is the most it has. Never a temperature.
#[test]
fn each_claude_is_told_how_much_to_think_as_it_takes_it() {
    let summed = json!({"type": "adaptive", "display": "summarized"});
    let opus = |e| claude("claude-opus-5-5", e);
    assert_eq!((&opus(None)["thinking"], opus(None).get("output_config")), (&summed, None));
    let off = opus(Some(AiEffort::Off));
    assert_eq!((off.get("thinking"), &off["output_config"]), (None, &json!({"effort": "low"})), "disabled is a 400 there: {off}");
    let xhigh = opus(Some(AiEffort::XHigh));
    assert_eq!((&xhigh["thinking"], &xhigh["output_config"]), (&summed, &json!({"effort": "xhigh"})));
    assert_eq!(claude("claude-sonnet-5-5", Some(AiEffort::Off))["thinking"], json!({"type": "between_tools"}));
    // Claude 4.8 thinks only when asked: nothing said, it doesn't; a level asks it to.
    let opus48 = |e| claude("claude-opus-4-8", e);
    assert!(opus48(None).get("thinking").is_none());
    assert_eq!(opus48(Some(AiEffort::Off))["thinking"], json!({"type": "disabled"}));
    assert_eq!((&opus48(Some(AiEffort::Max))["thinking"], &opus48(Some(AiEffort::Max))["output_config"]), (&summed, &json!({"effort": "max"})));
    // 4.6 has no xhigh; Opus 4.5 no adaptive thinking, and nothing past high; Haiku 4.5 and
    // Sonnet 4.5 refuse any effort (a 400), so a level isn't said to them.
    assert_eq!(claude("claude-sonnet-4-6", Some(AiEffort::XHigh))["output_config"], json!({"effort": "high"}));
    let opus45 = claude("claude-opus-4-5", Some(AiEffort::Max));
    assert_eq!((opus45.get("thinking"), &opus45["output_config"]), (None, &json!({"effort": "high"})));
    for model in ["claude-haiku-4-5", "claude-sonnet-4-5-20250929"] {
        let older = claude(model, Some(AiEffort::Max));
        assert!(older.get("thinking").is_none() && older.get("output_config").is_none(), "{model}: {older}");
        assert_eq!(claude(model, Some(AiEffort::Off))["thinking"], json!({"type": "disabled"}));
    }
    for model in ["claude-opus-5-5", "claude-opus-4-8", "claude-haiku-4-5", "small-model"] {
        assert!(claude(model, Some(AiEffort::Low)).get("temperature").is_none(), "{model}");
    }
}

#[test]
fn levels_past_high_go_to_openai_as_named_and_to_ollama_as_high() {
    assert_eq!(sent(AiApi::OpenAi, &tuned(AiEffort::XHigh))["reasoning_effort"], "xhigh");
    assert_eq!(sent(AiApi::OpenAi, &tuned(AiEffort::Max))["reasoning_effort"], "max");
    assert_eq!(sent(AiApi::Ollama, &tuned(AiEffort::Max))["think"], "high");
}

#[test]
fn ollamas_own_format_takes_the_temperature_and_think() {
    let b = sent(AiApi::Ollama, &tuned(AiEffort::Low));
    assert_eq!((&b["options"]["temperature"], &b["think"]), (&json!(0.7), &json!("low")), "{b}");
    assert_eq!(sent(AiApi::Ollama, &tuned(AiEffort::Off))["think"], false);
    let plain = sent(AiApi::Ollama, &chat());
    assert!(plain.get("think").is_none() && plain["options"].get("temperature").is_none(), "{plain}");
}
