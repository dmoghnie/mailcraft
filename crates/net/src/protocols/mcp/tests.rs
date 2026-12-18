//! MailCraft's MCP client against a server on the web of the tests' own, answering JSON and
//! events, and (where there's a shell) a program of the tests' own.

use super::*;
use crate::fakes::fake_mcp::{McpServer, SESSION};
use mailcraft_model::{McpAction, McpFieldKind, McpTurn};

fn web(url: &str) -> McpTarget {
    McpTarget::Web { url: url.into(), oauth: None }
}

/// Agreed, a server's tools are listed over their pages, one with a name the protocol doesn't
/// allow left out; a call gives the tool's structured answer, a tool that failed and a tool
/// there isn't are errors; the session, version and token go with each request after the first.
#[test]
fn a_web_servers_tools_are_listed_and_called() {
    for events in [false, true] {
        let server = McpServer::start(events);
        let mut c = McpConn::connect(&web(&server.url), Some("tok"), McpLets::default()).unwrap();
        let tools = c.tools().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["echo", "file_away"], "events: {events}");
        assert!(tools[0].read_only && !tools[1].read_only);
        assert_eq!((tools[1].title.as_str(), tools[0].about.as_str()), ("File away", "Gives back what it's given"));
        assert_eq!(c.call("echo", &json!({"text": "hi"})).unwrap(), json!({"echo": {"text": "hi"}}));
        let e = c.call("fail", &json!({})).unwrap_err().to_string();
        assert!(e.contains("it broke"), "{e}");
        assert!(c.call("none", &json!({})).unwrap_err().to_string().contains("no such tool"));
        let seen = server.seen();
        assert_eq!(seen[0].body["method"], "initialize");
        assert_eq!(seen[0].header("Mcp-Session-Id"), None);
        // After the server's ping, when it sent one first.
        assert!(seen.iter().skip(1).take(2).any(|s| s.body["method"] == "notifications/initialized"), "{seen:?}");
        let later = seen.last().unwrap();
        assert_eq!((later.header("Mcp-Session-Id"), later.header("MCP-Protocol-Version")), (Some(SESSION), Some("2025-06-18")));
        assert!(seen.iter().all(|s| s.header("Authorization") == Some("Bearer tok")));
        if events {
            // Its ping, answered with a request of MailCraft's own.
            assert!(seen.iter().any(|s| s.body["id"] == "srv-1" && s.body["result"] == json!({})), "{seen:?}");
        }
    }
}

/// A token goes over https only, or to this computer; plain http elsewhere isn't reached.
#[test]
fn a_web_server_elsewhere_is_reached_over_https_only() {
    let e = McpConn::connect(&web("http://mcp.example/mcp"), None, McpLets::default()).err().unwrap().to_string();
    assert!(e.contains("https"), "{e}");
}

/// What servers send is hostile: events and JSON read into messages, odd ones let go; a long
/// text cut; a tool's schema too large kept as any object.
#[test]
fn what_a_server_sends_is_read_with_care() {
    let events = "event: message\r\ndata: {\"id\": 1,\r\ndata: \"result\": {}}\r\n\r\ndata: not json\n\ndata: [1]\n\n";
    assert_eq!(from_events(events), [json!({"id": 1, "result": {}})]);
    assert_eq!(from_json("[{\"id\": 1}, 2]"), [json!({"id": 1})]);
    assert!(from_json("junk").is_empty());
    let long = "é".repeat(RESULT_MOST + 10);
    let text = text_of(&json!({"content": [{"type": "text", "text": long}, {"type": "image", "data": "x"}]}));
    assert_eq!(text.chars().count(), RESULT_MOST + 1);
    let big = json!({"name": "big", "inputSchema": {"type": "object", "description": "x".repeat(SCHEMA_MOST)}});
    assert_eq!(tool_of(&big).unwrap().schema, json!({"type": "object"}));
    assert!(tool_of(&json!({"name": "x".repeat(NAME_MOST + 1)})).is_none());
}

/// A program of the tests' own (a shell script), given its key in the variable named: agreed
/// over its input and output, a line not a message let go, its ping answered, its tools listed.
#[cfg(unix)]
#[test]
fn a_programs_tools_are_listed() {
    let script = r#"
read hello
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26","capabilities":{},"serverInfo":{"name":"sh","version":"1"}}}'
read initialized
read list
echo 'starting up'
echo '{"jsonrpc":"2.0","id":"p","method":"ping"}'
read pong
case "$pong" in *'"id":"p"'*'"result":{}'*) ;; *) exit 1 ;; esac
echo '{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}'
echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"look","description":"'"$MCP_TEST_KEY"'","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]}}'
read never
"#;
    let target = McpTarget::Program { command: "sh".into(), args: vec!["-c".into(), script.into()], key_env: Some("MCP_TEST_KEY".into()) };
    let mut c = McpConn::connect(&target, Some("k1"), McpLets::default()).unwrap();
    let tools = c.tools().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].about, "k1", "the key in its variable");
    assert!(tools[0].read_only && !c.tools_changed, "listed after it said they changed");
    let e = McpConn::connect(&McpTarget::Program { command: "/no/such/program".into(), args: Vec::new(), key_env: None }, None, McpLets::default())
        .err()
        .unwrap();
    assert!(e.to_string().contains("couldn't be started"), "{e}");
}

