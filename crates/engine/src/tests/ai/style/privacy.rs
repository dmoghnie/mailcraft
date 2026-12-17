//! The writing style kept in memory (the owner's default): sealed as the facts are, with the
//! accounts whose sent mail it was learned from, and given only to a model that may be given
//! their mail. One learned from an account whose mail goes to models on this computer alone
//! never reaches a cloud model.

use std::sync::{Arc, Mutex};

use super::*;
use crate::chat_seal::{self, ChatKeychain};
use mailcraft_model::AiChat;

/// A keychain in memory.
#[derive(Default)]
struct Keychain(Mutex<Option<String>>);

impl ChatKeychain for Keychain {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, key: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(key.to_string());
        Ok(())
    }
}

/// A cloud provider's model, which the sample account's mail (local only) may not go to.
fn far(s: &mut Session) -> String {
    let v = json!({"name": "Cloud", "api": "openAi", "url": "https://models.studio.example/v1/", "model": "big"});
    s.run("ai.saveProfile", &v).unwrap()["id"].as_str().unwrap().to_string()
}

/// What the assistant's model is told, asked in a new chat (by `profile`, when named).
fn assistant_told(s: &mut Session, profile: Option<&str>) -> AiChat {
    let mut v = json!({"text": "Hello"});
    if let Some(p) = profile {
        v["profile"] = json!(p);
    }
    s.run("assistant.send", &v).unwrap();
    asked(s).pop().expect("a question").3
}

/// The style learned from the sample account's sent mail, by the model on this computer.
fn learned(s: &mut Session) {
    s.run("ai.learnStyle", &json!({})).unwrap();
    let (id, ..) = asked(s).pop().expect("a question");
    answer(s, id, STYLE);
}

#[test]
fn a_style_learned_from_a_local_only_account_never_reaches_a_cloud_model() {
    let mut s = ready("ai-style-private");
    let cloud = far(&mut s);
    learned(&mut s);
    let shown = s.run("ai.style", &json!({})).unwrap();
    assert_eq!((shown["style"].as_str(), &shown["from"]), (Some(STYLE), &json!(["sample"])), "{shown}");
    assert!(s.prefs.ai.style.is_empty(), "never with the settings");
    let told = |c: &AiChat| c.system.contains("Write as the person writes");
    assert!(told(&assistant_told(&mut s, None)), "the model on this computer is told it");
    assert!(!told(&assistant_told(&mut s, Some(&cloud))), "the cloud model isn't");
    // Changed by hand, it still comes from the sample's mail.
    s.run("ai.setStyle", &json!({"text": "Warm, brief."})).unwrap();
    assert_eq!(s.run("ai.style", &json!({})).unwrap()["from"], json!(["sample"]));
    assert!(!told(&assistant_told(&mut s, Some(&cloud))), "still not the cloud model");
    // Cleared, then written by hand: the person's own words, from no account's mail.
    s.run("ai.setStyle", &json!({"text": ""})).unwrap();
    s.run("ai.setStyle", &json!({"text": "Warm, brief."})).unwrap();
    assert_eq!(s.run("ai.style", &json!({})).unwrap()["from"], json!([]));
    assert!(told(&assistant_told(&mut s, Some(&cloud))), "the person's own words go where any question may");
}

#[test]
fn the_style_is_kept_sealed_in_memory() {
    let mut s = ready("ai-style-sealed");
    let keychain: Arc<Keychain> = Arc::default();
    s.lock_chats_with(keychain.clone());
    learned(&mut s);
    let store = s.store.clone().unwrap();
    store.flush_docs();
    let bytes = store.load_doc_bytes("memory.json").unwrap().expect("kept in memory");
    assert!(chat_seal::is_sealed(&bytes), "sealed");
    assert!(!String::from_utf8_lossy(&bytes).contains("Short and direct"), "never plain");
    let mut again = Session::open(Some(store), mailcraft_model::dates::Clock::new(NOW, 0));
    again.lock_chats_with(keychain);
    assert_eq!(again.run("ai.style", &json!({})).unwrap()["style"], STYLE);
}

#[test]
fn a_style_kept_with_the_settings_moves_into_memory_as_every_accounts() {
    let mut s = ready("ai-style-moved");
    let cloud = far(&mut s);
    // As an older MailCraft kept it: with the settings, which accounts it came from unknown.
    s.prefs.ai.style = "Warm, brief.".into();
    let told = |c: &AiChat| c.system.contains("Write as the person writes");
    assert!(!told(&assistant_told(&mut s, Some(&cloud))), "taken as learned from every account");
    let shown = s.run("ai.style", &json!({})).unwrap();
    assert_eq!((shown["style"].as_str(), &shown["from"]), (Some("Warm, brief."), &json!(["sample"])), "{shown}");
    assert!(s.prefs.ai.style.is_empty(), "moved out of the settings");
    assert!(told(&assistant_told(&mut s, None)), "the model on this computer is told it");
}

#[test]
fn a_style_goes_with_its_account_and_with_all_memory() {
    let mut s = ready("ai-style-removed");
    learned(&mut s);
    s.remove_account("sample").unwrap();
    assert_eq!(s.run("ai.style", &json!({})).unwrap()["style"], "", "learned from the removed account's mail");
    let mut s = ready("ai-style-cleared");
    learned(&mut s);
    s.run("memory.clear", &json!({})).unwrap();
    assert_eq!(s.run("ai.style", &json!({})).unwrap()["style"], "", "deleted with everything remembered");
}

/// The style is kept in memory, which outside agents don't read: one learned from an account
/// kept from them isn't read, nor changed, through the style's commands either.
#[test]
fn outside_agents_neither_read_nor_change_the_style() {
    let mut s = ready("ai-style-agents");
    learned(&mut s);
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    s.run("options.agentsAccount", &json!({"account": "sample", "on": false})).unwrap();
    for id in ["ai.style", "ai.setStyle", "ai.learnStyle"] {
        let refused = s.agent_may_run(id, &json!({"text": ""})).unwrap_err();
        assert!(refused.contains("outside AI agents don't read it"), "{id}: {refused}");
    }
    assert_eq!(s.run("ai.style", &json!({})).unwrap()["style"], STYLE, "the person still reads it");
}
