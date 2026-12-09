//! What a model's server says its model takes in: asked when a profile is saved or tested and
//! once a run before its first question, kept for its address and model, and what a chat is
//! fitted into follows it, never past what the server takes.

use mailcraft_model::{AiApi, AiDone, AiEndpoint, AiWork, Event, Job, ModelLimits};
use serde_json::json;

use crate::Session;
use crate::tests::sample_session;

/// The limits jobs queued: profile, address and model.
fn asked(s: &mut Session) -> Vec<(String, AiEndpoint)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Ai { work: AiWork::Limits { profile, endpoint, .. } } => Some((profile, endpoint)),
            _ => None,
        })
        .collect()
}

fn ollama(s: &mut Session, model: &str, context: u32) -> String {
    let v = json!({"name": "Ollama", "api": "ollama", "url": "http://localhost:11434", "model": model, "context": context});
    s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string()
}

fn said(s: &mut Session, id: &str, limits: Option<ModelLimits>, error: Option<&str>) {
    let endpoint = s.prefs.ai.profile(id).unwrap().endpoint.clone();
    s.apply(Event::Ai { done: AiDone::Limits { profile: id.into(), endpoint, limits, error: error.map(str::to_string) } });
}

fn takes_in(s: &Session, id: &str) -> u32 {
    s.prefs.ai.profile(id).unwrap().takes_in()
}

/// Saved or tested, a profile's server is asked; Anthropic's API, which says nothing, isn't.
#[test]
fn a_saved_or_tested_profile_asks_its_server() {
    let mut s = sample_session("limits-asked");
    let p = ollama(&mut s, "qwen4", 0);
    assert_eq!(asked(&mut s), [(p.clone(), AiEndpoint { api: AiApi::Ollama, url: "http://localhost:11434".into(), model: "qwen4".into() })]);
    s.run("ai.test", &json!({"profile": p})).unwrap();
    assert_eq!(asked(&mut s).len(), 1, "tested, asked again");
    // Another run, not known yet: tested, asked once (not again with the test's question).
    s.ai.limits_asked.clear();
    s.run("ai.test", &json!({"profile": p})).unwrap();
    assert_eq!(asked(&mut s).len(), 1, "once");
    let v = json!({"name": "Claude", "api": "anthropic", "url": "https://api.anthropic.com/v1", "model": "claude", "key": "sk-a"});
    s.run("ai.saveProfile", &v).unwrap();
    assert!(asked(&mut s).is_empty());
}

/// A profile's server is asked once a run, with its first question, known or not.
#[test]
fn a_profile_not_known_is_asked_about_once_a_run() {
    let mut s = sample_session("limits-first");
    s.run("ai.allow", &json!({"account": "sample", "reach": "local"})).unwrap();
    let p = ollama(&mut s, "qwen4", 0);
    s.take_jobs();
    // Another run: nothing asked yet.
    s.ai.limits_asked.clear();
    let ask = |s: &mut Session| s.run("ai.ask", &json!({"account": "sample", "question": "Hi", "purpose": "summary"})).unwrap();
    ask(&mut s);
    assert_eq!(asked(&mut s).len(), 1, "with the first question");
    ask(&mut s);
    assert!(asked(&mut s).is_empty(), "once a run");
    // Known, asked again in another run: a server started again with another setting is followed.
    said(&mut s, &p, Some(ModelLimits { trained: Some(262_144), server: Some(8_192), fixed: true }), None);
    s.ai.limits_asked.clear();
    ask(&mut s);
    assert_eq!(asked(&mut s).len(), 1, "asked again in another run");
    said(&mut s, &p, Some(ModelLimits { trained: Some(262_144), server: Some(65_536), fixed: true }), None);
    assert_eq!(takes_in(&s, &p), 65_536);
}

/// An empty context is what the server says: Ollama's model's own setting, else what it was
/// made for up to 131072; llama.cpp's fixed setting; else 32768. A number typed is used, but
/// never past what the server takes.
#[test]
fn what_the_server_says_sets_the_context() {
    let mut s = sample_session("limits-context");
    let p = ollama(&mut s, "qwen4", 0);
    assert_eq!(takes_in(&s, &p), crate::CONTEXT_AT_FIRST);
    said(&mut s, &p, Some(ModelLimits { trained: Some(1_048_576), server: Some(65_536), fixed: false }), None);
    assert_eq!(takes_in(&s, &p), 65_536);
    said(&mut s, &p, Some(ModelLimits { trained: Some(1_048_576), server: None, fixed: false }), None);
    assert_eq!(takes_in(&s, &p), crate::CONTEXT_AUTO_MOST);
    said(&mut s, &p, Some(ModelLimits { trained: Some(8_192), server: None, fixed: false }), None);
    assert_eq!(takes_in(&s, &p), 8_192);
    said(&mut s, &p, Some(ModelLimits { trained: Some(262_144), server: Some(40_960), fixed: true }), None);
    assert_eq!(takes_in(&s, &p), 40_960);
    // Typed: its own, never past the fixed setting, nor what the model was made for.
    let v = json!({"id": p, "name": "Ollama", "api": "ollama", "url": "http://localhost:11434", "model": "qwen4", "context": 200_000});
    s.run("ai.saveProfile", &v).unwrap();
    assert_eq!(takes_in(&s, &p), 40_960, "past the server's fixed setting");
    said(&mut s, &p, Some(ModelLimits { trained: Some(1_048_576), server: Some(65_536), fixed: false }), None);
    assert_eq!(takes_in(&s, &p), 200_000, "Ollama is told it, past its own setting");
    said(&mut s, &p, Some(ModelLimits { trained: Some(131_072), server: None, fixed: false }), None);
    assert_eq!(takes_in(&s, &p), 131_072, "never past what the model was made for");
}

/// What was said holds for the address and model it was said of: another model forgets it, and
/// what comes for the one before is dropped. Why nothing was said is kept until something is.
#[test]
fn another_model_forgets_what_its_server_said() {
    let mut s = sample_session("limits-forgotten");
    let p = ollama(&mut s, "qwen4", 0);
    let old = s.prefs.ai.profile(&p).unwrap().endpoint.clone();
    said(&mut s, &p, Some(ModelLimits { trained: Some(262_144), server: None, fixed: false }), None);
    s.run("ai.saveProfile", &json!({"id": p, "name": "Ollama", "api": "ollama", "url": "http://localhost:11434", "model": "qwen4"})).unwrap();
    assert!(s.prefs.ai.profile(&p).unwrap().limits.is_some(), "the same model keeps it");
    s.run("ai.saveProfile", &json!({"id": p, "name": "Ollama", "api": "ollama", "url": "http://localhost:11434", "model": "gemma"})).unwrap();
    assert_eq!(s.prefs.ai.profile(&p).unwrap().limits, None);
    let late = ModelLimits { trained: Some(4096), server: None, fixed: false };
    s.apply(Event::Ai { done: AiDone::Limits { profile: p.clone(), endpoint: old, limits: Some(late), error: None } });
    assert_eq!(s.prefs.ai.profile(&p).unwrap().limits, None, "said of the model before");
    said(&mut s, &p, None, Some("connection refused"));
    assert_eq!(s.ai.limits_errors.get(&p).map(String::as_str), Some("connection refused"));
    said(&mut s, &p, Some(ModelLimits::default()), None);
    assert!(!s.ai.limits_errors.contains_key(&p));
}