/// What MailCraft lets a server ask, from the person's settings: a server let nothing is told
/// of neither, and what it asks anyway is refused as a method MailCraft doesn't answer, never
/// handed on.
#[test]
fn a_server_is_told_only_what_it_may_ask() {
    let server = McpServer::start(false);
    let both = McpLets { sampling: true, ask_person: true };
    for (lets, told) in [(McpLets::default(), json!({})), (both, json!({"sampling": {}, "elicitation": {}}))] {
        McpConn::connect(&web(&server.url), None, lets).unwrap();
        let hello = server.seen().into_iter().rfind(|s| s.body["method"] == "initialize").unwrap();
        assert_eq!(hello.body["params"]["capabilities"], told);
    }
    let mut c = McpConn::connect(&web(&server.url), None, McpLets::default()).unwrap();
    let mut asked = 0;
    let mut ask = |_: McpAsk| {
        asked += 1;
        McpAnswer::Sampled { text: "never".into(), model: "m".into() }
    };
    let sample = json!({"method": "sampling/createMessage", "params": {"messages": [{"role": "user", "content": {"type": "text", "text": "hi"}}], "maxTokens": 10}});
    let r = c.call_asking("ask", &sample, Some(&mut ask)).unwrap();
    assert_eq!(r["reply"]["error"]["code"], -32601, "{r}");
    assert_eq!(asked, 0);
}

/// A server let ask has its question (checked, capped) handed to the asker as a tool runs, and
/// the asker's answer goes back as MCP says: a model's words, a refusal as an error, a form
/// sent, declined or put aside; outside a call, nothing is asked.
#[test]
fn what_a_server_asks_goes_to_the_asker_and_its_answer_back() {
    let server = McpServer::start(true);
    let lets = McpLets { sampling: true, ask_person: true };
    let mut c = McpConn::connect(&web(&server.url), None, lets).unwrap();
    let sample = json!({"method": "sampling/createMessage", "params": {
        "systemPrompt": "Be brief",
        "messages": [{"role": "user", "content": {"type": "text", "text": "Sum up"}}, {"role": "assistant", "content": [{"type": "text", "text": "Of what?"}]}],
        "maxTokens": 90000}});
    let mut questions = Vec::new();
    let mut answers =
        vec![McpAnswer::Refused { why: "not for this account".into() }, McpAnswer::Sampled { text: "Short".into(), model: "small".into() }];
    let mut ask = |q: McpAsk| {
        questions.push(q);
        answers.pop().unwrap()
    };
    let r = c.call_asking("ask", &sample, Some(&mut ask)).unwrap();
    assert_eq!(
        r["reply"]["result"],
        json!({"role": "assistant", "content": {"type": "text", "text": "Short"}, "model": "small", "stopReason": "endTurn"})
    );
    let r = c.call_asking("ask", &sample, Some(&mut ask)).unwrap();
    assert_eq!(r["reply"]["error"], json!({"code": -1, "message": "not for this account"}));
    let turns = vec![McpTurn { assistant: false, text: "Sum up".into() }, McpTurn { assistant: true, text: "Of what?".into() }];
    assert_eq!(
        questions[0],
        McpAsk::Sample { system: "Be brief".into(), turns, max_tokens: asks::SAMPLE_TOKENS_MOST },
        "a longer answer asked shorter"
    );
    let form = json!({"method": "elicitation/create", "params": {"message": "Which project?", "requestedSchema": {"type": "object",
        "properties": {"project": {"type": "string", "enum": ["a", "b"], "enumNames": ["Alpha", "Beta"]}, "hours": {"type": "integer", "minimum": 0}},
        "required": ["project"]}}});
    let mut replies = vec![
        McpAnswer::Elicited { action: McpAction::Decline, content: json!({"project": "a"}) },
        McpAnswer::Elicited { action: McpAction::Accept, content: json!({"project": "b"}) },
    ];
    let mut fields = Vec::new();
    let mut ask = |q: McpAsk| {
        if let McpAsk::Elicit { fields: f, .. } = q {
            fields = f;
        }
        replies.pop().unwrap()
    };
    let r = c.call_asking("ask", &form, Some(&mut ask)).unwrap();
    assert_eq!(r["reply"]["result"], json!({"action": "accept", "content": {"project": "b"}}));
    let r = c.call_asking("ask", &form, Some(&mut ask)).unwrap();
    assert_eq!(r["reply"]["result"], json!({"action": "decline"}), "what a declined form held isn't sent");
    let kinds: Vec<(&str, bool, &McpFieldKind)> = fields.iter().map(|f| (f.name.as_str(), f.required, &f.kind)).collect();
    let choice = McpFieldKind::Choice { options: vec!["a".into(), "b".into()], names: vec!["Alpha".into(), "Beta".into()] };
    let number = McpFieldKind::Number { integer: true, min: Some(0.into()), max: None };
    assert_eq!(kinds, [("hours", false, &number), ("project", true, &choice)]);
    let r = c.call("ask", &sample).unwrap();
    assert_eq!(r["reply"]["error"]["code"], -1, "no one asks outside a call that hands questions on: {r}");
}

