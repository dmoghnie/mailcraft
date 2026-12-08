//! The bounded action a saved script asks the browser to perform.
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Input from the browser pane. A script cannot request these UI jobs.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum BrowserPaneAction {
    Open,
    Frame,
    Back,
    Forward,
    Reload,
    Navigate {
        url: String,
    },
    Click {
        x: u32,
        y: u32,
    },
    LinkAt {
        x: u32,
        y: u32,
        url: String,
    },
    Drag {
        x: u32,
        y: u32,
        to_x: u32,
        to_y: u32,
    },
    ExtendSelection {
        forward: bool,
    },
    Quote {
        url: String,
    },
    Wheel {
        x: u32,
        y: u32,
        dx: i32,
        dy: i32,
    },
    Type {
        text: String,
    },
    Key {
        key: String,
    },
    Resize {
        width: u32,
        height: u32,
    },
    /// Watch the page's requests and console while the internals panel is open. What is
    /// watched stays in memory on this computer: never given to a model, logged or saved.
    Inspect {
        on: bool,
    },
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum BrowserAction {
    Pane { input: BrowserPaneAction },
    Navigate { url: String },
    Evaluate { expression: String },
    Click { selector: String },
    Type { selector: String, text: String },
    PressKey { key: String },
    WaitFor { selector: String },
    WaitActionable { selector: String },
    RequestHandoff {},
    CheckVerification {},
    WaitOutcome { outcomes: std::collections::BTreeMap<String, String>, timeout_ms: u32 },
    Snapshot {},
    ClickRole { role: String, name: String },
    ClickLabel { label: String },
    ReplaceLabel { label: String, text: String },
    ReplaceRole { role: String, name: String, text: String },
    ReadTitle {},
    ReadUrl {},
    ReadText { selector: String },
    ReadValue { selector: String },
    Screenshot {},
    Tabs {},
    Close {},
}

/// Keyboard actions supported by the browser pane and saved scripts.
pub fn browser_key_code(key: &str) -> Option<u8> {
    match key {
        "Backspace" => Some(8),
        "Tab" => Some(9),
        "Enter" => Some(13),
        "Escape" => Some(27),
        "PageUp" => Some(33),
        "PageDown" => Some(34),
        "End" => Some(35),
        "Home" => Some(36),
        "ArrowLeft" => Some(37),
        "ArrowUp" => Some(38),
        "ArrowRight" => Some(39),
        "ArrowDown" => Some(40),
        "Delete" => Some(46),
        _ => None,
    }
}

impl BrowserAction {
    /// Session selection belongs to the caller. Only the validated action reaches a driver.
    pub fn parse_request(value: &Value) -> Result<(Self, bool), &'static str> {
        let fields = value.as_object().ok_or("browser() needs an action map")?;
        let shared = match fields.get("session") {
            Some(session) if session.as_str() == Some("chat") => true,
            None => false,
            _ => return Err("the browser session value must be chat"),
        };
        let named = fields.contains_key("page");
        if named
            && (!shared
                || !fields["page"].as_str().is_some_and(|name| {
                    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                }))
        {
            return Err("a named browser page needs session: chat and a name of 1 to 64 letters, digits, underscores or hyphens");
        }
        let valid_field = |key: &str, value: &Value| match (key, fields.get("action").and_then(Value::as_str)) {
            ("outcomes", Some("wait_outcome")) => value.as_object().is_some_and(|map| {
                !map.is_empty()
                    && map.len() <= 12
                    && map.iter().all(|(name, selector)| {
                        !name.is_empty()
                            && name.len() <= 64
                            && !matches!(name.as_str(), "verification" | "timeout" | "closed")
                            && selector.as_str().is_some_and(|s| !s.trim().is_empty() && s.len() <= 4096)
                    })
            }),
            ("timeout_ms", Some("wait_outcome")) => value.as_u64().is_some_and(|n| (1..=60_000).contains(&n)),
            _ => key.len() <= 16 && value.as_str().is_some_and(|s| s.len() <= 64 * 1024),
        };
        if fields.len() > 4 + usize::from(shared) + usize::from(named) || fields.iter().any(|(key, value)| !valid_field(key, value)) {
            return Err("invalid or oversized browser action");
        }
        let args = fields.iter().filter(|(key, _)| !matches!(key.as_str(), "session" | "page")).map(|(key, value)| (key.as_str(), value));
        let action = Self::deserialize(serde::de::value::MapDeserializer::<_, serde_json::Error>::new(args))
            .map_err(|_| "unknown browser action or invalid fields")?;
        Self::validate(action).map(|action| (action, shared))
    }

    /// Parse a driver action outside a chat session.
    pub fn parse(value: &Value) -> Result<Self, &'static str> {
        if value.get("session").is_some() {
            return Err("session selection requires a script run");
        }
        Self::parse_request(value).map(|(action, _)| action)
    }

    /// Invalid input may hold page text, credentials or script source. Keep it out of errors.
    fn validate(action: Self) -> Result<Self, &'static str> {
        match &action {
            Self::PressKey { key } if browser_key_code(key).is_none() => Err("unsupported browser key"),
            Self::ClickLabel { label } | Self::ReplaceLabel { label, .. } if label.trim().is_empty() || label.len() > 512 => {
                Err("invalid accessible field label")
            }
            Self::ClickRole { role, name } | Self::ReplaceRole { role, name, .. }
                if role.trim().is_empty() || role.len() > 80 || name.len() > 512 =>
            {
                Err("invalid accessible role or name")
            }
            Self::Pane { .. } => Err("unsupported script browser action"),
            Self::Navigate { url }
                if url.len() > 8192 || super::ScriptHttp::https_host(url).is_none() || url.bytes().any(|b| b.is_ascii_control() || b == b'\\') =>
            {
                Err("give a valid HTTPS browser URL")
            }
            Self::Evaluate { expression } if expression.trim().is_empty() => Err("give a browser expression"),
            Self::ReadText { selector }
            | Self::ReadValue { selector }
            | Self::Click { selector }
            | Self::Type { selector, .. }
            | Self::WaitFor { selector }
            | Self::WaitActionable { selector }
                if selector.trim().is_empty() || selector.len() > 4096 =>
            {
                Err("invalid browser selector length")
            }
            _ => Ok(action),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Pane { .. } => "pane",
            Self::Navigate { .. } => "navigate",
            Self::Evaluate { .. } => "evaluate",
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::PressKey { .. } => "press_key",
            Self::WaitActionable { .. } => "wait_actionable",
            Self::WaitFor { .. } => "wait_for",
            Self::RequestHandoff { .. } => "request_handoff",
            Self::CheckVerification { .. } => "check_verification",
            Self::WaitOutcome { .. } => "wait_outcome",
            Self::Snapshot {} => "snapshot",
            Self::ClickLabel { .. } => "click_label",
            Self::ReplaceLabel { .. } => "replace_label",
            Self::ClickRole { .. } => "click_role",
            Self::ReplaceRole { .. } => "replace_role",
            Self::ReadTitle {} => "read_title",
            Self::ReadUrl {} => "read_url",
            Self::ReadText { .. } => "read_text",
            Self::ReadValue { .. } => "read_value",
            Self::Screenshot {} => "screenshot",
            Self::Tabs {} => "tabs",
            Self::Close {} => "close",
        }
    }
}

