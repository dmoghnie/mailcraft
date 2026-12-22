//! Secrets in scripts (issue #225). `secret("name")` gives the secret's placeholder, never its
//! value: the value is in the keychain, and only the network layer reads it, to put it in an
//! `http()` request's header or body going to one of the hosts the secret is bound to
//! (`net/src/worker/ai/script_secrets.rs`), clearing it from what comes back. So no value is
//! ever in the engine, a script, its log of calls, what it prints or comes to, a trace or the
//! AI record: there's nothing there to leak, and a placeholder given anywhere else (printed is
//! harmless, but given to `ask`, a tool, an MCP server) is refused, so a script learns at once
//! that a secret goes nowhere else. A run that arriving mail started reads none.
//!
//! A kept script's code holds no key: keeping or editing one whose code holds what looks like
//! one is refused, with the reason and `secret("name")` to use instead. A script kept before
//! holding one is flagged in AI settings, where the person moves the key into a secret: the
//! code is changed to read it, and every earlier version of the script is cleared of it.

use mailcraft_model::{ScriptHttp, ScriptSecret};

use super::*;
use crate::CmdError;
use crate::session::ai::settings::credential_looks as looks;

/// A kept script whose code holds what looks like a key: its name, the key's kind
/// (`privateKey`, `jwt`, `field` or `token`) and the line it's on. Never the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldKey {
    pub script: String,
    pub kind: &'static str,
    pub line: usize,
}

/// The function a script reads a secret with.
pub(super) const SECRET: &str = "secret";

/// Said when a secret's placeholder is given anywhere but an `http()` request's headers or body.
pub(super) const ONLY_HTTP: &str = "a secret (secret(\"name\")) goes only in an http() request's headers or body, to the hosts it's kept for: it can't be given to ask(), a tool or an MCP server";

/// Why a script whose code is `code` can't be kept: a literal that looks like a key or a
/// password, said by its kind and line, never by what it is.
pub(super) fn literal_refused(code: &str) -> Result<(), String> {
    let Some(f) = looks::in_code(code).into_iter().next() else { return Ok(()) };
    Err(format!(
        "the script's code holds what looks like {} (line {}): a key or password is never kept in a script. The person keeps it as a secret in AI settings › Assistant › Secrets, and the script reads it with secret(\"name\"), in an http() request's headers or body",
        f.kind.said(),
        looks::line_of(code, f.span.start)
    ))
}

/// Whether a call's `input` holds a secret's placeholder anywhere.
pub(super) fn holds_secret(input: &Value) -> bool {
    match input {
        Value::String(s) => ScriptSecret::held_in(s),
        Value::Array(a) => a.iter().any(holds_secret),
        Value::Object(o) => o.iter().any(|(k, v)| ScriptSecret::held_in(k) || holds_secret(v)),
        _ => false,
    }
}

/// `text` with each credential whose value is `value` replaced by `secret("name")`, as the
/// script's own code was: what an earlier version of it becomes. Where the value is left
/// elsewhere (a comment), it's replaced by a note naming the secret.
fn cleared_of(text: &str, value: &str, name: &str) -> Option<String> {
    if !text.contains(value) {
        return None;
    }
    let mut code = text.to_string();
    // One at a time, from the code as it is after each: its places move.
    for _ in 0..64 {
        let Some(f) = looks::in_code(&code).into_iter().find(|f| code.get(f.value.clone()) == Some(value)) else { break };
        code = looks::code_with_secret(&code, &f, name);
    }
    Some(code.replace(value, &format!("[moved to the secret {name}]")))
}

/// `run_script`'s description, in `tools`, told the secrets kept for `http()` (when it may make
/// requests): their names and hosts, never a value.
pub(in crate::session::ai::assistant) fn tell_secrets(tools: &mut [AiTool], secrets: &[crate::session::ai::settings::NamedSecret], http: bool) {
    if !http || secrets.is_empty() {
        return;
    }
    let said: Vec<String> = secrets.iter().map(|k| format!("{} ({})", k.name, k.hosts.join(", "))).collect();
    if let Some(t) = tools.iter_mut().find(|t| t.name == RUN_SCRIPT) {
        t.description.push_str(&format!(" Secrets kept: {}.", said.join("; ")));
    }
}

