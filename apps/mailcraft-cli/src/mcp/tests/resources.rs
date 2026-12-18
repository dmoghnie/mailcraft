//! Design G, section 3: structured results with their output schemas, resources and prompts,
//! through the MCP server on the sample mailbox with no MailCraft open.

use super::super::resources as uris;
use super::*;

/// Ask `server` one request; its reply.
fn asked(server: &mut Server<MailTools>, method: &str, params: Value) -> Value {
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
    serde_json::from_str(&server.handle_line(&line).unwrap_or_default()).unwrap_or(Value::Null)
}

/// A message's key with a file, and the index of its picture.
fn picture_message(server: &mut Server<MailTools>) -> (String, Value) {
    let found = server.tools().run("search_mail", &json!({"query": "subject:storyboard"})).unwrap();
    let with_files = found["messages"].as_array().unwrap().iter().find(|m| m["attachments"] == true);
    let key = with_files.and_then(|m| m["key"].as_str()).unwrap_or_else(|| panic!("{found}")).to_string();
    let message = server.tools().run("read_message", &json!({"key": key})).unwrap();
    let files = message["attachments"].as_array().unwrap();
    let index = files.iter().find(|a| a["name"] == "colour-key.png").unwrap_or_else(|| panic!("{message}"))["index"].clone();
    (key, index)
}

/// `structuredContent` checked against the tool's `outputSchema` at the top level: every key it
/// must have, no key it doesn't list, each of the type and among the values it says.
fn conforms(listed: &[Value], name: &str, result: &Value) -> Result<(), String> {
    let def = listed.iter().find(|t| t["name"] == name).ok_or("not listed")?;
    let as_input = json!([{"name": name, "inputSchema": def["outputSchema"]}]);
    craft_mcp_server::check_arguments(as_input.as_array().unwrap(), name, &result["structuredContent"])
}

