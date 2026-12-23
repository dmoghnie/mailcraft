//! The model a chat asks and the browser it uses, each a chip of the box picked from those set
//! up, and what they need said above the chat: why no model may be asked, Chrome asking to
//! connect (or the connection, or another chat's to move here), a skill that can't use the
//! browser.

use super::*;

/// The model the chat asks, as a chip of the box, picked from those set up.
pub(super) fn model_chip(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    let mut new = Chat::default();
    new.profile.clone_from(&st.assistant.profile);
    let asked = s.assistant_model(chat.unwrap_or(&new));
    let named = chat.map_or(&new.profile, |c| &c.profile).clone();
    let current = asked
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|_| named.as_deref().and_then(|id| s.prefs.ai.profile(id)).map_or_else(|| tl!("No model").to_string(), |p| p.name.clone()));
    let picked = egui::ComboBox::from_id_salt("assistant-model").selected_text(current).show_choices(ui, |ui| pick_model(s, ui, &named));
    widgets::named(ui, &picked.response, tl!("Model"), true, None);
    if let Some(Some(id)) = picked.inner {
        match chat {
            Some(c) => acts.push(Action::Run("assistant.model", json!({"chat": c.id, "profile": id}))),
            None => st.assistant.profile = Some(id).filter(|id| !id.is_empty()),
        }
    }
}

/// Whether the chat uses memory, as a switch of the box, while memory is on at all: on, its
/// model is told what's pinned, may recall the rest and may remember; off, it's told none of
/// it and has none of its tools, in this chat alone (a new chat: as it begins). Not changed
/// while the chat answers, nor in a helper's chat, which goes by its parent's.
pub(super) fn memory_switch(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    if s.prefs.ai.memory_off || chat.is_some_and(|c| c.helper.is_some()) {
        return;
    }
    let mut used = !chat.map_or(st.assistant.new_chat_memory_out, |c| c.memory_out);
    let free = !chat.is_some_and(|c| s.assistant_busy(&c.id));
    let about = tl!(
        "On: this chat's model is given what MailCraft's AI remembers and may add to it. Off: it reads none of it and writes none, in this chat alone"
    );
    let switch = ui.add_enabled(free, egui::Checkbox::new(&mut used, tl!("Memory")));
    let switch = switch.on_hover_text(about).on_disabled_hover_text(tl!("Memory is switched for a chat once it has answered"));
    if switch.changed() {
        match chat {
            Some(c) => acts.push(Action::Run("memory.leaveOut", json!({"chat": c.id, "out": !used}))),
            None => st.assistant.new_chat_memory_out = !used,
        }
    }
}

/// The browsers a chat may use: the default, then the others, each with whether it's picked
/// over the default.
fn routes(s: &Session) -> Vec<(String, bool)> {
    let mut routes = vec![(s.prefs.ai.browser_endpoint().to_string(), false)];
    if let Some(other) = s.prefs.ai.alternate_browser() {
        routes.push((other.to_string(), true));
    }
    if routes.first().is_some_and(|(r, _)| r.starts_with("mcp:")) {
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
    routes
}

/// The browser chat `chat` uses (none: a new one, as picked for it), while scripts may browse.
pub(super) fn chat_route(s: &Session, a: &AssistantUi, chat: Option<&Chat>) -> Option<String> {
    if !s.prefs.ai.script_browser_on {
        return None;
    }
    let alternate = chat.map_or(a.new_chat_alternate_browser, |c| c.alternate_browser);
    let pinned = chat
        .and_then(|c| c.browser_override.as_ref().map(ToString::to_string))
        .or_else(|| if chat.is_none() { a.new_browser_route.clone() } else { None });
    Some(pinned.or_else(|| s.prefs.ai.chat_browser_endpoint(alternate).map(|r| r.to_string())).unwrap_or_default())
}

/// A browser as the window names it.
pub(super) fn route_label(route: &str) -> String {
    match route.strip_prefix("mcp:") {
        Some(name) => tf!("MCP tools · {name}", name = name),
        None if route == "chrome-tab" => tl!("Chrome").to_string(),
        None if route == "cef" => "CEF".to_string(),
        None => route.to_owned(),
    }
}

/// The browser the chat uses, as a chip of the box, while scripts may browse: picked from those
/// set up, named for a screen reader by what it's for, its choice its value.
pub(super) fn browser_chip(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    let Some(selected) = chat_route(s, &st.assistant, chat) else { return };
    let alternate = chat.map_or(st.assistant.new_chat_alternate_browser, |c| c.alternate_browser);
    let routes = routes(s);
    let shown = |route: &str, follows_default: bool| {
        if follows_default { format!("{} · {}", tl!("Default browser"), route_label(route)) } else { route_label(route) }
    };
    let title = shown(&selected, !alternate);
    let t = st.tokens;
    let picker = egui::ComboBox::from_id_salt("assistant-browser-picker").selected_text(&title).show_choices(ui, |ui| {
        // Opening the list checks whether each local browser is ready, said under its choices.
        super::browser_ready::check_when_due(s, ui, egui::Id::unique("assistant-browser-readiness"), acts);
        let mut said = Vec::new();
        for (route, _) in &routes {
            if let Some(line) = route.parse().ok().and_then(|target| super::browser_ready::said(s, &target))
                && !said.contains(&line)
            {
                said.push(line);
            }
        }
        for (route, override_default) in &routes {
            let chosen = route == &selected && *override_default == alternate;
            if ui.selectable_label(chosen, shown(route, !override_default)).clicked() && !chosen {
                if let Some(chat) = chat {
                    let params =
                        if *override_default { json!({"chat":chat.id,"browserRoute":route}) } else { json!({"chat":chat.id,"alternate":false}) };
                    acts.push(Action::Run("assistant.browser", params));
                } else {
                    st.assistant.new_chat_alternate_browser = *override_default;
                    st.assistant.new_browser_route = override_default.then(|| route.clone());
                }
            }
        }
        // Chrome asks to connect while this chat uses another browser: chosen, the chat asks.
        if s.chrome_asking().is_some() && selected != "chrome-tab" {
            ui.separator();
            ui.label(RichText::new(tl!("Chrome wants to connect: choose Chrome to allow it in this chat.")).small().color(t.dim));
        }
        if !said.is_empty() {
            ui.separator();
            for (text, trouble) in &said {
                super::browser_ready::line(&t, ui, text, *trouble);
            }
        }
    });
    let response = picker.response.accessible_name(tl!("Browser for this chat")).on_hover_text(tl!("Browser for this chat"));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_value(title.clone()));
}