impl Session {
    /// `secret(name)`, called by a script in chat `chat`: its placeholder, or why it can't be read.
    pub(super) fn script_secret(&self, chat: &Chat, input: &Value) -> Answer {
        let name = input.get("name").and_then(Value::as_str).unwrap_or_default();
        if let Some(why) = self.secret_ungranted(chat, name).filter(|_| !chat.started_by_mail) {
            return Answer::Failed(why);
        }
        match self.secret_for_script(chat.started_by_mail, name) {
            Ok(k) => Answer::Gave(Value::String(ScriptSecret::placeholder(&k.name))),
            Err(why) => Answer::Failed(why),
        }
    }

    /// The secrets `request`'s headers and body name, as the network layer is to put them in:
    /// each kept, readable in this run, and bound to the host the request goes to. None in its
    /// URL or a header's name.
    pub(super) fn request_secrets(&self, chat: &Chat, request: &ScriptHttp) -> Result<Vec<ScriptSecret>, String> {
        if ScriptSecret::held_in(&request.url) || request.headers.keys().any(|k| ScriptSecret::held_in(k)) {
            return Err("a secret goes only in a header's value or the body of an http() request, never in its URL".into());
        }
        let host = ScriptHttp::https_host(&request.url).map(|h| h.trim_end_matches('.').to_ascii_lowercase()).unwrap_or_default();
        let mut out: Vec<ScriptSecret> = Vec::new();
        for text in request.headers.values().chain(std::iter::once(&request.body)) {
            for (_, name) in ScriptSecret::names_in(text) {
                if out.iter().any(|s| s.name == name) {
                    continue;
                }
                // Its agent's secrets alone (`kept/agents/granting.rs`): checked as the request is
                // made, so one taken away since the script read its placeholder goes nowhere.
                if let Some(why) = self.secret_ungranted(chat, name).filter(|_| !chat.started_by_mail) {
                    return Err(why);
                }
                let kept = self.secret_for_script(chat.started_by_mail, name)?;
                if !kept.hosts.contains(&host) {
                    return Err(format!(
                        "the secret {name} may go only to {}, not to {host}: the person changes that in AI settings",
                        kept.hosts.join(", ")
                    ));
                }
                out.push(kept.for_request());
            }
        }
        Ok(out)
    }

    /// The kept scripts whose code holds what looks like a key or a password (read first).
    pub(crate) fn scripts_holding_secrets(&mut self) -> Vec<HeldKey> {
        self.kept_load();
        self.scripts_holding_keys()
    }

    /// The kept scripts read so far whose code holds what looks like a key or a password: for
    /// AI settings to flag, each with a way to move it into a secret.
    pub fn scripts_holding_keys(&self) -> Vec<HeldKey> {
        self.kept_loaded()
            .iter()
            .filter_map(|k| {
                let f = looks::in_code(&k.code).into_iter().next()?;
                Some(HeldKey { script: k.name.clone(), kind: f.kind.code(), line: looks::line_of(&k.code, f.span.start) })
            })
            .collect()
    }

    /// The first key in kept script `script`'s code moved into the secret `name`, going to
    /// `hosts`: its value kept in the keychain, the script changed to read it with
    /// `secret("name")` (the person's edit), and every earlier version of it, in the data folder,
    /// cleared of it.
    pub(crate) fn secret_move(&mut self, script: &str, name: &str, hosts: Vec<String>) -> Result<(), CmdError> {
        self.kept_load();
        let kept = self.kept_loaded().iter().find(|k| k.name == script).cloned();
        let kept = kept.ok_or_else(|| CmdError::Params(format!("no script named {} is kept", script.chars().take(40).collect::<String>())))?;
        let found = looks::in_code(&kept.code).into_iter().next().ok_or_else(|| CmdError::Params("nothing in its code looks like a key".into()))?;
        let value = kept.code.get(found.value.clone()).unwrap_or_default().to_string();
        let code = cleared_of(&kept.code, &value, name).unwrap_or_else(|| looks::code_with_secret(&kept.code, &found, name));
        // What it becomes must run as it did: checked before anything is kept.
        let edited = KeptScript { code, ..kept };
        kept::checked(edited.clone()).map_err(|why| CmdError::Failed(format!("the script couldn't be changed to read the secret: {why}")))?;
        if self.prefs.ai.secrets.iter().any(|k| k.name == name) {
            return Err(CmdError::Params(format!("a secret named {name} is kept already: give another name")));
        }
        self.secret_put(name, hosts, Some(&value))?;
        self.kept_save_as(edited, Some(script), false)?;
        if let Some(store) = &self.store {
            mailcraft_store::plugins::Resources::Scripts
                .rewrite_sources(store, |text| cleared_of(text, &value, name))
                .map_err(|e| CmdError::Failed(format!("the script's earlier versions couldn't be cleared of the key: {e}")))?;
        }
        Ok(())
    }
}
