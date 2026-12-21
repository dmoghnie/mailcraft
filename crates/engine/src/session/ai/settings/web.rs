//! The web for MailCraft's AI, as the person sets it up (owner decision 11): whether the
//! assistant may search, through which provider (Brave Search or Tavily), and whether it may
//! fetch pages by their links. Both are off until turned on. A provider's key goes to the
//! keychain under the provider's own name ([`WebProvider::key_name`]), never to the settings;
//! the settings keep only that one is kept. The tools themselves are `assistant/tools/web.rs`.

use mailcraft_model::{AiWork, Job, Secret, WebProvider};
use serde_json::{Value, json};

use super::super::commands::KEY_MOST;
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI settings";

/// The web settings as the commands answer them: never a key, only whether one is kept.
pub(crate) fn web_shown(s: &Session) -> Value {
    let ai = &s.prefs.ai;
    let keys: Vec<&str> = ai.web_keys.iter().map(|p| p.code()).collect();
    json!({"search": ai.web_search.map(WebProvider::code), "fetch": ai.web_fetch, "keys": keys})
}

/// `ai.webSearch`: the provider searched through (or none), and its key kept or forgotten.
fn web_search(s: &mut Session, v: &Value) -> CmdResult {
    let code = p::req_str(v, "provider")?.trim();
    let provider = match code {
        "off" | "" => None,
        code => Some(WebProvider::from_code(code).ok_or_else(|| CmdError::Params("`provider`: brave, tavily or off".into()))?),
    };
    let key = match v.get("key") {
        None | Some(Value::Null) => None,
        Some(Value::String(k)) => Some(k.trim().to_string()),
        Some(_) => return Err(CmdError::Params("`key` must be text".into())),
    };
    if let Some(k) = &key {
        let Some(for_provider) = provider else {
            return Err(CmdError::Params("name the provider the key is for".into()));
        };
        if k.len() > KEY_MOST || k.chars().any(char::is_control) {
            return Err(CmdError::Params(format!("a key is at most {KEY_MOST} bytes, on one line")));
        }
        let kept = (!k.is_empty()).then(|| Secret(k.clone()));
        s.prefs.ai.web_keys.retain(|p| *p != for_provider);
        if kept.is_some() {
            s.prefs.ai.web_keys.push(for_provider);
        }
        s.jobs.push(Job::Ai { work: AiWork::SaveKey { name: for_provider.key_name().into(), key: kept } });
    }
    if let Some(chosen) = provider
        && !s.prefs.ai.web_keys.contains(&chosen)
    {
        // Its key forgotten: no longer searched through, rather than kept picked with no key.
        if key.as_deref() == Some("") {
            s.prefs.ai.web_search = s.prefs.ai.web_search.filter(|p| *p != chosen);
            return Ok(web_shown(s));
        }
        return Err(CmdError::Params(format!("add the key {} gave you to search through it", chosen.label())));
    }
    s.prefs.ai.web_search = provider;
    Ok(web_shown(s))
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.webSearch", "Choose how MailCraft's AI searches the web", WHERE, web_search).params(
            r#"{"provider": "brave"|"tavily"|"off" (the search provider; off: no web search), "key"?: string (the provider's key, kept in the keychain; empty: forgotten)} (what the assistant searches for goes to the provider; never in runs that arriving mail started, nor in a chat holding mail of an account not let go to any model)"#,
        ),
        CommandSpec::new("ai.webFetch", "Let MailCraft's AI read web pages by their links", WHERE, |s, v| {
            s.prefs.ai.web_fetch = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` (true or false) is required".into()))?;
            Ok(web_shown(s))
        })
        .params(r#"{"on": bool} (public pages over HTTPS alone, only links already in the chat, never the blocked domains; never in runs that arriving mail started)"#),
    ]
}
