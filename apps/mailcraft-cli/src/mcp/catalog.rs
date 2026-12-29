//! The tools `mailcraft-cli mcp` lists: the engine's reading tools, and the window's own.

use super::*;

/// Every tool, as `tools/list` gives them.
pub(super) fn list() -> Vec<Value> {
    let mut tools = mailcraft_engine::agents::agent_tool_list();
    // What each reading tool answers: its result carries the same as `structuredContent`.
    for tool in &mut tools {
        if let Some(t) = AGENT_TOOLS.iter().find(|t| tool["name"] == t.name) {
            tool["outputSchema"] = (t.output)();
        }
    }
    let read = |name: &str, title: &str, desc: &str, schema: Value| {
        json!({"name": name, "title": title, "description": desc, "inputSchema": schema,
               "annotations": {"title": title, "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}})
    };
    let none = json!({"type": "object", "properties": {}, "additionalProperties": false});
    tools.push(json!({
        "name": "execute_command",
        "title": "Run a MailCraft command",
        "description": "Run one of MailCraft's commands (list_commands has them, each with its params) in its open window: sending, replying, moving, flagging, answering an invitation, making an event or a task… The user is asked in MailCraft's window first, unless they always allow that command: the call waits for their answer.",
        "inputSchema": {"type": "object", "properties": {
            "command": {"type": "string", "description": "The command's id (`mail.flag`, `event.create`…)."},
            "params": {"type": "object", "description": "Its params, as list_commands describes them."}
        }, "required": ["command"], "additionalProperties": false},
        "annotations": {"title": "Run a MailCraft command", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true},
    }));
    tools.push(read(
        "list_commands",
        "MailCraft's commands",
        "Every command MailCraft has (those whose id, label or place has `search`): id, label, where it is in the window, its params, whether it can run now, and whether agents run it without the user being asked.",
        json!({"type": "object", "properties": {"search": {"type": "string", "description": "Words of the id, label or place."}}, "additionalProperties": false}),
    ));
    tools.push(read(
        "inspect",
        "What MailCraft shows",
        "What MailCraft's window shows now: Mail, Calendar, People, Tasks or Notes, the folder, the search, what's selected and open, the message being written, a dialog, and the commands waiting for the user.",
        none.clone(),
    ));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(json!({
        "name":"set_agent_conversation_member","title":"Change group membership",
        "description":"As the group creator, ask to grant or revoke another session's access. Adding a member grants access to the entire group transcript, including earlier messages.",
        "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "conversation":{"type":"integer","minimum":1},"member":{"type":"integer","minimum":1},"active":{"type":"boolean"}},
            "required":["session","credential","conversation","member","active"],"additionalProperties":false},
        "annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":true,"openWorldHint":false}
    }));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(json!({
        "name":"acknowledge_agent_message","title":"Mark agent messages as read",
        "description":"Ask to mark a conversation as read through this message for your session. Returns the stored cursor. Later reads without an explicit cursor resume after it.",
        "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "conversation":{"type":"integer","minimum":1},"message":{"type":"integer","minimum":1}},
            "required":["session","credential","conversation","message"],"additionalProperties":false},
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
    }));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(json!({
        "name":"send_agent_message","title":"Send an agent message",
        "description":"Ask to send a message to a conversation. Reuse the same requestId when retrying the same message. Set replyTo to reply to a message in that conversation.",
        "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "conversation":{"type":"integer","minimum":1},"body":{"type":"string","minLength":1,"maxLength":16384},
            "requestId":{"type":"string","minLength":1,"maxLength":128},"replyTo":{"type":"integer","minimum":1}},
            "required":["session","credential","conversation","requestId","body"],"additionalProperties":false},
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
    }));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(json!({
        "name":"create_agent_conversation","title":"Create an agent conversation",
        "description":"Ask to create a direct conversation with one recipient or a group with multiple recipients. The creator is included automatically.",
        "inputSchema":{"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "recipients":{"type":"array","minItems":1,"maxItems":31,"uniqueItems":true,"items":{"type":"integer","minimum":1}}},
            "required":["session","credential","recipients"],"additionalProperties":false},
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}
    }));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(json!({
        "name": "create_agent_session",
        "title": "Create an agent session",
        "description": "Ask MailCraft to create a private agent session. Keep the returned session ID and credential for later calls.",
        "inputSchema": {"type":"object","properties":{"agent":{"type":"string","maxLength":80,"description":"Agent display name"},"run":{"type":"string","maxLength":160,"description":"Run title"}},"additionalProperties":false},
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false}
    }));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(read("list_agent_conversations","Agent conversations","List the conversations your session belongs to, newest first. Pass the last conversation ID as before for another page.",
        json!({"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
        "before":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":50}},"required":["session","credential","limit"],"additionalProperties":false})));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(read("read_agent_messages","Agent messages","Read a conversation in message order. Omit after to resume from your acknowledgement, or pass zero to read from the start. Set waitMs to wait for a committed message when the page is empty.",
        json!({"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
        "conversation":{"type":"integer","minimum":1},"after":{"type":"integer","minimum":0},"waitMs":{"type":"integer","minimum":0,"maximum":3000},"limit":{"type":"integer","minimum":1,"maximum":8}},
        "required":["session","credential","conversation","limit"],"additionalProperties":false})));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(read(
        "list_agent_sessions", "Agent run directory",
        "Find runs for the credentials you hold. Search agent or run names or a session ID. Results are newest first; pass the last session ID as before for the next page. Use list_session_events with the matching credential to open a run.",
        json!({"type":"object","properties":{
            "credentials":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"string","minLength":36,"maxLength":36}},
            "search":{"type":"string","maxLength":160},"before":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":50}
        },"required":["credentials","limit"],"additionalProperties":false}),
    ));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(read(
        "list_session_events",
        "Agent session events",
        "Read committed events for one agent session. Start with after=0, then pass the last event ID to get the next page.",
        json!({"type": "object", "properties": {
            "session": {"type": "integer", "minimum": 1}, "credential": {"type": "string", "minLength": 36, "maxLength": 36},
            "after": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1, "maximum": 255}
        }, "required": ["session", "credential", "after", "limit"], "additionalProperties": false}),
    ));
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    for (name, changes) in [("read_agent_scratch", false), ("write_agent_scratch", true)] {
        let mut schema = json!({"type":"object","properties":{"session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},"key":{"type":"string","minLength":1,"maxLength":128}},"required":["session","credential","key"],"additionalProperties":false});
        if changes {
            schema["properties"]["value"] = json!({"type":["string","null"],"maxLength":65536});
            schema["required"] = json!(["session", "credential", "key", "value"]);
        }
        let detail = if changes {
            "Ask to replace a scratch value in your own run. Pass null to delete it. Run and agent quotas apply."
        } else {
            "Read a working value in your own run."
        };
        tools.push(json!({"name":name,"description":detail,"inputSchema":schema,"annotations":{"readOnlyHint":!changes,"destructiveHint":changes,"idempotentHint":true,"openWorldHint":false}}));
    }
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.push(read(
        "search_session_memory",
        "Search agent memory",
        "Find the closest memories in your session using a vector from the same embedding model.",
        json!({"type":"object","properties":{
            "session":{"type":"integer","minimum":1},"credential":{"type":"string","minLength":36,"maxLength":36},
            "model":{"type":"string","minLength":1,"maxLength":256},
            "embedding":{"type":"array","minItems":1,"maxItems":16000,"items":{"type":"number"}},
            "limit":{"type":"integer","minimum":1,"maximum":8}
        },"required":["session","credential","model","embedding","limit"],"additionalProperties":false}),
    ));
    if STORE {
        tools.extend(channels::list());
        tools.extend(tasks::list());
    }
    if TABLES {
        tools.extend(tables::list());
    }
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.extend(scripts::list());
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.extend(deals::list());
    #[cfg(any(target_os = "linux", target_os = "macos", all(windows, target_arch = "x86_64")))]
    tools.extend(sessions::list());
    tools.extend(super::proposals::list());
    tools.push(super::notify::tool());
    tools.push(read("screenshot", "Picture of MailCraft", "A picture of MailCraft's window as it is now (PNG).", none));
    // What any of them answers can hold words others wrote (a message open, its subject, its
    // picture; another agent's message, a task's notes, a script's draft): each says so (issue
    // #596), but the one that lists MailCraft's own commands. The reading tools say it already.
    let words = mailcraft_engine::agents::OTHERS_WORDS;
    for tool in tools.iter_mut().filter(|t| t["name"] != "list_commands") {
        let said = tool["description"].as_str().unwrap_or_default();
        if !said.contains(words) {
            let said = format!("{said} {words}");
            tool["description"] = json!(said);
        }
    }
    tools
}