/// What a server asks is hostile: too many or too long turns, what isn't text, a form that
/// would open an address, too many fields, a field MailCraft can't show, a long message, are
/// refused; choices offered by `oneOf` are read as `enum`'s are.
#[test]
fn what_a_server_asks_is_checked_and_capped() {
    let text = |t: &str| json!({"role": "user", "content": {"type": "text", "text": t}});
    let sample = |messages: Vec<Value>| json!({"messages": messages, "maxTokens": 100});
    let refused = |method: &str, p: Value| asks::question(method, Some(&p)).is_some_and(|q| q.is_err());
    let s = "sampling/createMessage";
    assert!(!refused(s, sample(vec![text("hi")])));
    assert!(refused(s, sample(vec![text("hi"); asks::TURNS_MOST + 1])));
    assert!(refused(s, sample(vec![text(&"x".repeat(asks::SAMPLE_TEXT_MOST + 1))])));
    assert!(refused(s, sample(vec![json!({"role": "user", "content": {"type": "image", "data": "AAAA", "mimeType": "image/png"}})])));
    assert!(refused(s, sample(vec![json!({"role": "system", "content": {"type": "text", "text": "hi"}})])));
    assert!(refused(s, json!({"messages": [text("hi")]})), "no maxTokens");
    assert!(refused(s, json!("junk")));
    let e = "elicitation/create";
    let form = |properties: Value| json!({"message": "Fill in", "requestedSchema": {"type": "object", "properties": properties}});
    assert!(!refused(e, form(json!({"name": {"type": "string", "format": "email", "maxLength": 99999}}))));
    assert!(refused(e, json!({"mode": "url", "message": "Sign in", "url": "https://elsewhere.example"})));
    let many: serde_json::Map<String, Value> = (0..=asks::FIELDS_MOST).map(|i| (format!("f{i}"), json!({"type": "boolean"}))).collect();
    assert!(refused(e, form(Value::Object(many))));
    assert!(refused(e, form(json!({"nested": {"type": "object"}}))));
    assert!(refused(e, form(json!({"many": {"type": "array", "items": {"type": "string"}}}))));
    assert!(refused(e, json!({"message": "x".repeat(asks::MESSAGE_MOST + 1), "requestedSchema": {"type": "object"}})));
    let one_of = form(json!({"size": {"type": "string", "oneOf": [{"const": "s", "title": "Small"}, {"const": "l"}]}}));
    let Some(Ok(McpAsk::Elicit { fields, .. })) = asks::question(e, Some(&one_of)) else { panic!("read") };
    assert_eq!(fields[0].kind, McpFieldKind::Choice { options: vec!["s".into(), "l".into()], names: vec!["Small".into(), "l".into()] });
    let Some(Ok(McpAsk::Elicit { fields, .. })) = asks::question(e, Some(&form(json!({"note": {"type": "string", "maxLength": 99999}})))) else {
        panic!("read")
    };
    assert!(matches!(fields[0].kind, McpFieldKind::Text { max: Some(10_000), .. }), "{:?}", fields[0]);
    assert_eq!(asks::question("ping", None), None);
}

/// A program of the tests' own asks for a model's answer as its tool runs, and gives the
/// answer it was sent back as the tool's result: the question goes to the asker over its
/// input and output, as a web server's does.
#[cfg(unix)]
#[test]
fn a_programs_question_is_answered_as_its_tool_runs() {
    let script = r#"
read hello
case "$hello" in *'"sampling":{}'*) ;; *) exit 1 ;; esac
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"sh","version":"1"}}}'
read initialized
read call
echo '{"jsonrpc":"2.0","id":"s1","method":"sampling/createMessage","params":{"messages":[{"role":"user","content":{"type":"text","text":"Sum up"}}],"maxTokens":20}}'
read reply
case "$reply" in *'"id":"s1"'*'"text":"Short"'*) answer=got ;; *) answer=missed ;; esac
echo '{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"'"$answer"'"}]}}'
read never
"#;
    let target = McpTarget::Program { command: "sh".into(), args: vec!["-c".into(), script.into()], key_env: None };
    let mut c = McpConn::connect(&target, None, McpLets { sampling: true, ask_person: false }).unwrap();
    let mut ask = |_: McpAsk| McpAnswer::Sampled { text: "Short".into(), model: "small".into() };
    assert_eq!(c.call_asking("sum", &json!({}), Some(&mut ask)).unwrap(), json!("got"));
}
