//! An agent's change to the business hub's deals, checked before the person is asked about it:
//! deals are the person's data, so each change waits for them, one at a time. What the asking
//! window shows leaves the credential out. A change naming an account kept from agents is
//! refused, as their reading leaves such deals out.
use serde_json::Value;
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
use serde_json::json;

/// What the person is asked to allow, in words (translated where it's shown).
pub(super) fn label(method: &str) -> Option<&'static str> {
    Some(match method {
        "agents.dealSave" => "Save a deal in the business hub",
        "agents.dealLink" => "Link a deal to a task or a conversation",
        _ => return None,
    })
}

/// The accounts the change `shown` names: its contact's, or what it links to.
fn accounts(shown: &Value) -> impl Iterator<Item = &str> {
    [&shown["deal"]["contact"]["account"], &shown["account"]].into_iter().filter_map(Value::as_str)
}

/// The deal the change `shown` is to: a save's uid (none for a new deal), or the deal linked.
fn changed(shown: &Value) -> Option<&str> {
    shown["deal"]["uid"].as_str().or_else(|| shown["deal"].as_str())
}

/// Whether the person may be asked about the change `shown` to a deal: it names no account kept
/// from agents, nor is it to a deal the window has naming one (agents don't read such a deal, so
/// it's unavailable to them). The store checks the deal again as it keeps it.
pub(super) fn gate(s: &mailcraft_engine::Session, shown: &Value) -> Result<(), String> {
    if let Some(a) = accounts(shown).find(|a| !s.agent_sees(a)) {
        return Err(format!("the account `{a}` is kept from AI agents"));
    }
    if changed(shown).and_then(|uid| s.hub.deal(uid)).is_some_and(|d| d.accounts().any(|a| !s.agent_sees(a))) {
        return Err("deal unavailable".into());
    }
    Ok(())
}

/// The params the asking window shows for `method`, or why they can't be asked about.
#[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
pub(super) fn shown(method: &str, params: &Value) -> Result<Value, &'static str> {
    let session = params["session"].as_i64().filter(|id| *id > 0).ok_or("invalid deal parameters")?;
    if params["credential"].as_str().is_none_or(|c| c.len() != 36) {
        return Err("invalid deal parameters");
    }
    match method {
        "agents.dealSave" => {
            let deal = params.get("deal").filter(|d| d.is_object()).ok_or("invalid deal")?;
            let text = |k: &str| match deal.get(k) {
                None | Some(Value::Null) => Ok(Value::Null),
                Some(Value::String(s)) if s.chars().count() <= 200 && !s.chars().any(char::is_control) => Ok(json!(s)),
                _ => Err("invalid deal"),
            };
            let title = text("title")?;
            if title.as_str().is_none_or(|t| t.trim().is_empty()) {
                return Err("a deal has a title");
            }
            let contact = match deal.get("contact") {
                None | Some(Value::Null) => Value::Null,
                Some(c) => match (c["account"].as_str(), c["uid"].as_str()) {
                    (Some(account), Some(uid)) if !account.is_empty() && !uid.is_empty() => json!({"account": account, "uid": uid}),
                    _ => return Err("invalid deal contact"),
                },
            };
            Ok(json!({"session": session, "deal": {"uid": text("uid")?, "title": title, "organisation": text("organisation")?,
                "contact": contact, "stage": text("stage")?, "value": text("value")?, "currency": text("currency")?, "nextStep": text("nextStep")?}}))
        }
        "agents.dealLink" => {
            let text = |k: &str| {
                params[k].as_str().filter(|s| !s.is_empty() && s.len() <= 2048 && !s.chars().any(char::is_control)).ok_or("invalid deal link")
            };
            let kind = text("kind")?;
            if !matches!(kind, "task" | "message") {
                return Err("a deal links to a task or a message");
            }
            Ok(json!({"session": session, "deal": text("deal")?, "kind": kind, "account": text("account")?, "item": text("item")?}))
        }
        _ => Err("unknown deal method"),
    }
}
