//! What an MCP server asks the person while one of its tools runs (MCP's elicitation): a form
//! of a few plain fields, as the network layer checked it. It's shown only in a chat the person
//! is in, for a server they haven't stopped asking them: never in an automation's run, one that
//! arriving mail started or a loop woke, nor while MailCraft works in the background with no
//! window, where it's put aside at once (`cancel`), as with no one there to ask. The window
//! shows it in a dialog (commands never open one) and answers with `assistant.mcpAnswer`, the
//! person's alone (`agents::PERSON_ONLY`): what they typed is checked against the form before it
//! goes, and goes to that server alone. A form the call stopped waiting for goes with the call.

use std::collections::BTreeMap;

use mailcraft_model::{Job, McpAction, McpAnswer, McpField, McpFieldKind, McpWork};

use super::*;
use crate::{CmdError, CmdResult, CommandSpec, p};

const WHERE: &str = "AI assistant";
/// The most forms waiting at once: another is put aside.
const FORMS_MOST: usize = 8;

/// A form an MCP server asks the person to fill in, waiting for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpForm {
    /// What the answer goes back by (`assistant.mcpAnswer`'s `ask`).
    pub ask: u64,
    /// The chat whose call asks it.
    pub chat: String,
    /// The server's name, as the person named it.
    pub server: String,
    pub message: String,
    pub fields: Vec<McpField>,
    /// The call that asks it.
    call: u64,
}

/// The forms waiting, by ask, and whether MailCraft works with no one there to ask.
#[derive(Default)]
pub(crate) struct Forms {
    waiting: BTreeMap<u64, McpForm>,
    unattended: bool,
}

/// Why what was typed in a field doesn't fit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpFieldError {
    Required,
    TooShort,
    TooLong,
    NotEmail,
    NotLink,
    NotDate,
    NotDateTime,
    NotNumber,
    NotWhole,
    TooSmall,
    TooLarge,
    NotChoice,
    NotYesNo,
    NotText,
}

impl McpFieldError {
    /// Said in English, as the command's error says it.
    pub fn said(self) -> &'static str {
        match self {
            McpFieldError::Required => "fill this in",
            McpFieldError::TooShort => "too short",
            McpFieldError::TooLong => "too long",
            McpFieldError::NotEmail => "not an email address",
            McpFieldError::NotLink => "not a web address",
            McpFieldError::NotDate => "not a date (YYYY-MM-DD)",
            McpFieldError::NotDateTime => "not a date and time (YYYY-MM-DDTHH:MM)",
            McpFieldError::NotNumber => "not a number",
            McpFieldError::NotWhole => "not a whole number",
            McpFieldError::TooSmall => "too small",
            McpFieldError::TooLarge => "too large",
            McpFieldError::NotChoice => "not one of the choices",
            McpFieldError::NotYesNo => "not yes or no",
            McpFieldError::NotText => "not text",
        }
    }
}

/// `value` given for `field` (none: left empty), as it's sent: none when it's left out; or why
/// it doesn't fit.
pub fn mcp_field_checked(field: &McpField, value: Option<&Value>) -> Result<Option<Value>, McpFieldError> {
    let empty = match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(_) => false,
    };
    let Some(v) = value.filter(|_| !empty) else {
        return if field.required { Err(McpFieldError::Required) } else { Ok(None) };
    };
    match &field.kind {
        McpFieldKind::Text { min, max, format } => {
            let s = v.as_str().ok_or(McpFieldError::NotText)?;
            let n = u32::try_from(s.chars().count()).unwrap_or(u32::MAX);
            if min.is_some_and(|m| n < m) {
                return Err(McpFieldError::TooShort);
            }
            if max.is_some_and(|m| n > m) {
                return Err(McpFieldError::TooLong);
            }
            format_checked(format.as_deref(), s.trim())?;
            Ok(Some(Value::String(s.to_string())))
        }
        McpFieldKind::Number { integer, min, max } => {
            let n = v.as_f64().ok_or(McpFieldError::NotNumber)?;
            if *integer && !(v.is_i64() || v.is_u64()) {
                return Err(McpFieldError::NotWhole);
            }
            if min.as_ref().and_then(serde_json::Number::as_f64).is_some_and(|m| n < m) {
                return Err(McpFieldError::TooSmall);
            }
            if max.as_ref().and_then(serde_json::Number::as_f64).is_some_and(|m| n > m) {
                return Err(McpFieldError::TooLarge);
            }
            Ok(Some(v.clone()))
        }
        McpFieldKind::Boolean => v.as_bool().map(|b| Some(Value::Bool(b))).ok_or(McpFieldError::NotYesNo),
        McpFieldKind::Choice { options, .. } => {
            let s = v.as_str().filter(|s| options.iter().any(|o| o == s)).ok_or(McpFieldError::NotChoice)?;
            Ok(Some(Value::String(s.to_string())))
        }
    }
}