impl fmt::Debug for BrowserAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn browser_actions_validate_fields_without_disclosing_contents() {
        for args in [
            json!({"action":"navigate","url":"https://example.test/private-value"}),
            json!({"action":"evaluate","expression":"document.title"}),
            json!({"action":"click","selector":"#next"}),
            json!({"action":"type","selector":"#name","text":"private-value"}),
            json!({"action":"wait_for","selector":"#done"}),
            json!({"action":"wait_actionable","selector":"#next"}),
            json!({"action":"request_handoff"}),
            json!({"action":"check_verification"}),
            json!({"action":"snapshot"}),
            json!({"action":"click_role","role":"button","name":"Submit"}),
            json!({"action":"replace_role","role":"textbox","name":"Search","text":""}),
            json!({"action":"wait_outcome","outcomes":{"loaded":"main"},"timeout_ms":1000}),
            json!({"action":"read_title"}),
            json!({"action":"read_url"}),
            json!({"action":"read_text","selector":"main"}),
            json!({"action":"read_value","selector":"input"}),
            json!({"action":"screenshot"}),
            json!({"action":"press_key","key":"Enter"}),
            json!({"action":"tabs"}),
            json!({"action":"close"}),
        ] {
            let action = BrowserAction::parse(&args).unwrap();
            assert_eq!(format!("{action:?}"), args["action"].as_str().unwrap());
        }
        for args in [
            Value::Null,
            json!({"action":"wait_outcome","outcomes":{"timeout":"main"},"timeout_ms":1000}),
            json!({"action":"wait_outcome","outcomes":{"loaded":"main"},"timeout_ms":120000}),
            json!({"action":"wait_outcome","outcomes":{},"timeout_ms":1000}),
            json!({"action":"press_key","key":"private-value"}),
            json!({"action":"press_key","key":"Enter","selector":"#field"}),
            json!({"action":"tabs","text":"private-value"}),
            json!({"action":"click","selector":""}),
            json!({"action":"wait_actionable","selector":" "}),
            json!({"action":"evaluate","expression":"a".repeat(65537)}),
            json!({"action":"type","selector":"#a","text":{}}),
            json!({"action":"private-value"}),
            json!({"action":"navigate","url":"x".repeat(8193)}),
            json!({"action":"navigate","url":"file:///private-value"}),
            json!({"action":"navigate","url":"javascript:private-value"}),
            json!({"action":"navigate","url":"https://private-value@example.test"}),
            json!({"action":"navigate","url":"https://example.test/private-value\n"}),
            json!({"action":"navigate","url":"https://example.test:0/private-value"}),
        ] {
            assert!(!BrowserAction::parse(&args).unwrap_err().contains("private-value"));
        }
    }
}

/// A page result may contain private content. Debug logs only its presence.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct BrowserResult(pub Result<Value, String>);
impl BrowserResult {
    pub const AT_CAPACITY: &str = "Close another browser tab or wait for a browser script to finish, then try again.";
    /// The worker releases the page and its temporary profile on loss of the driver connection.
    pub const SESSION_CLOSED: &str = "The browser connection closed and its session ended.";
}
impl fmt::Debug for BrowserResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_ok() { "BrowserResult(ok)" } else { "BrowserResult(error)" })
    }
}
