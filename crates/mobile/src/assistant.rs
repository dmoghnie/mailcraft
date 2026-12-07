//! The phone assistant uses the engine's chat, profile and kept-script commands.
use super::*;

pub(super) fn options(model: &Model, s: &Session) -> Value {
    let ai = &s.prefs.ai;
    let profiles: Vec<_> = ai.profiles.iter().map(|p| json!({"id":p.id, "name":p.name})).collect();
    let busy = model.chats.selected.as_deref().is_some_and(|id| s.ai.assistant.asking(id).is_some());
    let error = model.chats.selected.as_deref().and_then(|id| s.ai.assistant.chat(id)).and_then(|c| c.error.as_deref());
    let requests: Vec<_> = model
        .chats
        .selected
        .as_deref()
        .and_then(|id| s.ai.assistant.chat(id))
        .into_iter()
        .flat_map(|chat| &chat.runs)
        .filter(|run| storage_proposal(run))
        .map(|run| storage_approval(&run.call, &run.input))
        .collect();
    json!({"storeRequests":requests,"profiles":profiles, "scripts":model.chats.scripts, "busy":busy, "error":error,
        "agentStore":ai.mcp.iter().any(|m| m.name == "agent_storage" && m.on),
        "web":ai.script_web_enabled, "browser":ai.script_browser_on, "blocked":ai.script_blocked_hosts})
}

pub(super) fn setting(model: &mut Model, id: &str, params: Value) {
    if run(model, id, params).is_none() {
        return;
    }
    if let Some(s) = model.session.as_deref()
        && let Some(store) = &s.store
        && let Err(e) = store.save_doc("phone-ai.json", &s.prefs.ai)
    {
        model.problem = Some(format!("Couldn't save the AI settings: {e}"));
    }
}

pub(super) fn refresh_scripts(model: &mut Model) {
    if let Some(s) = model.session.as_deref_mut() {
        model.chats.scripts = s.assistant_scripts().iter().filter(|k| !k.off && !k.retired).map(|k| json!({"name":k.name,"about":k.about})).collect();
    }
}

pub(super) fn save_script(model: &mut Model, name: String, about: String, code: String) {
    // This form approves a new definition. An existing script must not be replaced by a naming mistake.
    if model.session.as_deref_mut().is_some_and(|s| s.assistant_scripts().iter().any(|k| k.name == name.trim())) {
        model.problem = Some("A saved script already has this name".into());
        return;
    }
    if run(model, "script.save", json!({"name":name,"about":about,"code":code})).is_some() {
        refresh_scripts(model);
    }
}

pub(super) fn send(model: &mut Model, text: String, profile: Option<String>) {
    if !matches!(model.place.screen, Screen::Chat | Screen::Chats) {
        return;
    }
    let mut params = json!({"text":text});
    if let Some(id) = &model.chats.selected {
        params["chat"] = json!(id);
    }
    if let Some(id) = profile.filter(|p| !p.is_empty()) {
        params["profile"] = json!(id);
    }
    if let Some(reply) = run(model, "assistant.send", params)
        && let Some(id) = reply["chat"].as_str()
    {
        model.chats.selected = Some(id.into());
        model.chats.turn_end = None;
        model.place.screen = Screen::Chat;
    }
}

pub(super) fn ask_script(model: &mut Model, name: String, params: Value, profile: Option<String>) {
    let enabled = model.session.as_deref_mut().is_some_and(|s| s.assistant_scripts().iter().any(|k| k.name == name && !k.off && !k.retired));
    if !enabled || !params.is_object() {
        model.problem = Some("Choose an enabled saved script and enter a JSON object for its parameters".into());
        return;
    }
    send(model, format!("Call the saved script {name} with these parameters and report its result.\n{params}"), profile);
}

#[cfg(any(target_os = "android", test))]
static ANDROID_STORE: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

/// Bind paths supplied by the Android framework before the first event is accepted.
#[cfg(any(target_os = "android", test))]
pub fn bind_android_agent_store(libraries: &str, private_dir: &str) -> bool {
    use std::path::{Component, Path};
    let checked = |base: &str, name: &str| {
        let path = Path::new(base);
        (path.is_absolute() && !path.components().any(|p| p == Component::ParentDir)).then(|| path.join(name).to_str().map(str::to_owned)).flatten()
    };
    let (Some(command), Some(root)) = (checked(libraries, "libmailcraft_agent_store.so"), checked(private_dir, "agent-store-pg17")) else {
        return false;
    };
    let paths = (command, root);
    ANDROID_STORE.get_or_init(|| paths.clone()) == &paths
}

