//! Web requests of kept scripts. The engine checks who started the run and which
//! accounts it can read. The network worker checks the destination on the socket it uses.
//! A body that isn't text, or one asked for as a file, is kept as a file the chat holds
//! (`tools/made.rs`): the script gets its id, never its bytes (issue #226).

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
    #[serde(default)]
    file: bool,
}

/// Preserve the original HTTP fields. A redirect stub describes this response only.
pub(super) fn http_evidence(response: ScriptHttpResponse) -> Value {
    let evidence = if response.file.is_some() {
        "responseFile"
    } else if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
        "redirectResponse"
    } else if response.body.trim().is_empty() {
        "emptyResponse"
    } else {
        "responseBody"
    };
    let mut value = json!({"status": response.status, "headers": response.headers, "body": response.body});
    value["evidence"] = json!(evidence);
    value
}

/// Said when a script `run_script` runs, not a kept one run as its own tool, asks for the web or
/// the browser: what to call instead, so a model doesn't take the refusal for a setting that's
/// off and send the person looking for one.
const NOT_RUN_SCRIPT: &str = "web and browser requests are refused in run_script, whatever the settings: only an approved kept script run as its own tool makes them. Call the kept script by its name as a tool (load it with load_tools if it isn't told yet), not from run_script; a new one is proposed with keep_script and the person approves it";

/// Said when a kept script asks Chrome for a site the person hasn't approved in its chat: a
/// script can't ask them, so the chat's own Chrome tools come first.
const NOT_APPROVED: &str = "a kept script uses Chrome only on sites the person approved in this chat: use the chrome_ tools on that site first (the person approves it on a card), then run the script again";

/// Said of a browser action Chrome doesn't take.
const NOT_IN_CHROME: &str = "This action is unavailable in Chrome: it takes read_title, read_url, read_text, snapshot, click (a selector, or a ref from snapshot), click_label, click_role, type, replace_label, replace_role, press_key (Enter, Escape, Tab, arrows), wait_for and navigate.";
/// How long a kept script's wait_for waits in Chrome, in milliseconds.
const SCRIPT_WAIT_MS: u32 = 10_000;