/// Text in the `format` a field names.
fn format_checked(format: Option<&str>, s: &str) -> Result<(), McpFieldError> {
    let digits = |t: &str| t.chars().all(|c| c.is_ascii_digit());
    let date = |d: &str| {
        let parts: Vec<&str> = d.split('-').collect();
        matches!(parts.as_slice(), [y, m, d] if y.len() == 4 && m.len() == 2 && d.len() == 2 && digits(y) && digits(m) && digits(d))
    };
    match format {
        Some("email") => {
            let ok = s.split_once('@').is_some_and(|(who, at)| !who.is_empty() && at.contains('.') && !s.contains(char::is_whitespace));
            if ok { Ok(()) } else { Err(McpFieldError::NotEmail) }
        }
        Some("uri") => {
            let ok = s.split_once(':').is_some_and(|(scheme, rest)| !scheme.is_empty() && !rest.is_empty()) && !s.contains(char::is_whitespace);
            if ok { Ok(()) } else { Err(McpFieldError::NotLink) }
        }
        Some("date") => {
            if date(s) {
                Ok(())
            } else {
                Err(McpFieldError::NotDate)
            }
        }
        Some("date-time") => {
            let ok = s.split_once('T').is_some_and(|(d, t)| date(d) && t.len() >= 5 && t.get(2..3) == Some(":"));
            if ok { Ok(()) } else { Err(McpFieldError::NotDateTime) }
        }
        _ => Ok(()),
    }
}

/// What the person typed into `fields` (`content`, an object of the fields' names), as it's
/// sent: only the form's fields; or why it doesn't fit (the field's name, and why).
pub fn mcp_form_checked(fields: &[McpField], content: &Value) -> Result<Value, String> {
    let empty = serde_json::Map::new();
    let given = match content {
        Value::Null => &empty,
        Value::Object(o) => o,
        _ => return Err("`content` is an object of the form's fields".into()),
    };
    if let Some(other) = given.keys().find(|k| !fields.iter().any(|f| &f.name == *k)) {
        return Err(format!("the form has no field {}", other.chars().take(64).collect::<String>()));
    }
    let mut out = serde_json::Map::new();
    for f in fields {
        match mcp_field_checked(f, given.get(&f.name)) {
            Ok(Some(v)) => {
                out.insert(f.name.clone(), v);
            }
            Ok(None) => {}
            Err(e) => return Err(format!("{}: {}", f.title, e.said())),
        }
    }
    Ok(Value::Object(out))
}

impl Session {
    /// Server `server`, running call `call`, asks the person to fill in a form: kept for the
    /// window to show, none to answer yet; or put aside at once where no one may be asked.
    pub(super) fn mcp_form_asked(&mut self, call: u64, server: &str, ask: u64, message: String, fields: Vec<McpField>) -> Option<McpAnswer> {
        let aside = Some(McpAnswer::Elicited { action: McpAction::Cancel, content: Value::Null });
        let Some(m) = self.prefs.ai.mcp.iter().find(|m| m.id == server && m.on && m.ask_person) else { return aside };
        let forms = &self.ai.assistant.mcp_asks.forms;
        if forms.unattended || forms.waiting.len() >= FORMS_MOST {
            return aside;
        }
        let Some(chat) = self.mcp_call_chat(call).and_then(|id| self.ai.assistant.chats.get(id)) else { return aside };
        if !attended(chat) {
            return aside;
        }
        let form = McpForm { ask, chat: chat.id.clone(), server: m.name.clone(), message, fields, call };
        self.ai.assistant.mcp_asks.forms.waiting.insert(ask, form);
        None
    }

