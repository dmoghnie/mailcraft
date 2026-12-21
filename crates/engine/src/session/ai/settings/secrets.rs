//! Secrets for MailCraft's AI and its scripts (issue #225, owner-approved): an API key or a
//! password the person keeps under a name (`postscan`), entered in a secure field, its value in
//! the keychain under [`NamedSecret::key_name`] and never in the settings, which keep only its
//! name and the HTTPS hosts it may be sent to. A kept script reads one with `secret("name")`,
//! which gives a placeholder, never the value: the network layer puts the value in a request's
//! header or body, for one of those hosts alone, and clears it from what comes back
//! (`assistant/script/secrets.rs`, `net/src/worker/ai/script_secrets.rs`).
//!
//! Adding, changing or removing one is the person's alone (`agents::PERSON_ONLY`). So is
//! keeping a key they pasted in a chat as a secret ([`looks`] finds it; `assistant.send` doesn't
//! send it, and offers this), and moving one out of a kept script's code into a secret.

pub(crate) mod looks;
#[cfg(test)]
mod tests;

use mailcraft_model::{AiWork, Job, ScriptHttp, ScriptSecret, Secret};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::commands::KEY_MOST;
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI settings";
/// The most secrets kept, and the most hosts one goes to.
pub const SECRETS_MOST: usize = 50;
pub const SECRET_HOSTS_MOST: usize = 16;
/// The longest name, in characters.
const NAME_MOST: usize = 40;

/// A secret kept for scripts: its name and the hosts it may go to. Never its value.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NamedSecret {
    pub name: String,
    pub hosts: Vec<String>,
}

impl NamedSecret {
    /// The keychain entry its value is kept under: apart from every model's, server's and
    /// account's.
    pub fn key_name(&self) -> String {
        format!("secret-{}", self.name)
    }

    /// As a request's [`ScriptSecret`]: name, keychain entry and hosts.
    pub(crate) fn for_request(&self) -> ScriptSecret {
        ScriptSecret { name: self.name.clone(), key: self.key_name(), hosts: self.hosts.clone() }
    }
}

