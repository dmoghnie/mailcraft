//! A form an MCP server asks the person to fill in while one of its tools runs for a chat
//! (MCP's elicitation): the server's name and its message, each field with its label over it
//! and what's wrong under it, and a line saying never to type a password here. Send checks what
//! was typed against the form first; Decline says no; Cancel, or closing it, puts it aside.
//! The window opens it as a form waits ([`follow`]), and closes it once the server stops
//! waiting; the engine shows none where no one is asked.

use mailcraft_engine::model::{McpField, McpFieldKind};
use mailcraft_engine::{McpFieldError, McpForm, Session, mcp_field_checked};

use serde_json::Value;

use crate::menus::Choices as _;

use super::*;

/// What the dialog holds while it's open: the form, and what's typed in each of its fields.
#[derive(Clone)]
pub struct ElicitForm {
    pub ask: u64,
    pub chat: String,
    pub server: String,
    pub message: String,
    pub fields: Vec<McpField>,
    /// What's typed or chosen in each field, by its place.
    pub typed: Vec<Typed>,
    /// Why each field doesn't fit, by its place, once Send was pressed.
    pub wrong: Vec<Option<McpFieldError>>,
    pub error: Option<String>,
}

/// What's typed or chosen in a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    Text(String),
    Yes(bool),
    Choice(Option<usize>),
}

impl std::fmt::Debug for ElicitForm {
    /// Its sizes alone: what's typed may be the person's own.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ElicitForm({}, {} fields)", self.ask, self.fields.len())
    }
}

impl ElicitForm {
    pub fn of(form: &McpForm) -> ElicitForm {
        ElicitForm::new(form.ask, &form.chat, &form.server, &form.message, form.fields.clone())
    }

    /// Form `ask` of chat `chat`, which server `server` asks with `message`, nothing typed yet.
    pub fn new(ask: u64, chat: &str, server: &str, message: &str, fields: Vec<McpField>) -> ElicitForm {
        let typed = fields
            .iter()
            .map(|f| match f.kind {
                McpFieldKind::Boolean => Typed::Yes(false),
                McpFieldKind::Choice { .. } => Typed::Choice(None),
                _ => Typed::Text(String::new()),
            })
            .collect();
        ElicitForm {
            ask,
            chat: chat.to_string(),
            server: server.to_string(),
            message: message.to_string(),
            wrong: vec![None; fields.len()],
            fields,
            typed,
            error: None,
        }
    }

    /// What's in field `i`, as it's sent: none when left empty. A number that can't be read is
    /// given as it was typed, for the check to say so.
    fn value(&self, i: usize) -> Option<Value> {
        let field = self.fields.get(i)?;
        match (self.typed.get(i)?, &field.kind) {
            (Typed::Text(s), _) if s.trim().is_empty() => None,
            (Typed::Text(s), McpFieldKind::Number { .. }) => {
                let s = s.trim();
                let n = s
                    .parse::<i64>()
                    .ok()
                    .map(Value::from)
                    .or_else(|| s.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number));
                Some(n.unwrap_or_else(|| Value::String(s.to_string())))
            }
            (Typed::Text(s), _) => Some(Value::String(s.clone())),
            (Typed::Yes(b), _) => Some(Value::Bool(*b)),
            (Typed::Choice(c), McpFieldKind::Choice { options, .. }) => c.and_then(|c| options.get(c)).map(|o| Value::String(o.clone())),
            (Typed::Choice(_), _) => None,
        }
    }

    /// What's typed, checked field by field: the answer's content, or none with why each field
    /// that doesn't fit doesn't.
    fn checked(&mut self) -> Option<Value> {
        let mut content = serde_json::Map::new();
        for i in 0..self.fields.len() {
            let v = self.value(i);
            let checked = self.fields.get(i).map(|f| mcp_field_checked(f, v.as_ref()));
            if let Some(slot) = self.wrong.get_mut(i) {
                *slot = checked.as_ref().and_then(|c| c.as_ref().err().copied());
            }
            if let (Some(Ok(Some(v))), Some(f)) = (checked, self.fields.get(i)) {
                content.insert(f.name.clone(), v);
            }
        }
        self.wrong.iter().all(Option::is_none).then_some(Value::Object(content))
    }

    /// `assistant.mcpAnswer`'s params for `action`, with `content`.
    fn answer(&self, action: &str, content: Value) -> Value {
        json!({"chat": self.chat, "ask": self.ask, "action": action, "content": content})
    }
}

/// The form the window shows: one that waits opened when no dialog is, and one the server no
/// longer waits for closed.
pub(crate) fn follow(session: &Session, dialog: &mut Option<Dialog>) {
    match dialog {
        Some(Dialog::Elicit(f)) if !session.mcp_forms().any(|w| w.ask == f.ask) => *dialog = None,
        None => *dialog = session.mcp_forms().next().map(|w| Dialog::Elicit(Box::new(ElicitForm::of(w)))),
        _ => {}
    }
}

