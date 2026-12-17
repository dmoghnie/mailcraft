//! The person's standing instructions changed by the assistant (`settings/instructions.rs`): a
//! proposal like any other change, made only once the person approves it. For one account's,
//! the chat's model must be allowed that account's mail, as it must be to read them.

use mailcraft_model::AiTool;
use serde_json::{Value, json};

use super::Change;
use crate::Session;
use crate::session::ai::assistant::Chat;
use crate::session::ai::assistant::looking::said;
use crate::session::ai::settings::STANDING_MOST;

pub(in crate::session::ai::assistant) const CHANGE_INSTRUCTIONS: &str = "change_instructions";

/// The tool, as the model is told it.
pub(in crate::session::ai::assistant) fn tool() -> AiTool {
    AiTool {
        name: CHANGE_INSTRUCTIONS.into(),
        description: "Propose changing the person's standing instructions (the ones you were given first), only when they ask you to remember something for everything you do for them, or to change what those say. Give the whole new text: it replaces what's there. The person approves it or not; nothing changes until they do.".into(),
        schema: json!({"type": "object", "properties": {
            "text": {"type": "string", "description": "The instructions as they'll be, all of them (\"\": none)", "maxLength": STANDING_MOST},
            "account": {"type": "string", "description": "The account whose mail they're for (its id); none: for every account"}}, "required": ["text"]}),
    }
}

impl Session {
    /// The change `input` asks for, checked: within the size kept, and for an account whose
    /// mail the chat's model may have.
    pub(super) fn instructions_change_of(&mut self, chat: &Chat, input: &Value) -> Result<Change, String> {
        let text = input.get("text").and_then(Value::as_str).ok_or("`text` is required")?.trim().to_string();
        if text.chars().count() > STANDING_MOST {
            return Err(format!("`text`: at most {STANDING_MOST} characters"));
        }
        let account = input.get("account").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
        if let Some(a) = &account {
            self.readable_by(chat, a)?;
        }
        Ok(Change::Instructions { account, text })
    }

    /// What the card says of it: the whole text, as it'll be told first to every model from
    /// then on, so what's approved is all seen (a model led by a message it read could hide
    /// more past a line's worth).
    pub(super) fn instructions_line(&self, account: Option<&str>, text: &str) -> String {
        let to = if text.is_empty() { "none".to_string() } else { format!("“{text}”") };
        match account.and_then(|a| self.account(a)) {
            Some(a) => format!("Change your standing instructions for {} to {to}", a.config.email),
            None => format!("Change your standing instructions to {to}"),
        }
    }

    /// The change approved, made.
    pub(super) fn instructions_changed(&mut self, account: Option<&str>, text: &str) -> Result<String, String> {
        self.standing_set(account, text).map_err(|e| said(&e))?;
        Ok("Done: the standing instructions are changed.".into())
    }
}