/// Chrome's answer for a kept script: one that did nothing because several elements matched (or
/// no option did) is an error naming their refs and roles, never their page text.
fn chrome_refused(value: Value) -> Result<Value, String> {
    let Some(why) = value.get("refused").and_then(Value::as_str) else { return Ok(value) };
    if why != "several" {
        return Err("Chrome chose nothing: no single option of that select matched".into());
    }
    let refs: Vec<String> = value["matches"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .take(10)
        .filter_map(|m| {
            let r = m["ref"].as_str().filter(|r| mailcraft_model::job::chrome_ref_ok(r))?;
            let role: String = m["role"].as_str().unwrap_or("item").chars().filter(char::is_ascii_lowercase).take(24).collect();
            Some(format!("{r} ({role})"))
        })
        .collect();
    Err(format!("Chrome did nothing: several elements matched ({}); click one by its ref", refs.join(", ")))
}

/// What a kept script's `action` asks of chat `chat`'s Chrome, in tab `tab` (the tab the chat
/// used last when not said): only on sites approved there.
fn chrome_op(
    link: Option<&crate::session::ai::assistant::window::ChromeLink>,
    action: &mailcraft_model::job::BrowserAction,
    tab: Option<u64>,
) -> Result<mailcraft_model::job::ChromeOp, &'static str> {
    use mailcraft_model::job::{BrowserAction, CHROME_KEYS, ChromeMapMode, ChromeOp, ChromeTarget, ChromeWait, chrome_ref_ok};
    let link = link.ok_or("Connect Chrome to this chat before starting the script.")?;
    let tab = match tab {
        Some(n) => u32::try_from(n).map_err(|_| "`tab` is a tab's number, as chrome_tabs gives it")?,
        None => link.last_tab.ok_or("give browser() the tab's number as `tab`, as chrome_tabs gives it")?,
    };
    let host = link.tabs.get(&tab).cloned().ok_or("MailCraft doesn't know which site that tab is on: list the tabs with chrome_tabs first")?;
    // A selector that is a ref of the page map (e5, or @e5 as agent-browser writes it) is that ref.
    let placed = |selector: &str| {
        let r = selector.trim().trim_start_matches('@');
        if chrome_ref_ok(r) { ChromeTarget::reference(r) } else { ChromeTarget::selector(selector) }
    };
    let named = |name: &str, role: Option<&str>| ChromeTarget::text(name, role.map(str::to_ascii_lowercase).as_deref());
    let op = match action.clone() {
        BrowserAction::ReadTitle {} => ChromeOp::ReadTitle { tab, host },
        BrowserAction::ReadUrl {} => ChromeOp::ReadUrl { tab, host },
        BrowserAction::ReadText { selector } => ChromeOp::ReadText { tab, host, selector },
        BrowserAction::Snapshot {} => ChromeOp::Snapshot { tab, host, mode: ChromeMapMode::Interactive, within: None, most: None },
        BrowserAction::Click { selector } => ChromeOp::Click { tab, host, target: placed(&selector) },
        BrowserAction::ClickLabel { label } => ChromeOp::Click { tab, host, target: named(&label, None) },
        BrowserAction::ClickRole { role, name } => ChromeOp::Click { tab, host, target: named(&name, Some(&role)) },
        BrowserAction::Type { selector, text } => ChromeOp::Type { tab, host, target: placed(&selector), text },
        BrowserAction::ReplaceLabel { label, text } => ChromeOp::Type { tab, host, target: named(&label, None), text },
        BrowserAction::ReplaceRole { role, name, text } => ChromeOp::Type { tab, host, target: named(&name, Some(&role)), text },
        BrowserAction::PressKey { key } if CHROME_KEYS.contains(&key.as_str()) => ChromeOp::Key { tab, host, key, target: None },
        BrowserAction::WaitFor { selector } => {
            ChromeOp::Wait { tab, host, until: ChromeWait::Element { target: placed(&selector) }, timeout_ms: SCRIPT_WAIT_MS }
        }
        BrowserAction::Navigate { url } => ChromeOp::Navigate { tab, host, url },
        _ => return Err(NOT_IN_CHROME),
    };
    let op = op.checked()?;
    if op.sites().iter().any(|site| !link.approved(site)) {
        return Err(NOT_APPROVED);
    }
    Ok(op)
}

