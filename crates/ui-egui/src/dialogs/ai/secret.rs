//! A secret for MailCraft's AI and its scripts (issue #225): added or changed in AI settings,
//! its value typed in a field that hides it; a key the person was about to send in a chat,
//! offered to be kept as one instead; a key in a kept script's code moved into one; and the
//! question before one is removed, which can't be undone.

use serde_json::Value;

use super::*;

/// What the form is for.
#[derive(Clone, PartialEq)]
pub enum SecretFor {
    /// A secret added.
    New,
    /// A secret's hosts changed, and its value when one is typed.
    Change,
    /// What the person was about to say (with command `id` and its `params`) holds what looks
    /// like a key (of kind `kind`): kept as a secret, it's said with the secret's name in its
    /// place; or said anyway.
    Pasted { id: &'static str, params: Value, kind: String },
    /// Kept script `script` holds a key (of kind `kind`) on line `line`.
    Move { script: String, kind: String, line: usize },
}

/// A secret's form: its name, the hosts it may go to (as typed), and its value (never kept
/// past the dialog).
#[derive(Clone)]
pub struct SecretForm {
    pub purpose: SecretFor,
    pub name: String,
    pub hosts: String,
    pub value: String,
    pub error: Option<String>,
}

impl SecretForm {
    pub fn new() -> SecretForm {
        SecretForm { purpose: SecretFor::New, name: String::new(), hosts: String::new(), value: String::new(), error: None }
    }

    /// Secret `name`, going to `hosts`, to change.
    pub fn change(name: &str, hosts: &[String]) -> SecretForm {
        SecretForm { purpose: SecretFor::Change, name: name.into(), hosts: hosts.join(", "), ..SecretForm::new() }
    }

    /// What `assistant.send` (or `.edit`) answered for `params` holding a key: `credential`,
    /// with the name and hosts it suggests.
    pub fn pasted(id: &'static str, params: Value, credential: &Value) -> SecretForm {
        let hosts: Vec<&str> = credential["hosts"].as_array().map_or_else(Vec::new, |h| h.iter().filter_map(Value::as_str).collect());
        SecretForm {
            purpose: SecretFor::Pasted { id, params, kind: credential["kind"].as_str().unwrap_or_default().to_string() },
            name: credential["name"].as_str().unwrap_or_default().to_string(),
            hosts: hosts.join(", "),
            ..SecretForm::new()
        }
    }

    /// The key in kept script `script`, to move.
    pub fn moving(script: &str, kind: &str, line: usize) -> SecretForm {
        SecretForm { purpose: SecretFor::Move { script: script.into(), kind: kind.into(), line }, ..SecretForm::new() }
    }

    /// The hosts as typed, one by one.
    pub fn host_list(&self) -> Vec<String> {
        self.hosts.split([',', ' ', '\n', ';']).map(str::trim).filter(|h| !h.is_empty()).map(str::to_string).collect()
    }

    fn ready(&self) -> bool {
        let value = match self.purpose {
            SecretFor::New => !self.value.trim().is_empty(),
            _ => true,
        };
        mailcraft_engine::secret_name_ok(self.name.trim()) && !self.host_list().is_empty() && value
    }
}

/// Its name and what it's for alone: neither the value typed nor what was about to be said
/// (which holds the key) reaches a log.
impl std::fmt::Debug for SecretForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let purpose = match &self.purpose {
            SecretFor::New => "new",
            SecretFor::Change => "change",
            SecretFor::Pasted { .. } => "pasted",
            SecretFor::Move { .. } => "move",
        };
        f.debug_struct("SecretForm").field("purpose", &purpose).field("name", &self.name).finish_non_exhaustive()
    }
}

impl Default for SecretForm {
    fn default() -> Self {
        SecretForm::new()
    }
}

/// A key's kind, as the person reads it.
pub(crate) fn kind_said(kind: &str) -> &'static str {
    match kind {
        "privateKey" => tl!("a private key"),
        "jwt" => tl!("a sign-in token"),
        "field" => tl!("a key or password"),
        _ => tl!("an API key or token"),
    }
}

