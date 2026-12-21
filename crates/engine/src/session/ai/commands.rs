//! The commands that set MailCraft's AI up (AI settings) and show what it sent.

use mailcraft_model::{AiApi, AiEffort, AiEndpoint, AiWork, Job, Secret};
use serde_json::{Value, json};

use super::{
    AiPrices, AiProfile, AiReach, AiTask, COMPACT_AT_LEAST, COMPACT_AT_MOST, MONEY_MOST, settings::CHATS_DAYS_MOST, settings::REPLY_MINUTES_MOST,
    settings::local_url,
};
use crate::{CmdError, CmdResult, CommandSpec, Session, p};

const WHERE: &str = "AI settings";
/// The most profiles kept.
const PROFILES_MOST: usize = 32;
/// The longest answer a profile may ask for, in tokens (the most any model writes today).
const TOKENS_MOST: u32 = 128_000;
/// A profile's answers at first, in tokens.
const TOKENS_AT_FIRST: u32 = 4096;
/// The most a model takes in, as a profile may say, in tokens (more than any takes today).
const CONTEXT_MOST: u32 = 16_000_000;
/// The least: below it, no chat with tools fits.
const CONTEXT_LEAST: u32 = 2048;
/// The longest name, model and address, in characters.
const TEXT_MOST: usize = 200;
/// The longest key, in bytes.
pub(super) const KEY_MOST: usize = 4096;
/// The highest temperature a profile may set, in hundredths (the most any server takes).
const TEMPERATURE_MOST: u16 = 200;
/// The largest monthly budget, in tokens (more than any provider would sell in a month).
const BUDGET_MOST: u64 = 1_000_000_000_000;
/// The longest question `ai.ask` sends, its instructions with it, in bytes.
const QUESTION_MOST: usize = 1 << 20;

