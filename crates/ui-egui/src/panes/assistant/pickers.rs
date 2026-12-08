//! The model a chat asks and the browser it uses, each picked from those set up, and why none
//! may be asked.

use super::*;

/// The model the chat asks, picked from those set up, and where it is; or why none may be asked.
pub(super) fn model(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let mut new = Chat::default();
    new.profile.clone_from(&st.assistant.profile);
    let asked = s.assistant_model(chat.unwrap_or(&new));
    let named = chat.map_or(&new.profile, |c| &c.profile).clone();
    let current = asked
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|_| named.as_deref().and_then(|id| s.prefs.ai.profile(id)).map_or_else(|| tl!("No model").to_string(), |p| p.name.clone()));
    ui.horizontal(|ui| {
        let picked = egui::ComboBox::from_id_salt("assistant-model").selected_text(current).show_choices(ui, |ui| pick_model(s, ui, &named));
        widgets::named(ui, &picked.response, tl!("Model"), true, None);
        if let Some(Some(id)) = picked.inner {
            match chat {
                Some(c) => acts.push(Action::Run("assistant.model", json!({"chat": c.id, "profile": id}))),
                None => st.assistant.profile = Some(id).filter(|id| !id.is_empty()),
            }
        }
        // Cut short to fit, whole on hover: a long model's name (Ollama's `owner/Name:tag`)
        // stretched the pane past its width.
        if let Ok(p) = &asked {
            ui.add(egui::Label::new(RichText::new(where_it_is(p)).small().color(t.faint)).truncate());
        }
    });
    let alternate = chat.map_or(st.assistant.new_chat_alternate_browser, |c| c.alternate_browser);
    if s.prefs.ai.script_browser_on {
        let mut routes = vec![(s.prefs.ai.browser_endpoint().to_string(), false)];
        if let Some(other) = s.prefs.ai.alternate_browser() {
            routes.push((other.to_string(), true));
        }
        if routes[0].0.starts_with("mcp:") {
            for native in ["cef", "agent-browser"] {
                if !routes.iter().any(|(r, _)| r == native) {
                    routes.push((native.into(), true));
                }
            }
        }
        if cfg!(target_os = "macos") && !routes.iter().any(|(r, _)| r == "chrome-tab") {
            routes.push(("chrome-tab".into(), true));
        }
        for server in s.browser_mcp_servers() {
            let route = format!("mcp:{}", server.name);
            if !routes.iter().any(|(r, _)| r == &route) {
                routes.push((route, true));
            }
        }
        let pinned = chat
            .and_then(|c| c.browser_override.as_ref().map(ToString::to_string))
            .or_else(|| if chat.is_none() { st.assistant.new_browser_route.clone() } else { None });
        let selected = pinned.or_else(|| s.prefs.ai.chat_browser_endpoint(alternate).map(|r| r.to_string())).unwrap_or_default();
        let label = |route: &str| match route.strip_prefix("mcp:") {
            Some(name) => tf!("MCP tools · {name}", name = name),
            None if route == "chrome-tab" => tl!("Chrome tab").to_string(),
            None if route == "cef" => "CEF".to_string(),
            None => route.to_owned(),
        };
        ui.horizontal(|ui| {
            ui.label(tl!("Browser for this chat"));
            let route_label = |route: &str, follows_default: bool| {
                if follows_default { format!("{} · {}", tl!("Default browser"), label(route)) } else { label(route) }
            };
            let title = route_label(&selected, !alternate);
            let picker = egui::ComboBox::from_id_salt("assistant-browser-picker").selected_text(&title).show_choices(ui, |ui| {
                for (route, override_default) in &routes {
                    let chosen = route == &selected && *override_default == alternate;
                    if ui.selectable_label(chosen, route_label(route, !override_default)).clicked() && !chosen {
                        if let Some(chat) = chat {
                            let params = if *override_default {
                                json!({"chat":chat.id,"browserRoute":route})
                            } else {
                                json!({"chat":chat.id,"alternate":false})
                            };
                            acts.push(Action::Run("assistant.browser", params));
                        } else {
                            st.assistant.new_chat_alternate_browser = *override_default;
                            st.assistant.new_browser_route = override_default.then(|| route.clone());
                        }
                    }
                }
            });
            // Named by its label, its choice its value, as the other drop-downs are.
            let response = picker.response.accessible_name(tl!("Browser for this chat"));
            ui.ctx().accesskit_node_builder(response.id, |node| node.set_value(title.clone()));
        });
        if selected == "chrome-tab"
            && let Some(chat) = chat
        {
            match s.chrome_tab(&chat.id) {
                Some(origin) => {
                    if let Some(origin) = origin {
                        ui.label(origin);
                    } else {
                        ui.spinner();
                    }
                    if ui.button(tl!("Disconnect tab")).clicked() {
                        acts.push(Action::DisconnectChromeTab(chat.id.clone()));
                    }
                }
                None => {
                    let code = &mut st.assistant.chrome_code;
                    ui.label(tl!("Pairing code from the MailCraft extension"));
                    let edit = ui.add(widgets::line_edit(code).password(true).char_limit(65));
                    ui.ctx().accesskit_node_builder(edit.id, |n| n.set_label(tl!("Pairing code from the MailCraft extension")));
                    if ui.add_enabled(!code.is_empty(), egui::Button::new(tl!("Connect"))).clicked() {
                        acts.push(Action::ConnectChromeTab(chat.id.clone(), mailcraft_engine::model::job::Secret(std::mem::take(code))));
                    }
                }
            }
        }
        if let Some(name) = selected.strip_prefix("mcp:")
            && let Some(error) = s.browser_mcp_error(name)
        {
            ui.label(error);
        }
    }
    if let Err(e) = asked {
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, t.warn);
            ui.label(RichText::new(e.to_string()).small().color(t.dim));
        });
    }
}

/// The models to pick from: the one chat work goes to (""), then each set up. The one picked.
fn pick_model(s: &Session, ui: &mut Ui, named: &Option<String>) -> Option<String> {
    let mut picked = None;
    if ui.selectable_label(named.is_none(), tl!("Default model")).clicked() {
        picked = Some(String::new());
    }
    for p in &s.prefs.ai.profiles {
        let label = format!("{} · {}", p.name, where_it_is(p));
        if ui.selectable_label(named.as_deref() == Some(p.id.as_str()), label).clicked() {
            picked = Some(p.id.clone());
        }
    }
    picked
}

/// Where a model runs: on this computer or its network, or the cloud provider's server.
pub(crate) fn where_it_is(p: &AiProfile) -> String {
    let server = mailcraft_engine::ai_server(&p.endpoint.url);
    if p.local() { tf!("{model} at {server}", model = p.endpoint.model, server = server) } else { tf!("Cloud: {server}", server = server) }
}