#[test]
fn every_reading_tool_answers_structured_content_its_output_schema_describes() {
    let (root, files) = sample("structured");
    settings(&root, json!({"agents": true}));
    let mut server = Server::new(INFO, MailTools::new(root.clone(), files));
    let listed = asked(&mut server, "tools/list", json!({}))["result"]["tools"].as_array().unwrap().clone();
    let (key, index) = picture_message(&mut server);
    let calls = [
        ("list_accounts", json!({})),
        ("list_messages", json!({"limit": 2})),
        ("search_mail", json!({"query": "ambience"})),
        ("read_message", json!({"key": key})),
        ("list_events", json!({})),
        ("list_tasks", json!({})),
        ("find_people", json!({"query": "zo"})),
        ("everything_with", json!({"email": "zoe@studio.example"})),
        ("open_loops", json!({"state": "all"})),
        ("read_thread", json!({"key": key})),
        ("read_attachment", json!({"key": key, "index": index})),
    ];
    for t in AGENT_TOOLS {
        assert!(calls.iter().any(|(name, _)| *name == t.name), "{} is checked here", t.name);
        let def = listed.iter().find(|d| d["name"] == t.name).unwrap();
        assert_eq!(def["outputSchema"]["type"], "object", "{}", t.name);
    }
    for (name, args) in calls {
        let reply = asked(&mut server, "tools/call", json!({"name": name, "arguments": args}));
        let result = &reply["result"];
        assert_ne!(result["isError"], true, "{name}: {result}");
        assert!(result["structuredContent"].is_object(), "{name}: {result}");
        conforms(&listed, name, result).unwrap_or_else(|e| panic!("{name}: {e}\n{result}"));
        // The text says the same as the structured content.
        let text = result["content"].as_array().unwrap().iter().find(|c| c["type"] == "text").unwrap();
        let said: Value = serde_json::from_str(text["text"].as_str().unwrap()).unwrap();
        assert_eq!(said, result["structuredContent"], "{name}");
    }
    // The window's tools answer text alone, and list no output schema.
    for name in ["execute_command", "inspect", "screenshot", "propose_command"] {
        let def = listed.iter().find(|d| d["name"] == name).unwrap();
        assert!(def.get("outputSchema").is_none(), "{name}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn resources_are_read_as_their_tools_read() {
    let (root, files) = sample("resources");
    settings(&root, json!({"agents": true}));
    let mut server = Server::new(INFO, MailTools::new(root.clone(), files));
    let init =
        asked(&mut server, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}));
    assert!(init["result"]["capabilities"]["resources"].is_object(), "{init}");
    assert!(init["result"]["capabilities"]["prompts"].is_object(), "{init}");
    let fixed = asked(&mut server, "resources/list", json!({}));
    let uris: Vec<&str> = fixed["result"]["resources"].as_array().unwrap().iter().filter_map(|r| r["uri"].as_str()).collect();
    assert_eq!(uris, ["mailcraft://accounts", "mailcraft://mail/arrivals"]);
    let templates = asked(&mut server, "resources/templates/list", json!({}));
    assert_eq!(templates["result"]["resourceTemplates"].as_array().unwrap().len(), 4, "{templates}");

    let read = |server: &mut Server<MailTools>, uri: &str| asked(server, "resources/read", json!({"uri": uri}));
    let text_of = |reply: &Value| -> Value { serde_json::from_str(reply["result"]["contents"][0]["text"].as_str().unwrap_or("null")).unwrap() };
    let accounts = read(&mut server, "mailcraft://accounts");
    assert_eq!(text_of(&accounts), server.tools().run("list_accounts", &json!({})).unwrap());

    let (key, index) = picture_message(&mut server);
    let message = read(&mut server, &format!("mailcraft://message/{}", uris::encoded(&key)));
    assert_eq!(message["result"]["contents"][0]["uri"], format!("mailcraft://message/{}", uris::encoded(&key)));
    assert_eq!(text_of(&message), server.tools().run("read_message", &json!({"key": key})).unwrap());
    let thread = read(&mut server, &format!("mailcraft://thread/{}", uris::encoded(&key)));
    assert_eq!(text_of(&thread)["key"], json!(key), "{thread}");
    // A picture as itself: its bytes, of its type.
    let picture = read(&mut server, &format!("mailcraft://attachment/{}/{index}", uris::encoded(&key)));
    let contents = &picture["result"]["contents"][0];
    assert_eq!(contents["mimeType"], "image/png", "{picture}");
    let bytes = mailcraft_engine::mime::decode_base64(contents["blob"].as_str().unwrap()).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"), "the picture's own bytes");
    // MailCraft closed: no proposal is kept, and none is started to read one.
    assert_eq!(text_of(&read(&mut server, "mailcraft://proposal/p1-1"))["state"], "gone");
    // MailCraft closed, new mail is told of only by `since`.
    assert_eq!(text_of(&read(&mut server, "mailcraft://mail/arrivals"))["live"], false);

    // An account kept from agents: read as the tool reads it, refused the same way.
    settings(&root, json!({"agents": true, "agentsHidden": ["sample"]}));
    let refused = server.tools().run("read_message", &json!({"key": key})).unwrap_err();
    let kept = read(&mut server, &format!("mailcraft://message/{}", uris::encoded(&key)));
    assert_eq!(kept["error"]["message"], json!(refused), "{kept}");
    assert!(kept.get("result").is_none(), "{kept}");
    let thread = read(&mut server, &format!("mailcraft://thread/{}", uris::encoded(&key)));
    assert!(thread.get("error").is_some(), "{thread}");
    assert_eq!(text_of(&read(&mut server, "mailcraft://accounts")), json!({"accounts": []}));

    // A URI that isn't one of these names nothing, and nothing is read.
    for uri in ["mailcraft://message/%zz", "mailcraft://message/a%00b", "file:///etc/passwd", "mailcraft://attachment/k/x"] {
        let reply = read(&mut server, uri);
        assert_eq!(reply["error"]["code"], -32002, "{uri}: {reply}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prompts_carry_instructions_and_links_never_mail() {
    let (root, files) = sample("prompts");
    settings(&root, json!({"agents": true}));
    let mut server = Server::new(INFO, MailTools::new(root.clone(), files));
    let listed = asked(&mut server, "prompts/list", json!({}));
    let names: Vec<&str> = listed["result"]["prompts"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(names, ["triage_new_mail", "reply_to", "catch_up_with", "summarise_thread"]);
    let (key, _) = picture_message(&mut server);
    let subject = server.tools().run("read_message", &json!({"key": key})).unwrap()["subject"].as_str().unwrap().to_string();
    for (name, args) in [
        ("triage_new_mail", json!({})),
        ("reply_to", json!({"key": key})),
        ("catch_up_with", json!({"email": "zoe@studio.example"})),
        ("summarise_thread", json!({"key": key})),
    ] {
        let got = asked(&mut server, "prompts/get", json!({"name": name, "arguments": args}));
        let messages = got["result"]["messages"].as_array().unwrap_or_else(|| panic!("{name}: {got}"));
        let whole = got.to_string();
        assert!(!whole.contains(&subject), "{name} holds no mail: {whole}");
        for m in messages {
            let kind = m["content"]["type"].as_str().unwrap();
            assert!(kind == "text" || kind == "resource_link", "{name}: {m}");
            if let Some(uri) = m["content"]["uri"].as_str() {
                let read = asked(&mut server, "resources/read", json!({"uri": uri}));
                assert!(read.get("result").is_some(), "{name}'s link {uri} is read: {read}");
            }
        }
    }
    let got = asked(&mut server, "prompts/get", json!({"name": "reply_to", "arguments": {"key": key}}));
    let links: Vec<&str> = got["result"]["messages"].as_array().unwrap().iter().filter_map(|m| m["content"]["uri"].as_str()).collect();
    assert_eq!(links, [format!("mailcraft://message/{}", uris::encoded(&key)), format!("mailcraft://thread/{}", uris::encoded(&key))]);
    // Arguments missing, or junk: refused.
    for (name, args) in [
        ("reply_to", json!({})),
        ("reply_to", json!({"key": "x".repeat(uris::KEY_MOST + 1)})),
        ("reply_to", json!({"key": "a\u{0}b"})),
        ("catch_up_with", json!({"email": "not an address"})),
        ("summarise_thread", json!({"key": 5})),
    ] {
        let got = asked(&mut server, "prompts/get", json!({"name": name, "arguments": args}));
        assert!(got.get("error").is_some(), "{name} {args}: {got}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