/// What the chat's model and browser need said above it: a skill that can't use the browser;
/// Chrome's connection, or how to make one; an MCP browser's trouble; why no model may be asked.
pub(super) fn notices(s: &Session, st: &mut UiState, ui: &mut Ui, chat: Option<&Chat>, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let selected = chat_route(s, &st.assistant, chat).unwrap_or_default();
    // An MCP server's tools that only read are still the chat's under such a skill.
    let reads_only = chat
        .and_then(|c| c.skill.as_deref())
        .and_then(|name| s.skills().iter().find(|k| k.name == name && !k.off))
        .is_some_and(|k| k.tools == mailcraft_engine::SkillTools::Reads);
    if reads_only && !selected.is_empty() && !selected.starts_with("mcp:") {
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, t.warn);
            ui.label(RichText::new(tl!("This chat's skill only reads, so it can't use the browser.")).small().color(t.dim));
        });
    }
    if selected == "chrome-tab"
        && let Some(chat) = chat
    {
        chrome(s, st, ui, chat, acts);
    }
    if let Some(name) = selected.strip_prefix("mcp:")
        && let Some(error) = s.browser_mcp_error(name)
    {
        // What's wrong, and where it's put right: the servers' card in AI settings.
        ui.horizontal_wrapped(|ui| {
            ui.label(error);
            if ui.link(tl!("Open MCP servers")).clicked() {
                acts.push(Action::McpServers);
            }
        });
    }
    // A local browser the last check found not ready, with what fixes it.
    if let Some((text, true)) = selected.parse().ok().and_then(|target| super::browser_ready::said(s, &target)) {
        super::browser_ready::line(&t, ui, &text, true);
    }
    let mut new = Chat::default();
    new.profile.clone_from(&st.assistant.profile);
    if let Err(e) = s.assistant_model(chat.unwrap_or(&new)) {
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, t.warn);
            ui.label(RichText::new(e.to_string()).small().color(t.dim));
        });
    }
}

/// Chrome, this chat's browser: the connection it holds (the sites approved in it, Disconnect);
/// another chat's, to move here once the person says so (Use Chrome here); Chrome asking to
/// connect, to allow here or deny; else how to connect it.
fn chrome(s: &Session, st: &mut UiState, ui: &mut Ui, chat: &Chat, acts: &mut Vec<Action>) {
    let t = st.tokens;
    if let Some(share) = s.chrome_share(&chat.id) {
        st.assistant.chrome_move = None;
        ui.horizontal_wrapped(|ui| {
            if share.connected {
                ui.label(tl!("Chrome is connected to this chat."));
                if !share.sites.is_empty() {
                    ui.label(RichText::new(tf!("Sites approved in this chat: {sites}", sites = share.sites.join(", "))).small().color(t.dim));
                }
            } else {
                crate::progress::busy(ui, t.dim);
            }
            if ui.button(tl!("Disconnect Chrome")).clicked() {
                acts.push(Action::DisconnectChromeTab(chat.id.clone()));
            }
        });
        return;
    }
    if let Some((holder, title)) = s.chrome_elsewhere(&chat.id) {
        let asking = st.assistant.chrome_move.as_deref() == Some(holder.as_str());
        ui.horizontal_wrapped(|ui| {
            if asking {
                ui.label(tf!("Move Chrome from “{chat}” to this chat? The sites approved there aren't kept.", chat = title));
                if ui.button(tl!("Move")).clicked() {
                    acts.push(Action::Run("assistant.moveChrome", json!({"chat": chat.id, "from": holder})));
                    st.assistant.chrome_move = None;
                }
                if ui.button(tl!("Cancel")).clicked() {
                    st.assistant.chrome_move = None;
                }
            } else {
                ui.label(tf!("Chrome is in use in “{chat}”.", chat = title));
                if ui.button(tl!("Use Chrome here")).clicked() {
                    st.assistant.chrome_move = Some(holder.clone());
                }
            }
        });
    }
    if s.chrome_asking().is_some() && s.chrome_may_allow(&chat.id) {
        chrome_asks(ui, &chat.id, acts);
        return;
    }
    ui.label(RichText::new(tl!("To use Chrome here, choose Connect in the MailCraft extension in Chrome.")).small().color(t.dim));
}

/// Chrome's request to connect, for the person to allow in this chat or deny.
fn chrome_asks(ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(tl!("Chrome wants to connect. Use it in this chat?"));
        if ui.button(tl!("Allow")).clicked() {
            acts.push(Action::AnswerChrome(Some(chat.to_owned())));
        }
        if ui.button(tl!("Deny")).clicked() {
            acts.push(Action::AnswerChrome(None));
        }
    });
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
