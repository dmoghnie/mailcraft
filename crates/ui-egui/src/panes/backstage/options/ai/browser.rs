//! Browser choices used by scripts and chats.
use super::*;
use mailcraft_engine::model::job::BrowserTarget;

pub(super) fn settings(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let label = tl!("Allow scripts to use a local browser");
    setting_by(s, "ai.scriptBrowser", ui, t, false, label, None, |ui| {
        let mut on = s.prefs.ai.active_browser_endpoint().is_some();
        if widgets::switch(ui, t, &mut on, label).changed() {
            acts.push(Action::Run("ai.scriptBrowser", json!({"on": on})));
        }
    });
    let target = s.prefs.ai.browser_endpoint();
    let saved_provider = target.to_string();
    let location = match &target {
        BrowserTarget::Cef | BrowserTarget::AgentBrowser => tl!("Opens in the Browser view of each chat."),
        BrowserTarget::ChromeTab => tl!("Share a tab from the MailCraft extension in Chrome, then enter its code in the chat."),
        BrowserTarget::Mcp(_) => tl!("The selected MCP server controls the browser. Check its connection in MCP servers."),
        BrowserTarget::Endpoint(_) => tl!("Connects to a browser on this computer. Check its address in advanced browser settings."),
    };
    setting_by(s, "ai.scriptBrowser", ui, t, false, tl!("Default browser"), Some(location), |ui| {
        let label = match &target {
            BrowserTarget::Mcp(name) => tf!("MCP tools · {name}", name = name),
            BrowserTarget::Cef => "CEF".to_owned(),
            BrowserTarget::AgentBrowser => "agent-browser".to_owned(),
            BrowserTarget::ChromeTab => tl!("Chrome tab").to_owned(),
            BrowserTarget::Endpoint(_) => tl!("Browser debugging endpoint").to_owned(),
        };
        egui::ComboBox::from_id_salt("script-browser-default-picker").selected_text(label).show_choices(ui, |ui| {
            if cfg!(target_os = "macos")
                && ui.selectable_label(saved_provider == "chrome-tab", tl!("Chrome tab")).clicked()
                && saved_provider != "chrome-tab"
            {
                acts.push(Action::Run("ai.scriptBrowser", json!({"on":s.prefs.ai.script_browser_on,"endpoint":"chrome-tab"})));
            }
            for server in s.browser_mcp_servers() {
                let id = format!("mcp:{}", server.name);
                if ui.selectable_label(saved_provider == id, tf!("MCP tools · {name}", name = &server.name)).clicked() && saved_provider != id {
                    acts.push(Action::Run("ai.scriptBrowser", json!({"on":s.prefs.ai.script_browser_on,"endpoint":id})));
                }
            }
            for (id, name, other) in [("cef", "CEF", "agent-browser"), ("agent-browser", "agent-browser", "cef")] {
                if ui.selectable_label(saved_provider == id, name).clicked() && saved_provider != id {
                    let mut params = json!({"on":s.prefs.ai.script_browser_on,"endpoint":id});
                    let alternate = s.prefs.ai.script_browser_alternate.as_ref().map(ToString::to_string);
                    if alternate.as_deref().is_none_or(|value| matches!(value, "cef" | "agent-browser")) {
                        params["alternate"] = json!(other);
                    }
                    acts.push(Action::Run("ai.scriptBrowser", params));
                }
            }
        });
    });
    let advanced_id = ui.make_persistent_id("advanced-browser-settings");
    let mut advanced = ui.data(|d| d.get_temp::<bool>(advanced_id)).unwrap_or_default();
    setting(ui, t, false, tl!("Advanced browser settings"), None, |ui| {
        let label = if advanced { tl!("Show fewer") } else { tl!("Show more") };
        let button = ui.button(label);
        ui.ctx().accesskit_node_builder(button.id, |node| {
            node.set_label(tl!("Advanced browser settings"));
            node.set_expanded(advanced);
        });
        if button.clicked() {
            advanced = !advanced;
            ui.data_mut(|d| d.insert_temp(advanced_id, advanced));
        }
    });
    // Settings search can still reach a collapsed advanced field.
    if advanced || finding(ui).is_some() {
        let endpoint = if matches!(target, BrowserTarget::Endpoint(_)) { saved_provider.clone() } else { String::new() };
        for (field, label, saved) in [
            ("endpoint", tl!("Browser debugging endpoint"), endpoint),
            ("alternate", tl!("Alternate browser"), s.prefs.ai.alternate_browser().map(|a| a.to_string()).unwrap_or_default()),
        ] {
            setting_by(s, "ai.scriptBrowser", ui, t, false, label, None, |ui| {
                let id = egui::Id::unique(("script-browser-endpoint", field));
                let mut text = ui
                    .data(|d| d.get_temp::<(String, String)>(id))
                    .filter(|(baseline, _)| baseline == &saved)
                    .map_or_else(|| saved.clone(), |(_, text)| text);
                let mut editor = widgets::line_edit(&mut text).char_limit(64);
                if field == "endpoint" {
                    editor = editor.hint_text("127.0.0.1:9222");
                }
                let edit = ui.add(editor);
                ui.ctx().accesskit_node_builder(edit.id, |node| {
                    node.set_label(label);
                    if s.command_locked("ai.scriptBrowser").is_some() {
                        node.set_description(tl!("Set by your organisation"));
                    }
                });
                if text != saved {
                    ui.data_mut(|d| d.insert_temp(id, (saved, text.clone())));
                    if ui.button(tl!("Save")).clicked() {
                        let mut params = json!({"on":s.prefs.ai.script_browser_on});
                        params[field] = if field == "alternate" && text.trim().is_empty() { serde_json::Value::Null } else { json!(text) };
                        acts.push(Action::Run("ai.scriptBrowser", params));
                    }
                } else {
                    ui.data_mut(|d| d.remove::<(String, String)>(id));
                }
            });
        }
    }
}