#[cfg(any(target_os = "android", test))]
pub(super) fn android_store(model: &mut Model, on: bool) {
    use mailcraft_engine::model::McpTarget;
    let Some(s) = model.session.as_deref() else { return };
    let Some((command, root)) = ANDROID_STORE.get() else {
        model.problem = Some("The packaged agent helper is unavailable".into());
        return;
    };
    let existing = s.prefs.ai.mcp.iter().find(|server| server.name == "agent_storage");
    if existing.is_some_and(|server| {
        !matches!(&server.target, McpTarget::Program {command, args, ..}
        if args == std::slice::from_ref(root) && std::path::Path::new(command).file_name().and_then(|p|p.to_str()) == Some("libmailcraft_agent_store.so"))
    }) {
        model.problem = Some("An existing MCP server already uses the name agent_storage".into());
        return;
    }
    if !on {
        if let Some(id) = existing.map(|m| m.id.clone()) {
            setting(model, "mcpServer.turn", json!({"id":id,"on":false}));
        }
        return;
    }
    if existing.is_some_and(|m| {
        m.on && matches!(&m.target, McpTarget::Program{command:stored,args,..} if stored==command && args==std::slice::from_ref(root))
    }) {
        return;
    }
    let mut params = json!({"name":"agent_storage","command":command,"args":[root],"on":true});
    if let Some(server) = existing {
        params["id"] = json!(server.id);
    }
    setting(model, "mcpServer.save", params);
}

fn storage_approval(call: &str, input: &Value) -> Value {
    let args = &input["args"];
    let credential = args["credential"].as_str().filter(|v| !v.is_empty());
    let detail = ["session", "agent", "run", "name", "value", "model", "body", "recipients", "conversation", "request"]
        .iter()
        .filter_map(|key| {
            args.get(key).map(|value| {
                let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                let text = credential.map_or_else(|| text.clone(), |token| text.replace(token, "[redacted]"));
                format!("{key}: {text}")
            })
        })
        .collect::<Vec<_>>()
        .join("\n");
    // run.what may contain serialized arguments, including the bearer credential.
    json!({"call":call,"title":input["tool"],"detail":detail})
}

#[cfg(test)]
#[test]
fn storage_approval_hides_credentials_repeated_in_visible_values() {
    let secret = "SYNTHETIC_BEARER_CREDENTIAL";
    let input = json!({"tool":"write_scratch","args":{"credential":secret,"session":1,"value":{"nested":[secret]},"name":format!("fixture-{secret}"),"recipients":[secret]}});
    let card = storage_approval("fixture-call", &input);
    assert_eq!(card["title"], "write_scratch");
    assert!(!card.to_string().contains(secret));
    assert!(card["detail"].as_str().is_some_and(|s| s.contains("fixture-[redacted]") && s.contains("session: 1")));
}

fn storage_proposal(run: &mailcraft_engine::ToolRun) -> bool {
    run.state == mailcraft_engine::RunState::Proposed
        && run.input["server"] == "agent_storage"
        && matches!(run.input["tool"].as_str(), Some("start_session" | "remember" | "write_scratch" | "create_conversation" | "send_message"))
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(super) fn decide_store(model: &mut Model, call: &str, approve: bool) {
    let Some(id) = model.chats.selected.clone() else { return };
    let Some(chat) = model.session.as_ref().and_then(|s| s.ai.assistant.chat(&id)) else { return };
    if chat.runs.iter().any(|r| r.call == call && storage_proposal(r)) {
        run(model, "assistant.decide", json!({"chat":id,"call":call,"approve":approve}));
    }
}

#[cfg(test)]
#[test]
fn android_store_events_cannot_choose_paths() {
    use super::Action;
    assert!(serde_json::from_value::<Action>(json!({"type":"androidStore","on":true})).is_ok());
    for fields in [
        json!({"command":"/data/app/other/lib/arm64/libmailcraft_agent_store.so"}),
        json!({"root":"/data/local/tmp/other"}),
        json!({"command":"/tmp/tool","root":"/tmp/store"}),
    ] {
        let mut event = json!({"type":"androidStore","on":true});
        for (key, value) in fields.as_object().into_iter().flatten() {
            event[key] = value.clone();
        }
        assert!(serde_json::from_value::<Action>(event).is_err());
    }
}

#[cfg(target_os = "ios")]
pub(super) fn ios_store(model: &mut Model, on: bool) {
    use mailcraft_engine::model::McpTarget;
    let Some(s) = model.session.as_ref() else { return };
    let existing = s.prefs.ai.mcp.iter().find(|m| m.name == "agent_storage");
    if let Some(m) = existing {
        if !matches!(&m.target,McpTarget::Program{command,args,key_env:None} if command==super::IOS_STORE_COMMAND && args.is_empty()) {
            model.problem = Some("An existing MCP server already uses the name agent_storage".into());
            return;
        }
        if m.on != on {
            setting(model, "mcpServer.turn", json!({"id":m.id,"on":on}));
        }
    } else if on {
        setting(model, "mcpServer.save", json!({"name":"agent_storage","command":super::IOS_STORE_COMMAND,"on":true}));
    }
}