pub(crate) fn draw(ui: &mut Ui, f: &mut SecretForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_M);
    let (heading, said) = match &f.purpose {
        SecretFor::New => (tl!("Add a secret"), tl!("Scripts read it by its name with secret(), only in a web request to the hosts below. It's kept in the keychain, and never shown to a model.").to_string()),
        SecretFor::Change => (tl!("Change a secret"), tl!("Scripts read it by its name with secret(), only in a web request to the hosts below. It's kept in the keychain, and never shown to a model.").to_string()),
        SecretFor::Pasted { kind, .. } => (
            tl!("Keep it as a secret?"),
            tf!("What you were about to send looks like {kind}, so it wasn't sent. Kept as a secret, the chat is told its name alone, and scripts send it only to the hosts below.", kind = kind_said(kind)),
        ),
        SecretFor::Move { script, kind, line } => (
            tl!("Move the key to a secret"),
            tf!("{script} holds {kind} on line {line}. Moved to a secret, the script reads it by its name with secret(), and its earlier versions no longer hold it.", script = script.as_str(), kind = kind_said(kind), line = line),
        ),
    };
    title_as_is(ui, t, heading);
    ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
    ui.add_space(crate::sizes::GAP_M);
    let w = ui.available_width();
    label_over(ui, t, "Name");
    if f.purpose == SecretFor::Change {
        ui.label(RichText::new(&f.name).color(t.text));
    } else {
        let edit = ui.add(crate::widgets::line_edit(&mut f.name).hint_text("postscan").char_limit(40).desired_width(w));
        ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("Name")));
    }
    ui.add_space(crate::sizes::GAP_M);
    label_over(ui, t, "Hosts it may go to");
    let edit = ui.add(crate::widgets::line_edit(&mut f.hosts).hint_text("api.example.com").desired_width(w));
    ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("Hosts it may go to")));
    if matches!(f.purpose, SecretFor::New | SecretFor::Change) {
        ui.add_space(crate::sizes::GAP_M);
        label_over(ui, t, "Value");
        let hint = if f.purpose == SecretFor::Change { tl!("Kept in the keychain: type to change it") } else { tl!("The key or password") };
        let edit = ui.add(crate::widgets::line_edit(&mut f.value).password(true).hint_text(hint).desired_width(w));
        ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(tl!("Value")));
    }
    if let Some(e) = &f.error {
        ui.add_space(crate::sizes::GAP_S);
        field_error(ui, t, e);
    }
    let ready = f.ready();
    let name = f.name.trim().to_string();
    let hosts = f.host_list();
    match &f.purpose {
        SecretFor::Pasted { id, params, .. } => {
            let (ok, anyway, cancel) = buttons_also(ui, t, "Keep as a secret", ready, Some("Send anyway"), None);
            if ok && ready {
                f.error = None;
                acts.push(Action::KeepPasted(Box::new(f.clone())));
            } else if anyway {
                let mut p = params.clone();
                p["anyway"] = json!(true);
                acts.push(Action::Run(id, p));
                return false;
            }
            !cancel
        }
        SecretFor::Move { script, .. } => {
            let (ok, cancel) = buttons(ui, t, "Move", ready);
            if ok && ready {
                f.error = None;
                acts.push(Action::Submit("ai.secretMove", json!({"script": script, "name": name, "hosts": hosts})));
            }
            !cancel
        }
        SecretFor::New | SecretFor::Change => {
            let (ok, cancel) = buttons(ui, t, "Save", ready);
            if ok && ready {
                f.error = None;
                let mut p = json!({"name": name, "hosts": hosts});
                if !f.value.trim().is_empty() {
                    p["value"] = json!(f.value.trim());
                }
                f.value.clear();
                acts.push(Action::Submit("ai.secretSave", p));
            }
            !cancel
        }
    }
}

/// Asked before secret `name` is removed: its value is forgotten by the keychain, and scripts
/// that read it can't.
pub(crate) fn draw_remove(ui: &mut Ui, name: &str, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(crate::sizes::DIALOG_S);
    title_as_is(ui, t, &tf!("Remove the secret {name}?", name = name));
    let said = tl!("Its value is forgotten, and scripts that read it can't any more. This can't be undone.");
    ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
    let (ok, cancel) = danger_buttons(ui, t, "Remove", true);
    if ok {
        acts.push(Action::Run("ai.secretDelete", json!({"name": name})));
        return false;
    }
    !cancel
}