/// Whether `name` is one a secret may have: lower-case letters, digits and `_`, starting with a
/// letter, as a script's name is.
pub fn secret_name_ok(name: &str) -> bool {
    name.len() <= NAME_MOST
        && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `given` as the hosts a secret goes to: each a host name (a link's taken for its host), in
/// lower case, once; at least one, at most [`SECRET_HOSTS_MOST`].
pub(crate) fn hosts_checked(given: &Value) -> Result<Vec<String>, CmdError> {
    let said = || CmdError::Params(format!("`hosts`: from 1 to {SECRET_HOSTS_MOST} HTTPS hosts the secret may go to (api.example.com)"));
    let list = given.as_array().ok_or_else(said)?;
    let mut hosts: Vec<String> = Vec::new();
    for h in list {
        let h = h.as_str().ok_or_else(said)?.trim();
        let h = if h.contains("://") { ScriptHttp::https_host(h).ok_or_else(said)? } else { h.split('/').next().unwrap_or_default() };
        let h = h.trim_end_matches('.').to_ascii_lowercase();
        let label_ok = |l: &str| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if h.len() > 253 || !h.contains('.') || !h.split('.').all(label_ok) {
            return Err(CmdError::Params(format!("`{}` isn't a host name (api.example.com)", h.chars().take(64).collect::<String>())));
        }
        if !hosts.contains(&h) {
            hosts.push(h);
        }
    }
    if hosts.is_empty() || hosts.len() > SECRET_HOSTS_MOST {
        return Err(said());
    }
    Ok(hosts)
}

/// What the secrets' commands answer: their names and hosts, and the kept scripts whose code
/// holds what looks like one. Never a value.
fn shown(s: &mut Session) -> Value {
    let secrets: Vec<Value> =
        s.prefs.ai.secrets.iter().map(|k| json!({"name": k.name, "hosts": k.hosts, "error": s.ai.key_errors.get(&k.key_name())})).collect();
    let flagged: Vec<Value> = s.scripts_holding_secrets().into_iter().map(|k| json!({"script": k.script, "kind": k.kind, "line": k.line})).collect();
    json!({"secrets": secrets, "flagged": flagged})
}

/// The name and hosts a credential found in `text` is offered to be kept under: the first
/// HTTPS link's host (`api.postscan.example` → `postscan`), else `api_key`; a name taken gets
/// a number.
pub(crate) fn suggested(s: &Session, text: &str) -> (String, Vec<String>) {
    let mut hosts: Vec<String> = Vec::new();
    for (i, _) in text.match_indices("https://") {
        if let Some(h) = text.get(i..).and_then(ScriptHttp::https_host) {
            let h = h.trim_end_matches('.').to_ascii_lowercase();
            if h.contains('.') && !hosts.contains(&h) && hosts.len() < 4 {
                hosts.push(h);
            }
        }
    }
    let base = hosts
        .first()
        .and_then(|h| {
            let labels: Vec<&str> = h.split('.').collect();
            let without_end = labels.get(..labels.len().saturating_sub(1)).unwrap_or_default();
            without_end.iter().rev().find(|l| !matches!(**l, "api" | "www" | "app" | "co")).map(|l| l.replace('-', "_"))
        })
        .filter(|n| secret_name_ok(n))
        .unwrap_or_else(|| "api_key".into());
    let taken = |n: &str| s.prefs.ai.secrets.iter().any(|k| k.name == n);
    let name = if taken(&base) { (2..100).map(|i| format!("{base}_{i}")).find(|n| !taken(n)).unwrap_or(base) } else { base };
    (name, hosts)
}

/// The fuzzer's: what's taken for a credential in `text`, as said and as a script's code, each
/// replaced by a secret as the person would have it: how many were found.
#[doc(hidden)]
pub fn credentials_against(text: &str) -> usize {
    let said = looks::all(text);
    for f in &said {
        let _ = looks::said_with_secret(text, f, "fuzzed");
    }
    let code = looks::in_code(text);
    for f in &code {
        let _ = looks::code_with_secret(text, f, "fuzzed");
    }
    said.len().saturating_add(code.len())
}

impl Session {
    /// The secret named `name` kept, going to `hosts`, with `value` when given (kept in the
    /// keychain); one kept already has its hosts changed, and its value when one is given.
    pub(crate) fn secret_put(&mut self, name: &str, hosts: Vec<String>, value: Option<&str>) -> Result<(), CmdError> {
        if !secret_name_ok(name) {
            return Err(CmdError::Params(format!(
                "a secret's name is at most {NAME_MOST} lower-case letters, digits and _, starting with a letter (postscan)"
            )));
        }
        if let Some(v) = value
            && (v.trim().is_empty() || v.len() > KEY_MOST)
        {
            return Err(CmdError::Params(format!("a secret's value is from 1 to {KEY_MOST} bytes")));
        }
        let at = self.prefs.ai.secrets.iter().position(|k| k.name == name);
        match at {
            Some(i) => {
                if let Some(k) = self.prefs.ai.secrets.get_mut(i) {
                    k.hosts = hosts;
                }
            }
            None if value.is_none() => return Err(CmdError::Params(format!("give the value of the secret {name}"))),
            None if self.prefs.ai.secrets.len() >= SECRETS_MOST => {
                return Err(CmdError::Params(format!("at most {SECRETS_MOST} secrets are kept: remove one first")));
            }
            None => self.prefs.ai.secrets.push(NamedSecret { name: name.to_string(), hosts }),
        }
        if let Some(v) = value {
            let key = NamedSecret { name: name.to_string(), hosts: Vec::new() }.key_name();
            self.ai.key_errors.remove(&key);
            self.jobs.push(Job::Ai { work: AiWork::SaveKey { name: key, key: Some(Secret(v.to_string())) } });
        }
        Ok(())
    }

    /// The secret named `name` that a script may read, or why not: none read in a run that
    /// arriving mail started (until a standing grant names one, issue #221, which isn't built:
    /// for now, never).
    pub(crate) fn secret_for_script(&self, started_by_mail: bool, name: &str) -> Result<&NamedSecret, String> {
        if started_by_mail {
            return Err("a run started by arriving mail can't read secrets".into());
        }
        self.prefs.ai.secrets.iter().find(|k| k.name == name).ok_or_else(|| {
            format!(
                "no secret named {} is kept: the person adds it in AI settings › Assistant › Secrets",
                name.chars().take(NAME_MOST).collect::<String>()
            )
        })
    }
}

/// `ai.secretSave`: a secret added, or its hosts or value changed.
fn save(s: &mut Session, v: &Value) -> CmdResult {
    let name = p::req_str(v, "name")?.trim().to_string();
    let hosts = hosts_checked(v.get("hosts").unwrap_or(&Value::Null))?;
    let value = match v.get("value") {
        None | Some(Value::Null) => None,
        Some(Value::String(k)) => Some(k.as_str()),
        Some(_) => return Err(CmdError::Params("`value` must be text".into())),
    };
    s.secret_put(&name, hosts, value)?;
    Ok(shown(s))
}

/// `ai.secretDelete`: a secret removed, its value forgotten by the keychain.
fn delete(s: &mut Session, v: &Value) -> CmdResult {
    let name = p::req_str(v, "name")?;
    let Some(k) = s.prefs.ai.secrets.iter().find(|k| k.name == name).cloned() else {
        return Err(CmdError::Params(format!("no secret named {} is kept", name.chars().take(NAME_MOST).collect::<String>())));
    };
    s.prefs.ai.secrets.retain(|x| x.name != k.name);
    s.ai.key_errors.remove(&k.key_name());
    s.jobs.push(Job::Ai { work: AiWork::SaveKey { name: k.key_name(), key: None } });
    Ok(shown(s))
}

/// `ai.secretKeep`: the first credential in what the person was about to say kept as a secret,
/// and what they said with `secret("name")` in its place, to be sent instead.
fn keep(s: &mut Session, v: &Value) -> CmdResult {
    let text = p::req_str(v, "text")?;
    let name = p::req_str(v, "name")?.trim().to_string();
    let hosts = hosts_checked(v.get("hosts").unwrap_or(&Value::Null))?;
    let found = looks::first(text).ok_or_else(|| CmdError::Params("there's nothing like a key or password in it to keep".into()))?;
    let value = text.get(found.value.clone()).unwrap_or_default();
    s.secret_put(&name, hosts, Some(value))?;
    let said = looks::said_with_secret(text, &found, &name);
    Ok(json!({"text": said, "name": name}))
}

/// `ai.secretMove`: the first credential in a kept script's code moved into a secret, and the
/// code changed to read it with `secret("name")`, as the person's edit.
fn move_out(s: &mut Session, v: &Value) -> CmdResult {
    let script = p::req_str(v, "script")?.to_string();
    let name = p::req_str(v, "name")?.trim().to_string();
    let hosts = hosts_checked(v.get("hosts").unwrap_or(&Value::Null))?;
    s.secret_move(&script, &name, hosts)?;
    Ok(shown(s))
}

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.secrets", "List the secrets kept for MailCraft's AI", WHERE, |s, _| Ok(shown(s)))
            .params(r#"{} (names and hosts alone, never a value; "flagged": kept scripts whose code holds what looks like a key)"#),
        CommandSpec::new("ai.secretSave", "Keep a secret for MailCraft's AI", WHERE, save).params(
            r#"{"name": string (lower-case letters, digits and _), "hosts": [string] (the HTTPS hosts it may be sent to), "value"?: string (kept in the keychain; required for a new one)} (scripts read it with secret("name"), only into a request's header or body to those hosts)"#,
        ),
        CommandSpec::new("ai.secretDelete", "Remove a secret kept for MailCraft's AI", WHERE, delete).params(r#"{"name": string}"#),
        CommandSpec::new("ai.secretKeep", "Keep a pasted key as a secret", WHERE, keep).params(
            r#"{"text": string (what was about to be said), "name": string, "hosts": [string]} (gives {"text"}: what was said with secret("name") in the key's place, to send instead)"#,
        ),
        CommandSpec::new("ai.secretMove", "Move a key out of a kept script into a secret", WHERE, move_out)
            .params(r#"{"script": string (its name), "name": string, "hosts": [string]} (the script then reads it with secret("name"); its earlier versions are cleared of it too)"#),
    ]
}