pub(crate) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ai.settings", "Show MailCraft's AI settings", WHERE, |s, _| Ok(settings(s))),
        CommandSpec::new("ai.saveProfile", "Add or change a model MailCraft's AI may ask", WHERE, save_profile).params(
            r#"{"id"?: string (none: a new profile), "name": string, "api": "openAi"|"anthropic"|"ollama" (Ollama's own, told what the model takes in), "url": string (the API address, up to its version: https://api.openai.com/v1; Ollama's own: http://localhost:11434), "model": string, "maxTokens"?: number, "context"?: number (what the model takes in at once, in tokens, never past what its server says it takes; 0: as its server says, its own setting or what the model was made for up to 131072, else 32768), "compactAt"?: number|null (the share of a chat's room, what the model takes in less its longest answer and what every question carries, in percent from 50 to 95, at which an assistant chat is compacted: its start left out, down to 30 points below, and kept out until it fills that share again; null: 80), "fallback"?: string (a profile asked instead when this one fails; empty: none), "scripts"?: boolean (the assistant may run scripts it writes: code mode), "temperature"?: number|null (0 to 2; null: the model's own; not every model takes one, and none in Anthropic's format, which isn't sent it), "effort"?: "default"|"off"|"low"|"medium"|"high"|"xhigh"|"max" (how much it thinks before it answers; default: as the model does; a model that goes no higher than high is asked high), "budget"?: number|null (the most tokens it may use in a calendar month; past it, its fallback is asked; null: no limit), "daily"?: number|null (the most it may use in a day, as the budget), "prices"?: {"read": number, "written": number, "cacheRead"?: number|null, "cacheWritten"?: number|null}|null (what a million tokens read and written cost, as its provider lists them, in millionths of the currency you pay in: 2.50 is 2500000; cacheRead and cacheWritten, a million read from the provider's cache and written to it, none: as read, and budgets count those tokens at those prices; null: not known, and only tokens are counted), "spendMonth"?: number|null (the most it may cost in a calendar month, in millionths, counted where its prices are known; past it, as past its budget), "spendDay"?: number|null (the most in a day, as spendMonth), "spendReply"?: number|null (the most one reply of the assistant may cost; past it, the reply stops and says so), "replyMinutes"?: number|null (the longest one reply of the assistant goes on by itself, in minutes, up to 1440; null: 30 for a model on this computer or its network, 15 for a cloud provider's), "key"?: string (kept in the keychain; empty: forgotten)}"#,
        ),
        CommandSpec::new("ai.removeProfile", "Remove a model and forget its key", WHERE, |s, v| {
            let id = p::req_str(v, "id")?.to_string();
            remove_profile(s, &id)
        })
        .params(r#"{"id": string}"#),
        CommandSpec::new("ai.use", "Choose the model for a kind of work", WHERE, use_profile)
            .params(r#"{"task": "chat"|"decision"|"vision"|"meaning"|"scripting", "profile": string (empty: the first profile; for vision, the one for questions; for meaning, none: mail searched by its words alone; for scripting, a chat's scripts and browser work, none: the chat's own model goes on)}"#),
        CommandSpec::new("ai.allow", "Choose how far an account's mail may go to a model", WHERE, allow)
            .params(r#"{"account": string, "reach": "off"|"local"|"any" (local: models on this computer or its network alone)}"#),
        CommandSpec::new("ai.scriptWeb", "Allow approved scripts to use public HTTPS", WHERE, |s, v| {
            s.prefs.ai.script_web_enabled = p::bool(v, "on").ok_or_else(|| CmdError::Params("on must be a boolean".into()))?;
            if !s.prefs.ai.script_web_enabled { s.close_browser_panes(); }
            Ok(json!({"on": s.prefs.ai.script_web_enabled}))
        }).params(r#"{"on": bool}"#),
        CommandSpec::new("ai.scriptBlockedHosts", "Choose domains to block for approved scripts", WHERE, script_blocked_hosts)
            .params(r#"{"hosts": [string] (domains and their subdomains; an empty list blocks none)}"#),
        CommandSpec::new("ai.scriptBrowser", "Configure a local browser for approved scripts", WHERE, script_browser)
            .setting("ai.scriptBrowserOn,ai.scriptBrowserEndpoint,ai.scriptBrowserAlternate")
            .params(r#"{"on": bool, "endpoint"?: string (cef, agent-browser, mcp:<configured server name>, or a loopback IP and port; default cef), "alternate"?: string (another provider or a loopback IP and port) or null (remove)}"#),
        CommandSpec::new("ai.localOnly", "Use models on this computer or its network alone", WHERE, |s, v| {
            let enabled = p::bool(v, "on").unwrap_or(!s.prefs.ai.local_only);
            if enabled != s.prefs.ai.local_only {
                s.prefs.ai.local_only = enabled;
                s.close_shared_browsers(None);
            }
            Ok(json!({"on": s.prefs.ai.local_only}))
        })
        .params(r#"{"on"?: bool (none: switch)}"#),
        CommandSpec::new("ai.keepChats", "Choose how long chats with MailCraft's AI are kept", WHERE, |s, v| {
            let days = p::u64(v, "days").ok_or_else(|| CmdError::Params("`days` (number) is required".into()))?;
            let days = u32::try_from(days)
                .ok()
                .filter(|d| *d <= CHATS_DAYS_MOST)
                .ok_or_else(|| CmdError::Params(format!("at most {CHATS_DAYS_MOST} days")))?;
            s.prefs.ai.chats_days = days;
            Ok(json!({"days": days, "deleted": s.assistant_expire(true)}))
        })
        .params(r#"{"days": number (0: kept until deleted; at most 36500)}"#),
        CommandSpec::new("ai.helpers", "Let MailCraft's AI hand parts of its work to helpers", WHERE, |s, v| {
            let on = match v.get("on") {
                None | Some(Value::Null) => s.prefs.ai.helpers_off,
                Some(b) => b.as_bool().ok_or_else(|| CmdError::Params("`on`: true or false".into()))?,
            };
            s.prefs.ai.helpers_off = !on;
            Ok(json!({"on": on}))
        })
        .params(r#"{"on"?: bool (none: switch)} (on until turned off; what a helper spends counts against the chat that started it)"#),
        CommandSpec::new("ai.test", "Test a model", WHERE, |s, v| {
            let id = p::req_str(v, "profile")?.to_string();
            s.ai_test(&id)?;
            Ok(json!({"testing": id}))
        })
        .params(r#"{"profile": string}"#),
        CommandSpec::new("ai.ask", "Ask MailCraft's AI about an account's mail", WHERE, ask).params(
            r#"{"account": string (whose mail the question holds: its setting decides which models may be asked), "question": string, "system"?: string, "task"?: "chat"|"decision", "purpose"?: string (recorded with it), "stream"?: bool (the answer kept as it's written: ai.answer gives what came so far)}"#,
        ),
        CommandSpec::new("ai.answer", "Take the answer to a question asked", WHERE, |s, v| {
            let id = p::u64(v, "id").ok_or_else(|| CmdError::Params("`id` (number) is required".into()))?;
            match s.ai_answer(id) {
                Some(Ok(a)) => Ok(json!({"text": a.text, "cut": a.cut, "inputTokens": a.input_tokens, "outputTokens": a.output_tokens})),
                Some(Err(e)) => Err(CmdError::Failed(e)),
                None => match s.ai.part(id) {
                    Some((text, thinking)) => Ok(json!({"waiting": true, "text": text, "thinking": thinking})),
                    None => Ok(json!({"waiting": s.ai.is_waiting(id)})),
                },
            }
        })
        .params(r#"{"id": number (from ai.ask)}"#),
        CommandSpec::new("ai.log", "Show what MailCraft's AI sent where", WHERE, |s, _| {
            let entries: Vec<_> = s.ai.log.iter().map(|(_, e)| e).collect();
            Ok(json!({"entries": entries}))
        }),
        CommandSpec::new("ai.spending", "Show what MailCraft's AI used and cost", WHERE, |s, v| {
            let range = p::str(v, "range").unwrap_or("month");
            let range = super::UsageRange::from_code(range).ok_or_else(|| CmdError::Params("`range`: today, month or year".into()))?;
            Ok(json!(s.ai_usage_report(range)))
        })
        .params(r#"{"range"?: "today" | "month" (by day; the default) | "year" (the months kept, by month)} (questions, tokens, cached tokens and cost, by model profile, by feature and over time)"#),
    ]
}

fn browser_settings(s: &Session) -> Value {
    let mut settings = json!({"on": s.prefs.ai.active_browser_endpoint().is_some(), "endpoint": s.prefs.ai.browser_endpoint().to_string()});
    if let Some(address) = s.prefs.ai.alternate_browser() {
        settings["alternate"] = json!(address);
    }
    settings
}

fn script_browser(s: &mut Session, v: &Value) -> CmdResult {
    let on = v.get("on").and_then(Value::as_bool).ok_or_else(|| CmdError::Params("choose whether local browser access is on".into()))?;
    let parse = |raw: &Value| {
        raw.as_str().and_then(|s| s.trim().parse::<mailcraft_model::job::BrowserTarget>().ok()).ok_or_else(|| {
            CmdError::Params("choose cef, agent-browser, mcp:<configured server name>, or a loopback IP address with a nonzero port".into())
        })
    };
    let endpoint = v.get("endpoint").map(parse).transpose()?;
    let alternate = v.get("alternate").map(|value| if value.is_null() { Ok(None) } else { parse(value).map(Some) }).transpose()?;
    for route in endpoint.iter().chain(alternate.iter().flatten()) {
        if let mailcraft_model::job::BrowserTarget::Mcp(name) = route
            && !s.prefs.ai.mcp.iter().any(|server| server.name == *name && server.on)
        {
            return Err(CmdError::Params("select an enabled MCP server from AI settings".into()));
        }
    }
    if let Some(endpoint) = endpoint {
        s.prefs.ai.script_browser_endpoint = Some(endpoint);
    }
    if let Some(alternate) = alternate {
        s.prefs.ai.script_browser_alternate_off = alternate.is_none();
        s.prefs.ai.script_browser_alternate = alternate;
    }
    s.prefs.ai.script_browser_on = on;
    if !on {
        s.close_browser_panes();
    }
    Ok(browser_settings(s))
}

/// Replace the whole list only after checking every entry.
fn script_blocked_hosts(s: &mut Session, v: &Value) -> CmdResult {
    let entries = v
        .get("hosts")
        .and_then(Value::as_array)
        .filter(|list| list.len() <= 100)
        .ok_or_else(|| CmdError::Params("hosts must be a list of up to 100 hostnames".into()))?;
    let mut hosts = Vec::new();
    for entry in entries {
        let host = entry.as_str().unwrap_or_default().trim().trim_end_matches('.');
        let label_ok = |label: &str| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if host.len() > 253 || !(host.parse::<std::net::IpAddr>().is_ok() || host.split('.').all(label_ok)) {
            return Err(CmdError::Params("enter an exact hostname without a scheme, port or path".into()));
        }
        hosts.push(host.to_ascii_lowercase());
    }
    hosts.sort_unstable();
    hosts.dedup();
    if s.prefs.ai.script_blocked_hosts != hosts {
        s.close_browser_panes();
    }
    s.prefs.ai.script_blocked_hosts = hosts;
    Ok(json!({"hosts": s.prefs.ai.script_blocked_hosts}))
}

/// The settings as the Options page shows them: each profile, whether it's local, its key
/// kept (never the key) and its last test.
fn settings(s: &Session) -> Value {
    let ai = &s.prefs.ai;
    let profiles: Vec<Value> = ai
        .profiles
        .iter()
        .map(|pr| {
            let mut v = json!(pr);
            v["local"] = json!(pr.local());
            v["test"] = json!(s.ai.tests.get(&pr.id));
            v["keyError"] = json!(s.ai.key_errors.get(&pr.id));
            // The tokens it used this month and today, and whether that's a budget.
            v["used"] = json!(s.ai_used(&pr.id));
            v["usedToday"] = json!(s.ai_used_today(&pr.id));
            v["overBudget"] = json!(s.ai_over_budget(pr));
            // What it cost this month and today, in millionths, where its prices are known.
            v["cost"] = json!(s.ai_cost(&pr.id));
            v["costToday"] = json!(s.ai_cost_today(&pr.id));
            // Of what it read this month, the tokens from its provider's cache and into it.
            let (cache_read, cache_written) = s.ai_cached(&pr.id);
            (v["cacheRead"], v["cacheWritten"]) = (json!(cache_read), json!(cache_written));
            v
        })
        .collect();
    json!({"profiles": profiles, "uses": ai.uses, "accounts": ai.accounts, "localOnly": ai.local_only, "scriptWebEnabled": ai.script_web_enabled, "scriptBlockedHosts": ai.script_blocked_hosts, "scriptBrowser": browser_settings(s), "web": super::settings::web_shown(s), "waiting": s.ai.waiting()})
}

/// `k`'s text trimmed, at most [`TEXT_MOST`] characters, and not empty.
pub(super) fn text(v: &Value, k: &str) -> Result<String, CmdError> {
    let t = p::req_str(v, k)?.trim();
    if t.is_empty() {
        return Err(CmdError::Params(format!("`{k}` is empty")));
    }
    if t.chars().count() > TEXT_MOST || t.chars().any(char::is_control) {
        return Err(CmdError::Params(format!("`{k}` is longer than {TEXT_MOST} characters, or holds control characters")));
    }
    Ok(t.to_string())
}

/// A server's API address: https, or plain http to this computer alone (as the network layer
/// takes it).
pub(super) fn address(v: &Value) -> Result<String, CmdError> {
    let url = text(v, "url")?;
    let lower = url.to_ascii_lowercase();
    let host = lower.split_once("://").map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or_default()).unwrap_or_default();
    let host = host.strip_prefix('[').map_or_else(|| host.rsplit_once(':').map_or(host, |(h, _)| h), |v6| v6.split(']').next().unwrap_or_default());
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    if host.is_empty() || host.contains('@') || !(lower.starts_with("https://") || (lower.starts_with("http://") && loopback)) {
        return Err(CmdError::Params("`url` must start with https://, or http:// for a server on this computer (localhost)".into()));
    }
    Ok(url.trim_end_matches('/').to_string())
}

fn save_profile(s: &mut Session, v: &Value) -> CmdResult {
    let api = match p::req_str(v, "api")? {
        "openAi" => AiApi::OpenAi,
        "anthropic" => AiApi::Anthropic,
        "ollama" => AiApi::Ollama,
        other => return Err(CmdError::Params(format!("unknown api `{}`: openAi, anthropic or ollama", other.chars().take(40).collect::<String>()))),
    };
    let endpoint = AiEndpoint { api, url: address(v)?, model: text(v, "model")? };
    let name = text(v, "name")?;
    let max_tokens = match p::u64(v, "maxTokens") {
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|n| (1..=TOKENS_MOST).contains(n))
            .ok_or_else(|| CmdError::Params(format!("`maxTokens` is from 1 to {TOKENS_MOST}")))?,
        None => TOKENS_AT_FIRST,
    };
    let context = match p::u64(v, "context") {
        Some(0) => 0,
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|n| (CONTEXT_LEAST..=CONTEXT_MOST).contains(n))
            .ok_or_else(|| CmdError::Params(format!("`context` is 0, or from {CONTEXT_LEAST} to {CONTEXT_MOST}")))?,
        None => u32::MAX,
    };
    let key = p::str(v, "key").map(str::trim);
    if key.is_some_and(|k| k.len() > KEY_MOST || k.chars().any(char::is_control)) {
        return Err(CmdError::Params(format!("`key` is longer than {KEY_MOST} bytes, or holds control characters")));
    }
    let ai = &s.prefs.ai;
    let old = match p::str(v, "id") {
        Some(id) => {
            Some(ai.profile(id).ok_or_else(|| CmdError::Params(format!("no model profile {}", id.chars().take(40).collect::<String>())))?.clone())
        }
        None if ai.profiles.len() >= PROFILES_MOST => return Err(CmdError::Failed(format!("MailCraft keeps {PROFILES_MOST} models at most"))),
        None => None,
    };
    let id = old.as_ref().map_or_else(|| new_id(s), |o| o.id.clone());
    let fallback = match p::str(v, "fallback") {
        Some("") => None,
        Some(f) if f == id => return Err(CmdError::Params("a profile can't fall back to itself".into())),
        Some(f) => Some(s.prefs.ai.profile(f).map(|p| p.id.clone()).ok_or_else(|| CmdError::Params("no such fallback profile".into()))?),
        None => old.as_ref().and_then(|o| o.fallback.clone()),
    };
    // A key stays with the server it was given for: a new address forgets it unless one is given.
    let moved = old.as_ref().is_some_and(|o| o.endpoint.url != endpoint.url);
    let has_key = match key {
        Some(k) => !k.is_empty(),
        None => old.as_ref().is_some_and(|o| o.has_key) && !moved,
    };
    let context = if context == u32::MAX { old.as_ref().map_or(0, |o| o.context) } else { context };
    let compact_at = compact_at(v, old.as_ref())?;
    // What its server said holds for the address and model it said it of.
    let server_said = old.as_ref().filter(|o| o.endpoint == endpoint).and_then(|o| o.limits);
    let scripts = p::bool(v, "scripts").unwrap_or_else(|| old.as_ref().is_some_and(|o| o.scripts));
    let (temperature, effort) = tuning(v, old.as_ref())?;
    let l = limits(v, old.as_ref())?;
    let profile = AiProfile {
        id: id.clone(),
        name,
        endpoint,
        has_key,
        max_tokens,
        context,
        compact_at,
        limits: server_said,
        fallback,
        temperature,
        effort,
        budget: l.budget,
        daily: l.daily,
        prices: l.prices,
        spend_month: l.spend_month,
        spend_day: l.spend_day,
        spend_reply: l.spend_reply,
        reply_minutes: l.reply_minutes,
        scripts,
        agent: false,
        plugin_accounts: None,
        only_accounts: None,
        blueprint: None,
    };
    match key {
        Some(k) => s.jobs.push(Job::Ai { work: AiWork::SaveKey { name: id.clone(), key: (!k.is_empty()).then(|| Secret(k.to_string())) } }),
        None if moved => s.jobs.push(Job::Ai { work: AiWork::SaveKey { name: id.clone(), key: None } }),
        None => {}
    }
    s.ai.tests.remove(&id);
    s.ai.limits_errors.remove(&id);
    s.ask_limits(&profile, true);
    let local = local_url(&profile.endpoint.url);
    let changed = s.prefs.ai.profile(&id).is_some_and(|previous| previous != &profile);
    match s.prefs.ai.profiles.iter_mut().find(|p| p.id == id) {
        Some(p) => *p = profile,
        None => s.prefs.ai.profiles.push(profile),
    }
    if changed {
        s.close_shared_browsers(Some(&id));
    }
    Ok(json!({"id": id, "local": local}))
}

/// A profile's budgets, prices, spending limits, and the time a reply may take.
struct Limits {
    budget: Option<u64>,
    daily: Option<u64>,
    prices: Option<AiPrices>,
    spend_month: Option<u64>,
    spend_day: Option<u64>,
    spend_reply: Option<u64>,
    reply_minutes: Option<u32>,
}

/// A profile's budgets, prices, spending limits and reply time, as `v` sets them; one not
/// given stays as `old` had it.
fn limits(v: &Value, old: Option<&AiProfile>) -> Result<Limits, CmdError> {
    const TOKENS: &str = "a number of tokens";
    const MONEY: &str = "a number of millionths of the currency its prices are in";
    let prices = match v.get("prices") {
        None => old.and_then(|o| o.prices),
        Some(Value::Null) => None,
        Some(pr) => {
            let price = |k: &str| pr.get(k).and_then(Value::as_u64).filter(|n| *n <= MONEY_MOST);
            // A cache's price may be left out (or null): it's then the price read.
            let cache = |k: &str| match pr.get(k) {
                None | Some(Value::Null) => Some(None),
                Some(_) => price(k).map(Some),
            };
            let (Some(read), Some(written), Some(cache_read), Some(cache_written)) =
                (price("read"), price("written"), cache("cacheRead"), cache("cacheWritten"))
            else {
                return Err(CmdError::Params(format!(
                    "`prices` is {{\"read\": number, \"written\": number, \"cacheRead\"?: number|null, \"cacheWritten\"?: number|null}}: each a million tokens' price in millionths of the currency, from 0 to {MONEY_MOST}; or null"
                )));
            };
            Some(AiPrices { read, written, cache_read, cache_written })
        }
    };
    Ok(Limits {
        budget: limit(v, "budget", old.and_then(|o| o.budget), BUDGET_MOST, TOKENS)?,
        daily: limit(v, "daily", old.and_then(|o| o.daily), BUDGET_MOST, TOKENS)?,
        prices,
        spend_month: limit(v, "spendMonth", old.and_then(|o| o.spend_month), MONEY_MOST, MONEY)?,
        spend_day: limit(v, "spendDay", old.and_then(|o| o.spend_day), MONEY_MOST, MONEY)?,
        spend_reply: limit(v, "spendReply", old.and_then(|o| o.spend_reply), MONEY_MOST, MONEY)?,
        reply_minutes: limit(
            v,
            "replyMinutes",
            old.and_then(|o| o.reply_minutes).map(u64::from),
            u64::from(REPLY_MINUTES_MOST),
            "a number of minutes",
        )?
        .and_then(|m| u32::try_from(m).ok()),
    })
}

/// The share of a chat's room `v` sets a profile's chats to be compacted at, in percent; null:
/// [`COMPACT_AT_FIRST`](super::COMPACT_AT_FIRST); not given, `old`'s.
fn compact_at(v: &Value, old: Option<&AiProfile>) -> Result<Option<u8>, CmdError> {
    match v.get("compactAt") {
        None => Ok(old.and_then(|o| o.compact_at)),
        Some(Value::Null) => Ok(None),
        Some(n) => n
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .filter(|n| (COMPACT_AT_LEAST..=COMPACT_AT_MOST).contains(n))
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`compactAt` is a percentage from {COMPACT_AT_LEAST} to {COMPACT_AT_MOST}, or null"))),
    }
}

/// The limit `v` sets at `key`: `what`, from 1 to `most`, or null for none; not given, `old`.
fn limit(v: &Value, key: &str, old: Option<u64>, most: u64, what: &str) -> Result<Option<u64>, CmdError> {
    match v.get(key) {
        None => Ok(old),
        Some(Value::Null) => Ok(None),
        Some(n) => match n.as_u64().filter(|n| (1..=most).contains(n)) {
            Some(n) => Ok(Some(n)),
            None => Err(CmdError::Params(format!("`{key}` is {what} from 1 to {most}, or null"))),
        },
    }
}

/// A profile's temperature and how much it thinks, as `v` sets them; one not given stays as
/// `old` had it.
fn tuning(v: &Value, old: Option<&AiProfile>) -> Result<(Option<u16>, Option<AiEffort>), CmdError> {
    let temperature = match v.get("temperature") {
        None => old.and_then(|o| o.temperature),
        Some(Value::Null) => None,
        Some(t) => {
            // In hundredths, so the settings compare exactly: 0.7 is 70.
            let hundredths = t.as_f64().filter(|t| (0.0..=f64::from(TEMPERATURE_MOST) / 100.0).contains(t)).map(|t| (t * 100.0).round() as u16);
            Some(hundredths.ok_or_else(|| CmdError::Params(format!("`temperature` is a number from 0 to {}, or null", TEMPERATURE_MOST / 100)))?)
        }
    };
    let effort = match p::str(v, "effort") {
        None => old.and_then(|o| o.effort),
        Some("default") => None,
        Some(e) => Some(AiEffort::from_code(e).ok_or_else(|| CmdError::Params("`effort` is default, off, low, medium, high, xhigh or max".into()))?),
    };
    Ok((temperature, effort))
}

/// The first `p<n>` no profile has.
fn new_id(s: &Session) -> String {
    let taken = |id: &str| s.prefs.ai.profiles.iter().any(|p| p.id == id);
    (1..).map(|n: u32| format!("p{n}")).find(|id| !taken(id)).unwrap_or_default()
}

fn remove_profile(s: &mut Session, id: &str) -> CmdResult {
    let ai = &mut s.prefs.ai;
    let before = ai.profiles.len();
    ai.profiles.retain(|p| p.id != id);
    if ai.profiles.len() == before {
        return Err(CmdError::Params(format!("no model profile {}", id.chars().take(40).collect::<String>())));
    }
    ai.uses.retain(|_, p| p != id);
    for p in &mut ai.profiles {
        if p.fallback.as_deref() == Some(id) {
            p.fallback = None;
        }
    }
    s.close_shared_browsers(Some(id));
    s.ai.tests.remove(id);
    s.ai.key_errors.remove(id);
    s.jobs.push(Job::Ai { work: AiWork::SaveKey { name: id.to_string(), key: None } });
    Ok(json!({"removed": id}))
}

fn use_profile(s: &mut Session, v: &Value) -> CmdResult {
    let task =
        AiTask::from_code(p::req_str(v, "task")?).ok_or_else(|| CmdError::Params("`task` is chat, decision, vision, meaning or scripting".into()))?;
    match p::req_str(v, "profile")? {
        "" => {
            s.prefs.ai.uses.remove(&task);
        }
        id => {
            let id = s.prefs.ai.profile(id).map(|p| p.id.clone()).ok_or_else(|| CmdError::Params("no such model profile".into()))?;
            s.prefs.ai.uses.insert(task, id);
        }
    }
    Ok(json!({"task": task, "profile": s.prefs.ai.uses.get(&task)}))
}

fn ask(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?;
    let Some(account) = s.accounts.iter().map(|a| &a.config.id).find(|id| id.as_str() == account).cloned() else {
        return Err(CmdError::Params("no such account".into()));
    };
    let question = p::req_str(v, "question")?;
    let system = p::str(v, "system").unwrap_or_default();
    if question.trim().is_empty() || question.len().saturating_add(system.len()) > QUESTION_MOST {
        return Err(CmdError::Params(format!("`question` is empty, or with `system` longer than {QUESTION_MOST} bytes")));
    }
    let task = match p::str(v, "task") {
        // Search by meaning's model embeds text, and answers no question.
        Some(t) => {
            AiTask::from_code(t).filter(|t| *t != AiTask::Meaning).ok_or_else(|| CmdError::Params("`task` is chat, decision or vision".into()))?
        }
        None => AiTask::Chat,
    };
    let purpose: String = p::str(v, "purpose").unwrap_or("question").chars().filter(|c| !c.is_control()).take(40).collect();
    let chat = mailcraft_model::AiChat::ask(system, question, TOKENS_MOST);
    let id = s.ai_ask(task, Some(&account), &purpose, chat, p::bool(v, "stream").unwrap_or(false))?;
    Ok(json!({"id": id}))
}

fn allow(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?;
    let Some(account) = s.accounts.iter().map(|a| &a.config.id).find(|id| id.as_str() == account).cloned() else {
        return Err(CmdError::Params("no such account".into()));
    };
    let reach = match p::req_str(v, "reach")? {
        "off" => None,
        "local" => Some(AiReach::Local),
        "any" => Some(AiReach::Any),
        _ => return Err(CmdError::Params("`reach` is off, local or any".into())),
    };
    let changed = s.prefs.ai.accounts.get(&account).copied() != reach;
    match reach {
        Some(r) => s.prefs.ai.accounts.insert(account.clone(), r),
        None => s.prefs.ai.accounts.remove(&account),
    };
    if changed {
        s.close_shared_browsers(None);
    }
    Ok(json!({"account": account, "reach": reach}))
}