impl Session {
    fn script_web_permission(&self, chat: &Chat, profile: &AiProfile, script: &Script) -> Result<(), &'static str> {
        if script.params.is_none() {
            return Err(NOT_RUN_SCRIPT);
        }
        self.kept_web_permission(chat, profile, &script.call.name)
    }

    pub(in crate::session::ai::assistant) fn kept_web_permission(&self, chat: &Chat, profile: &AiProfile, name: &str) -> Result<(), &'static str> {
        if chat.started_by_mail {
            return Err("a script started by arriving mail cannot make web requests");
        }
        if self.kept_on(name).is_none() {
            return Err(
                "only an approved kept script run as its own tool can make web requests: this one isn't kept, or is turned off. Propose it with keep_script; the person approves it, then call it by its name",
            );
        }
        // Recovery runs outside script_go, so apply the same account scope as the original lookup.
        let profile = permissions::profile(profile, self.ai.assistant.script_grants.get(name));
        let prefs = &self.prefs.ai;
        // Local-only limits model destinations. An approved HTTPS host is an independent
        // destination, so require the account's explicit permission before mail may leave.
        if self.accounts.iter().any(|a| {
            let id = Some(a.config.id.as_str());
            prefs.allows(&profile, id) && prefs.accounts.get(&a.config.id) != Some(&AiReach::Any)
        }) {
            return Err(
                "web request stopped: this script can read an account set to Local models. For a lookup without mail, set that account to Off under Whose mail may go to a model",
            );
        }
        Ok(())
    }

    fn http_request(&self, chat: &Chat, profile: &AiProfile, script: &Script, input: &Value) -> Result<ScriptHttp, &'static str> {
        self.script_web_permission(chat, profile, script)?;
        let args: HttpArgs = serde_json::from_value(input.clone()).map_err(|_| "invalid http() arguments")?;
        let remaining = script.budget_start.saturating_add(RUN_SECONDS).saturating_sub(self.clock.now).clamp(0, RUN_SECONDS) as u64;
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
            file: args.file,
            secrets: Vec::new(),
        })
    }

    pub(super) fn close_script_browser(&mut self, run: Option<u64>) {
        if let Some(run) = run
            && !self.pane_holds_finished_script(run)
        {
            self.ai.assistant.browser_grants.remove(&run);
            self.jobs.push(Job::Ai { work: AiWork::CloseBrowser { run } });
        }
    }

    pub(super) fn script_browser(&mut self, chat: &Chat, profile: &AiProfile, script: &mut Script, input: &Value) -> Result<Answer, Wait> {
        use mailcraft_model::job::BrowserAction;
        // The run's browser actions so far: a refused one ends the run, so each was a step.
        let taken = script.log.iter().filter(|(call, _)| call.name == "browser").count();
        let first = taken == 0;
        let request = self.script_web_permission(chat, profile, script).and_then(|()| {
            if chat.browser_revoked.contains(&script.call.name) {
                return Err("The person revoked this script's browser access in this chat.");
            }
            if script.browser_closed {
                return Err("The browser page was closed.");
            }
            self.prefs.ai.active_browser_endpoint().ok_or("enable the local browser in AI settings")?;
            let endpoint = script.browser_endpoint.clone().ok_or_else(|| {
                if chat.browser_override.is_some() && self.prefs.ai.browser_for_chat(chat).is_none() {
                    "the selected browser is unavailable; choose a configured browser for this chat"
                } else {
                    "start a new script run to use the enabled browser"
                }
            })?;
            if matches!(endpoint, mailcraft_model::job::BrowserTarget::Mcp(_)) {
                return Err("This MCP route provides server tools only. Discover supported actions with find_tools() and call mcp(server, tool, args). Choose CEF or agent-browser for browser().");
            }
            if !self.prefs.ai.script_web_enabled {
                return Err("turn on internet access for scripts in AI settings");
            }
            let remaining = script.budget_start.saturating_add(RUN_SECONDS).saturating_sub(self.clock.now).clamp(0, RUN_SECONDS) as u64;
            if remaining == 0 {
                return Err("the browser run timed out");
            }
            // Before the request is parsed: a page name there otherwise asks for session: chat,
            // which Chrome can't use either; a tab is Chrome's alone.
            let chrome = endpoint == mailcraft_model::job::BrowserTarget::ChromeTab;
            if chrome && input.get("page").is_some() {
                return Err("Chrome takes a tab's number (tab), not a page name.");
            }
            let tab = match (chrome, input.get("tab")) {
                (_, None) => None,
                (true, Some(n)) => Some(n.as_u64().ok_or("`tab` is a tab's number, as chrome_tabs gives it")?),
                (false, Some(_)) => return Err("only Chrome takes a tab's number (tab)"),
            };
            let mut fields = input.clone();
            if let Some(map) = fields.as_object_mut() {
                map.remove("tab");
            }
            let (action, share) = BrowserAction::parse_request(&fields)?;
            let mut op = None;
            if chrome {
                if script.chrome_binding.is_none() || script.chrome_binding != self.chrome_binding(&chat.id) {
                    return Err("Connect Chrome to this chat before starting the script.");
                }
                op = Some(chrome_op(self.chrome_link(&chat.id), &action, tab)?);
            }
            if share && endpoint != mailcraft_model::job::BrowserTarget::ChromeTab {
                if !first {
                    return Err("use session: chat only on the first browser action");
                }
                let scope = super::super::window::BrowserScope {
                    bundle: script.owner.as_ref().map(|p| p.bundle_id().to_owned()),
                    grant: script.grant.clone(),
                    profile: profile.clone(),
                    readable_accounts: self.accounts.iter().map(|a| &a.config.id).filter(|id| self.prefs.ai.allows(profile, Some(id))).cloned().collect(),
                    blocked: self.prefs.ai.script_blocked_hosts.clone(),
                };
                script.run_id = self.acquire_chat_browser(&chat.id, script.run_id, &endpoint, &script.call.name, scope, input.get("page").and_then(Value::as_str).unwrap_or("default"))?;
            }
            Ok((endpoint, action, remaining * 1000, share, op))
        });
        // Chrome's: the sites it reaches, its tab's among them.
        let server = match &request {
            Ok((.., Some(op))) => op.sites().join(", "),
            _ => input.get("url").and_then(Value::as_str).and_then(ScriptHttp::https_host).unwrap_or_default().to_ascii_lowercase(),
        };
        let line = self.ai_record(AiLogEntry {
            at: self.clock.now,
            purpose: "script browser".into(),
            profile: script.call.name.clone(),
            server,
            outcome: if request.is_ok() { "waiting" } else { "refused" }.into(),
            ..Default::default()
        });
        let (endpoint, action, remaining_ms, keep_open, op) = match request {
            Ok(v) => v,
            Err(e) => return Ok(Answer::Stopped(e.into())),
        };
        let id = self.ai.next_id();
        let allowed = self.ai.assistant.script_grants.get(&script.call.name).map(|p| p.browser_hosts.clone());
        if let Some(op) = op {
            let Some(binding) = script.chrome_binding else { return Ok(Answer::Stopped("Chrome is disconnected.".into())) };
            self.ai.assistant.chrome_actions.insert(id, (chat.id.clone(), binding, op.clone()));
            self.ai.assistant.script_http_lines.insert(id, line);
            // A kept script never submits a form: its policy is off (`tools/chrome/forms.rs`).
            let (blocked, forms) = (self.prefs.ai.script_blocked_hosts.clone(), mailcraft_model::job::ChromeFormPolicy::default());
            self.jobs.push(Job::Ai { work: AiWork::ChromeAction { id, binding, op, allowed, blocked, forms, remaining_ms } });
            return Err(Wait::Browser(id));
        }
        if let Some(hosts) = &allowed {
            self.ai.assistant.browser_grants.insert(script.run_id, (script.call.name.clone(), hosts.clone()));
        }
        self.show_browser_script(&chat.id, script.run_id, endpoint.clone(), first, &script.call.name, false);
        self.ai.assistant.script_http_lines.insert(id, line);
        let index = u32::try_from(taken).unwrap_or(u32::MAX).saturating_add(1);
        self.begin_browser_step(&chat.id, script.run_id, id, index, &script.call.name, &action, remaining_ms);
        if matches!(action, BrowserAction::Close {}) {
            self.forget_browser_sharing(script.run_id);
        }
        self.dispatch_script_browser(
            &chat.id,
            script.run_id,
            id,
            AiWork::Browser {
                id,
                run: script.run_id,
                endpoint,
                blocked: self.prefs.ai.script_blocked_hosts.clone(),
                allowed,
                keep_open,
                action,
                remaining_ms,
            },
        );
        Err(Wait::Browser(id))
    }

    pub(in crate::session::ai) fn script_browser_came(&mut self, id: u64, result: Result<Value, String>) {
        // Chrome's answer counts only while its chat holds the same connection: one that
        // disconnected or moved to another chat since gives nothing back.
        let result = match self.ai.assistant.chrome_actions.remove(&id) {
            Some((chat, binding, _)) if self.chrome_binding(&chat) != Some(binding) => Err("Chrome disconnected from this chat.".into()),
            Some((chat, _, op)) => {
                if let Ok(value) = &result {
                    self.chrome_saw(&chat, &op, value);
                }
                result.and_then(chrome_refused)
            }
            None => result,
        };
        self.settle_browser_step(id, result.as_ref().map(|_| ()).map_err(String::as_str));
        let Some(result) = self.hold_browser_reply(id, result) else { return };
        if let Some(line) = self.ai.assistant.script_http_lines.remove(&id) {
            self.ai_settle(line, if result.is_ok() { "answered" } else { "failed" }, result.as_ref().map_or(0, |v| v.to_string().len() as u64));
        }
        let at = self.ai.assistant.scripts.iter().find(|(_, p)| p.on == Wait::Browser(id)).map(|(at, _)| at.clone());
        if let Some(at) = at {
            self.script_resume(&at, Came::Browser(result));
        }
    }

    pub(super) fn script_http(&mut self, chat: &Chat, profile: &AiProfile, script: &Script, input: &Value) -> Result<Answer, Wait> {
        // Only the authority's hostname may enter the record. Never quote malformed input.
        let host = input.get("url").and_then(Value::as_str).and_then(ScriptHttp::https_host).unwrap_or_default();
        let request = self.http_request(chat, profile, script, input).map_err(str::to_owned).and_then(|mut r| {
            if !self.prefs.ai.script_web_enabled {
                return Err("turn on internet access in AI settings → Assistant → Scripts".into());
            }
            // Its agent's grant, as it is now (`kept/agents/granting.rs`).
            if let Some(why) = self.web_ungranted(chat, "a script's web request") {
                return Err(why);
            }
            if host.is_empty() {
                return Err("invalid script HTTPS URL".into());
            }
            if ScriptHttp::host_blocked(host, &self.prefs.ai.script_blocked_hosts) {
                return Err(format!("{host} is blocked in AI settings → Assistant → Scripts"));
            }
            r.secrets = self.request_secrets(chat, &r)?;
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
            Err(why) => return Ok(Answer::Stopped(why)),
        };
        self.ai_log_sent(line, request.body.len() as u64);
        let id = self.ai.next_id();
        self.ai.assistant.script_http_lines.insert(id, line);
        self.jobs.push(Job::Ai { work: AiWork::ScriptHttp { id, request, hosts: self.prefs.ai.script_blocked_hosts.clone() } });
        Err(Wait::Http(id))
    }

    /// What a script's request (to `url`) was answered, as it gets it: a body that came as a
    /// file kept in chat `chat` (its card `part`), within what a chat's files may be, and the
    /// script given its id, name, type and size; or why it can't be kept.
    pub(super) fn http_answer(&mut self, chat: &mut Chat, part: &str, url: Option<&str>, mut response: ScriptHttpResponse) -> Answer {
        let Some(data) = response.file.take() else { return Answer::Gave(http_evidence(response)) };
        let made = self.file_from_web(chat, part, &response.headers, url, data);
        match made {
            Ok(f) => {
                let file = json!({"id": f.id, "name": f.name, "type": f.mime, "bytes": f.data.len()});
                chat.files.push(f);
                response.file = Some(Vec::new());
                let mut value = http_evidence(response);
                value["file"] = file;
                Answer::Gave(value)
            }
            Err(why) => Answer::Failed(why),
        }
    }

    pub(in crate::session::ai) fn script_http_came(&mut self, id: u64, result: Result<ScriptHttpResponse, String>) {
        if let Some(line) = self.ai.assistant.script_http_lines.remove(&id) {
            let size = |r: &ScriptHttpResponse| r.body.len().saturating_add(r.file.as_ref().map_or(0, Vec::len)) as u64;
            self.ai_settle(line, if result.is_ok() { "answered" } else { "failed" }, result.as_ref().map_or(0, size));
        }
        let waiting = self.ai.assistant.scripts.iter().find(|(_, p)| p.on == Wait::Http(id)).map(|(at, _)| at.clone());
        if let Some(at) = waiting {
            self.script_resume(&at, Came::Http(result));
        }
    }
}
