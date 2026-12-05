//! Web requests of kept scripts. The engine checks who started the run and which
//! accounts it can read. The network worker checks the destination on the socket it uses.

use mailcraft_model::{AiWork, Job, ScriptHttp, ScriptHttpResponse};
use serde::Deserialize;

use super::*;
use crate::{AiLogEntry, AiReach};

pub(super) const RUN_SECONDS: i64 = 120;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HttpArgs {
    url: String,
    method: Option<String>,
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    body: String,
    timeout_ms: Option<u64>,
}

impl Session {
    fn http_request(&self, chat: &Chat, profile: &AiProfile, script: &Script, input: &Value) -> Result<ScriptHttp, &'static str> {
        if chat.started_by_mail {
            return Err("a script started by arriving mail cannot make web requests");
        }
        if script.params.is_none() || self.kept_on(&script.call.name).is_none() {
            return Err("only an approved kept script run as its own tool can make web requests");
        }
        let prefs = &self.prefs.ai;
        if prefs.local_only {
            return Err("web requests are off while AI settings restrict models to this computer or its network");
        }
        if self.accounts.iter().any(|a| {
            let id = Some(a.config.id.as_str());
            prefs.allows(profile, id) && prefs.reach(id) != Some(AiReach::Any)
        }) {
            return Err(
                "web request stopped: this script can read an account set to Local models. For a lookup without mail, set that account to Off under Whose mail may go to a model",
            );
        }
        let args: HttpArgs = serde_json::from_value(input.clone()).map_err(|_| "invalid http() arguments")?;
        let remaining = script.now.saturating_add(RUN_SECONDS).saturating_sub(self.clock.now).clamp(0, RUN_SECONDS) as u64;
        let timeout_ms = args.timeout_ms.unwrap_or(30_000).min(remaining * 1000);
        if timeout_ms == 0 {
            return Err("the script HTTP time limit has been reached");
        }
        Ok(ScriptHttp {
            url: args.url,
            method: args.method.unwrap_or_else(|| "GET".into()).to_ascii_uppercase(),
            headers: args.headers,
            body: args.body,
            timeout_ms,
        })
    }

    pub(super) fn script_http(&mut self, chat: &Chat, profile: &AiProfile, script: &Script, input: &Value) -> Result<Answer, Wait> {
        // Only the authority's hostname may enter the record. Never quote malformed input.
        let host = input.get("url").and_then(Value::as_str).and_then(hostname).unwrap_or_default();
        let request = self.http_request(chat, profile, script, input).and_then(|r| {
            if !self.prefs.ai.script_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
                return Err("the script host is outside the HTTPS allowlist in AI settings");
            }
            Ok(r)
        });
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: "script HTTP".into(),
            profile: script.call.name.clone(),
            server: host.to_ascii_lowercase(),
            outcome: if request.is_ok() { "waiting" } else { "refused" }.into(),
            ..AiLogEntry::default()
        });
        let request = match request {
            Ok(r) => r,
            Err(why) => return Ok(Answer::Stopped(why.into())),
        };
        self.ai_log_sent(line, request.body.len() as u64);
        let id = self.ai.next_id();
        self.ai.assistant.script_http_lines.insert(id, line);
        self.jobs.push(Job::Ai { work: AiWork::ScriptHttp { id, request, hosts: self.prefs.ai.script_hosts.clone() } });
        Err(Wait::Http(id))
    }

    pub(in crate::session::ai) fn script_http_came(&mut self, id: u64, result: Result<ScriptHttpResponse, String>) {
        if let Some(line) = self.ai.assistant.script_http_lines.remove(&id) {
            self.ai_settle(line, if result.is_ok() { "answered" } else { "failed" }, result.as_ref().map_or(0, |r| r.body.len() as u64));
        }
        let waiting = self.ai.assistant.scripts.iter().find(|(_, p)| p.on == Wait::Http(id)).map(|(at, _)| at.clone());
        if let Some(at) = waiting {
            self.script_resume(&at, Came::Http(result));
        }
    }
}

fn hostname(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, port) = v6.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        (host, port)
    } else {
        let end = authority.find(':').unwrap_or(authority.len());
        let (host, port) = authority.split_at(end);
        if host.is_empty() || host.len() > 253 || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
            return None;
        }
        (host, port)
    };
    if !port.is_empty() && port.strip_prefix(':')?.parse::<u16>().ok()? == 0 {
        return None;
    }
    Some(host)
}
