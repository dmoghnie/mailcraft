//! What an agent is granted, in its summary (design 5, 6.3): the accounts whose mail it reads,
//! then each thing it may use of what AI settings hold (a folder to save into, a secret, an MCP
//! server, the web) with **Revoke**, and each change it's always allowed with **Forget**. Both
//! happen at once, with Undo in the notice: a grant given back is put back as it was.
//!
//! The Assistant uses what AI settings allow, which is where that's changed: its grants are
//! said in short, with nothing to revoke here.

use egui::{RichText, Ui};
use mailcraft_engine::allowing::AllowSource;
use mailcraft_engine::{AgentBox, Session};
use serde_json::{Value, json};

use super::super::board::facts;
use crate::panes::assistant::allowed_action_said;
use crate::sizes::{BODY, CAPTION, PANE_CONTROL_H};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

/// A grant as its row says it, by `agent.revoke`'s `kind` and `name`: "Folder: Scans".
pub(crate) fn grant_said(s: &Session, kind: &str, name: &str) -> String {
    match kind {
        "folder" => {
            let folder = s.prefs.ai.save_folders.iter().find(|f| f.id == name).map_or_else(|| name.to_string(), |f| f.name());
            tf!("Folder: {name}", name = folder)
        }
        "secret" => tf!("Secret: {name}", name = name),
        "mcp" => tf!("MCP server: {name}", name = name),
        _ => tl!("The web").to_string(),
    }
}

/// What `agent.revoke` took away, as the notice with Undo says it (`p`: its params).
pub(crate) fn revoked_said(s: &Session, p: &Value) -> String {
    let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default();
    if text("kind") == "always" {
        let action = serde_json::from_value(match p.get("action") {
            Some(Value::String(kind)) => json!({"kind": kind}),
            Some(a) => a.clone(),
            None => Value::Null,
        });
        let change = action.map(|a| allowed_action_said(s, &a)).unwrap_or_default();
        return tf!("No longer always allowed: {change}", change = change);
    }
    tf!("Grant revoked: {grant}", grant = grant_said(s, text("kind"), text("name")))
}

/// A row: what's granted, and at its end the button that takes it away. Whether it was clicked.
fn row(ui: &mut Ui, t: &Tokens, n: usize, said: &str, button: &str) -> bool {
    let size = egui::vec2(ui.available_width(), PANE_CONTROL_H);
    ui.push_id(("assistant-agent-grant", n), |ui| {
        ui.allocate_ui_with_layout(size, crate::bidi::row_from_end(egui::Align::Center), |ui| {
            let take = widgets::pane_button(ui, widgets::ButtonKind::Secondary, button, t, true);
            // Named whole to a screen reader: each row has the same button.
            widgets::named(ui, &take, &format!("{}: {said}", tl!(button)), true, None);
            ui.with_layout(crate::bidi::row_from_start(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(said).font(theme::regular(BODY)).color(t.text)).truncate()).on_hover_text(said);
            });
            take.clicked()
        })
        .inner
    })
    .inner
}

pub(super) fn show(s: &Session, st: &UiState, ui: &mut Ui, b: &AgentBox, acts: &mut Vec<Action>) {
    let t = st.tokens;
    super::heading(ui, &t, tl!("Grants"));
    let said = facts::grants_said(s, b);
    if b.agent.built_in() {
        for part in said {
            ui.add(egui::Label::new(RichText::new(part).font(theme::regular(BODY)).color(t.text)).wrap());
        }
        return;
    }
    // The accounts it reads: part of what a reply goes by, changed in its editor.
    if let Some(mail) = said.first() {
        ui.add(egui::Label::new(RichText::new(mail).font(theme::regular(BODY)).color(t.text)).wrap());
    }
    let (ai, grants, id) = (&s.prefs.ai, &b.agent.grants, &b.agent.id);
    let folders = ai.save_folders.iter().filter(|f| grants.folders.has(&f.id)).map(|f| ("folder", f.id.clone()));
    let secrets = ai.secrets.iter().filter(|k| grants.secrets.has(&k.name)).map(|k| ("secret", k.name.clone()));
    let servers = ai.mcp.iter().filter(|m| grants.mcp.has(&m.name)).map(|m| ("mcp", m.name.clone()));
    let web = (grants.web && (ai.web_search.is_some() || ai.web_fetch || ai.script_web_enabled)).then(|| ("web", String::new()));
    let held: Vec<(&str, String)> = folders.chain(secrets).chain(servers).chain(web).collect();
    let mut n = 0usize;
    for (kind, name) in &held {
        if row(ui, &t, n, &grant_said(s, kind, name), "Revoke") {
            acts.push(Action::Run("agent.revoke", json!({"id": id, "kind": kind, "name": name})));
        }
        n += 1;
    }
    // What it's always allowed: its own rules, and those of each of its triggers.
    let its = |source: &AllowSource| match source {
        AllowSource::Agent { id: of } => (of == id).then_some(None),
        AllowSource::Automation { name } => b.triggers.iter().any(|x| &x.name == name).then(|| Some(name.clone())),
        AllowSource::Chats | AllowSource::OutsideAgents => None,
    };
    let rules: Vec<_> = ai.always.iter().filter_map(|r| its(&r.source).map(|trigger| (r, trigger))).collect();
    for (r, trigger) in &rules {
        let change = allowed_action_said(s, &r.action);
        let said = match trigger {
            Some(name) => tf!("Always allowed in {trigger}: {change}", trigger = name.as_str(), change = change),
            None => tf!("Always allowed: {change}", change = change),
        };
        if row(ui, &t, n, &said, "Forget") {
            acts.push(Action::Run("agent.revoke", json!({"id": id, "kind": "always", "action": r.action, "trigger": trigger})));
        }
        n += 1;
    }
    if held.is_empty() && rules.is_empty() {
        let none = tl!("Nothing else is granted: Edit agent grants folders, secrets, MCP servers and the web");
        ui.add(egui::Label::new(RichText::new(none).font(theme::regular(CAPTION)).color(t.dim)).wrap());
    }
}