/// Closed without an answer (Escape, or the window's close): put aside.
pub(crate) fn closed(f: &ElicitForm) -> Action {
    Action::Submit("assistant.mcpAnswer", f.answer("cancel", Value::Null))
}

/// Why a field doesn't fit, said.
fn wrong_said(e: McpFieldError) -> &'static str {
    match e {
        McpFieldError::Required => tl!("Fill this in"),
        McpFieldError::TooShort => tl!("Too short"),
        McpFieldError::TooLong => tl!("Too long"),
        McpFieldError::NotEmail => tl!("Not an email address"),
        McpFieldError::NotLink => tl!("Not a web address"),
        McpFieldError::NotDate => tl!("Not a date: type it as YYYY-MM-DD"),
        McpFieldError::NotDateTime => tl!("Not a date and time: type it as YYYY-MM-DDTHH:MM"),
        McpFieldError::NotNumber => tl!("Not a number"),
        McpFieldError::NotWhole => tl!("Not a whole number"),
        McpFieldError::TooSmall => tl!("Too small"),
        McpFieldError::TooLarge => tl!("Too large"),
        McpFieldError::NotChoice => tl!("Choose one"),
        McpFieldError::NotYesNo | McpFieldError::NotText => tl!("Not what this field takes"),
    }
}

pub(crate) fn draw(ui: &mut Ui, f: &mut ElicitForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    title(ui, t, &tf!("{server} asks you", server = f.server));
    let w = ui.available_width();
    // The server's own words: shown as they are, never translated.
    ui.add(egui::Label::new(RichText::new(f.message.as_str()).color(t.text)).wrap());
    for i in 0..f.fields.len() {
        ui.add_space(crate::sizes::GAP_M);
        field(ui, f, i, t, w);
    }
    ui.add_space(crate::sizes::GAP_M);
    let warn = tl!("What you send goes to this MCP server. Never type a password here");
    ui.add(egui::Label::new(RichText::new(warn).color(t.dim)).wrap());
    if let Some(e) = &f.error {
        ui.add_space(crate::sizes::GAP_S);
        field_error(ui, t, e);
    }
    let (send, decline, cancel) = buttons_also(ui, t, "Send", true, Some("Decline"), None);
    if send && let Some(content) = f.checked() {
        acts.push(Action::Submit("assistant.mcpAnswer", f.answer("accept", content)));
    } else if decline {
        acts.push(Action::Submit("assistant.mcpAnswer", f.answer("decline", Value::Null)));
    } else if cancel {
        acts.push(closed(f));
    }
    // Answered, it closes once the engine has the answer.
    true
}

/// Field `i`: its label over it (a yes or no beside its box), what the server says of it, its
/// box or choices, and what's wrong under it.
fn field(ui: &mut Ui, f: &mut ElicitForm, i: usize, t: &Tokens, w: f32) {
    let (Some(field), Some(typed)) = (f.fields.get(i), f.typed.get_mut(i)) else { return };
    let label = if field.required { format!("{} *", field.title) } else { field.title.clone() };
    match (typed, &field.kind) {
        (Typed::Yes(b), _) => {
            ui.checkbox(b, label.as_str());
        }
        (Typed::Choice(c), McpFieldKind::Choice { names, .. }) => {
            ui.label(RichText::new(label.as_str()).size(crate::sizes::BODY).color(t.text));
            let shown = c.and_then(|c| names.get(c)).map_or(tl!("Choose one"), String::as_str);
            let picked = egui::ComboBox::from_id_salt(("mcp-form-choice", i)).width(w).selected_text(shown).show_choices(ui, |ui| {
                for (n, name) in names.iter().enumerate() {
                    ui.selectable_value(c, Some(n), name.as_str());
                }
            });
            crate::widgets::named(ui, &picked.response, &field.title, true, None);
        }
        (Typed::Text(s), kind) => {
            ui.label(RichText::new(label.as_str()).size(crate::sizes::BODY).color(t.text));
            // How a day is written, in the window's language, as every date box says it.
            let hint = match kind {
                McpFieldKind::Text { format: Some(f), .. } if f == "date" => tl!("YYYY-MM-DD").to_string(),
                McpFieldKind::Text { format: Some(f), .. } if f == "date-time" => format!("{}THH:MM", tl!("YYYY-MM-DD")),
                McpFieldKind::Text { format: Some(f), .. } if f == "email" => "name@example.com".to_string(),
                _ => String::new(),
            };
            let r = ui.add(crate::widgets::line_edit(s).hint_text(hint).desired_width(w));
            crate::widgets::named(ui, &r, &field.title, true, None);
        }
        (Typed::Choice(_), _) => {}
    }
    if !field.about.is_empty() {
        ui.add(egui::Label::new(RichText::new(field.about.as_str()).color(t.faint).small()).wrap());
    }
    if let Some(e) = f.wrong.get(i).copied().flatten() {
        field_error(ui, t, wrong_said(e));
    }
}
