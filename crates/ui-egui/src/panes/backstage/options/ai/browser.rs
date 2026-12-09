//! Browser choices used by scripts and chats.
use super::*;
use crate::panes::assistant::browser_ready as ready;
use mailcraft_engine::model::job::BrowserTarget;

pub(super) fn settings(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    // Opening the section checks whether each local browser is ready, said under the picker,
    // and so does saving another while it's open.
    ready::check_when_due(s, ui, egui::Id::unique("ai-settings-browser-readiness"), acts);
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
        // What choosing `id` asks for: CEF and agent-browser each make the other the alternate,
        // unless one of a person's own was set.
        let choose = |id: &str| {
            let mut params = json!({"on":s.prefs.ai.script_browser_on,"endpoint":id});
            let alternate = s.prefs.ai.script_browser_alternate.as_ref().map(ToString::to_string);
            let other = match id {
                "cef" => Some("agent-browser"),
                "agent-browser" => Some("cef"),
                _ => None,
            };
            if let Some(other) = other
                && alternate.as_deref().is_none_or(|value| matches!(value, "cef" | "agent-browser"))
            {
                params["alternate"] = json!(other);
            }
            Action::Run("ai.scriptBrowser", params)
        };
        // The choices, as the list offers them, by what each saves.
        let mut choices: Vec<(String, String)> = Vec::new();
        if cfg!(target_os = "macos") {
            choices.push(("chrome-tab".to_owned(), tl!("Chrome tab").to_owned()));
        }
        for server in s.browser_mcp_servers() {
            choices.push((format!("mcp:{}", server.name), tf!("MCP tools · {name}", name = &server.name)));
        }
        choices.push(("cef".to_owned(), "CEF".to_owned()));
        choices.push(("agent-browser".to_owned(), "agent-browser".to_owned()));
        let picker = egui::ComboBox::from_id_salt("script-browser-default-picker").selected_text(label).show_choices(ui, |ui| {
            for (id, name) in &choices {
                if ui.selectable_label(&saved_provider == id, name.as_str()).clicked() && &saved_provider != id {
                    acts.push(choose(id));
                }
            }
        });
        // Named, and chosen from with the arrow keys as the other drop-downs are: a screen
        // reader's user can't reach the open list's choices.
        let response = picker.response.accessible_name(tl!("Default browser"));
        let ids: Vec<String> = choices.iter().map(|(id, _)| id.clone()).collect();
        let mut chosen = saved_provider.clone();
        crate::drop_down::keys(ui, &response, &mut chosen, &ids);
        if chosen != saved_provider {
            acts.push(choose(&chosen));
        }
    });
    // The default, then the alternate, each as ready as the last check found: under the picker
    // while it's shown (a search can leave it out).
    let picker_shown = finding(ui).is_none_or(|q| tl!("Default browser").to_lowercase().contains(&q) || location.to_lowercase().contains(&q));
    if picker_shown {
        ready::show(s, t, ui, &target);
        if let Some(alternate) = s.prefs.ai.alternate_browser().filter(|a| a != &target) {
            ready::show(s, t, ui, &alternate);
        }
    }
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