    /// The forms MCP servers ask the person to fill in, the oldest first.
    pub fn mcp_forms(&self) -> impl Iterator<Item = &McpForm> {
        self.ai.assistant.mcp_asks.forms.waiting.values()
    }

    /// MailCraft works with no window, no one there to fill in a form (the background agent):
    /// what's asked from now on is put aside at once, and so is what waits.
    pub fn assistant_unattended(&mut self) {
        let forms = &mut self.ai.assistant.mcp_asks.forms;
        forms.unattended = true;
        for ask in std::mem::take(&mut forms.waiting).into_keys() {
            self.jobs
                .push(Job::Mcp { work: McpWork::Answer { ask, answer: McpAnswer::Elicited { action: McpAction::Cancel, content: Value::Null } } });
        }
    }

    /// Chat `chat` stopped, or was deleted: the forms its calls asked are put aside, the servers
    /// told so, and the window closes them.
    pub(super) fn mcp_forms_let_go(&mut self, chat: &str) {
        let forms = &mut self.ai.assistant.mcp_asks.forms.waiting;
        let gone: Vec<u64> = forms.values().filter(|f| f.chat == chat).map(|f| f.ask).collect();
        for ask in gone {
            forms.remove(&ask);
            self.jobs
                .push(Job::Mcp { work: McpWork::Answer { ask, answer: McpAnswer::Elicited { action: McpAction::Cancel, content: Value::Null } } });
        }
    }

    /// Call `call` ended: the forms it asked go with it (it waited no longer for them).
    pub(in crate::session::ai) fn mcp_forms_end(&mut self, call: u64) {
        self.ai.assistant.mcp_asks.forms.waiting.retain(|_, f| f.call != call);
    }

    /// The person's answer to form `ask` of chat `chat`: sent (`content` checked first),
    /// declined or put aside.
    fn mcp_answer(&mut self, chat: &str, ask: u64, action: McpAction, content: &Value) -> CmdResult {
        let forms = &mut self.ai.assistant.mcp_asks.forms.waiting;
        let Some(form) = forms.get(&ask).filter(|f| f.chat == chat) else {
            return match action {
                McpAction::Accept => Err(CmdError::Failed("the MCP server no longer waits for this form".into())),
                // Nothing to send: it's put aside already.
                _ => Ok(json!({"ask": ask, "gone": true})),
            };
        };
        let content = match action {
            McpAction::Accept => mcp_form_checked(&form.fields, content).map_err(CmdError::Params)?,
            _ => Value::Null,
        };
        forms.remove(&ask);
        self.jobs.push(Job::Mcp { work: McpWork::Answer { ask, answer: McpAnswer::Elicited { action, content } } });
        Ok(json!({"ask": ask, "action": action.code()}))
    }
}

/// Whether the person is in `chat`: one they began, not an automation's, nor one arriving mail
/// started or a loop woke.
fn attended(chat: &Chat) -> bool {
    chat.automation.is_none() && chat.automation_origin.is_none() && !chat.started_by_mail && chat.loop_id.is_none()
}

pub(in crate::session::ai::assistant) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("assistant.mcpAnswer", "Answer a form an MCP server asks you to fill in", WHERE, |s, v| {
            let chat = p::req_str(v, "chat")?.to_string();
            let ask = v.get("ask").and_then(Value::as_u64).ok_or_else(|| CmdError::Params("`ask` (a number) is required".into()))?;
            let action = match p::req_str(v, "action")? {
                "accept" => McpAction::Accept,
                "decline" => McpAction::Decline,
                "cancel" => McpAction::Cancel,
                _ => return Err(CmdError::Params("`action` is accept, decline or cancel".into())),
            };
            s.mcp_answer(&chat, ask, action, v.get("content").unwrap_or(&Value::Null))
        })
        .params(r#"{"chat": string, "ask": number, "action": "accept"|"decline"|"cancel", "content"?: {field: value} (accept: what was typed, checked against the form)} (the person's alone)"#),
    ]
}
